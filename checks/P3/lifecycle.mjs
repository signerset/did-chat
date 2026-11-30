import assert from 'node:assert/strict';
import {request} from 'node:https';
import {createHash, createPrivateKey, sign} from 'node:crypto';
import {readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {device, wire, random} from '../../../did-root-auth/checks/devices.mjs';
const [site, port, state, reportDir] = process.argv.slice(2);
const ca=readFileSync(join(state,'mas/ca.pem'));
const matrix='matrix.'+site, op='op.'+site, issuer='https://'+op;
function call(host,path,{method='GET',body,headers={}}={}) {
  return new Promise((resolve,reject)=>{
    const req=request({hostname:'127.0.0.1',port,servername:host,path,method,ca,
      headers:{host,'content-type':'application/json',...headers}},res=>{
      const chunks=[];res.on('data',part=>chunks.push(part));res.on('end',()=>{
        const raw=Buffer.concat(chunks);let value;try{value=JSON.parse(raw);}catch{}
        resolve({status:res.statusCode,value,raw});
      });
    });req.on('error',reject);req.end(body);
  });
}
function ok(r){assert.equal(r.status,200,r.value?.error);return r.value;}
const cfg=ok(await call(site,'/.well-known/matrix/client'));
assert.equal(cfg['test.siwk.did_login'].mode,'personal_sessions');
assert.equal(ok(await call(site,'/.well-known/matrix/server'))['m.server'],matrix+':443');
const sources=ok(await call(matrix,'/source/manifest.json'));
assert.equal(sources.length,2);
for(const entry of sources){
  const archive=await call(matrix,'/source/'+entry.file);
  assert.equal(archive.status,200);
  assert.equal(createHash('sha256').update(archive.raw).digest('hex'),entry.sha256);
}
assert.equal(ok(await call(op,'/.well-known/openid-configuration')).issuer,issuer);
for(const [host,path] of [[op,'/admin/v1/accounts'],['mas.'+site,'/api/admin/v1/users'],[matrix,'/_synapse/admin/v1/server_version']]){
  assert.equal((await call(host,path)).status,404);
}
const key=device('p256');
const b64=obj=>Buffer.from(JSON.stringify(obj)).toString('base64url');
const now=Math.floor(Date.now()/1000);
const data=b64({typ:'siwk-admission+jwt',alg:'EdDSA',kid:'test'})+'.'+b64({iss:'disposable',aud:issuer,jti:random(),iat:now,exp:now+120,sub:key.did});
const admission={type:'issuer',token:data+'.'+sign(null,Buffer.from(data),createPrivateKey(readFileSync(join(reportDir,'issuer.pem')))).toString('base64url')};
async function signed(path,type,fields){
  const message=wire(key,'/did-root-auth/v1/'+path,{version:'1',type,audience:issuer,did:key.did,...fields});
  return ok(await call(op,message.path,{method:'POST',...message}));
}
const invalidName = wire(key, '/did-root-auth/v1/register', {
  version:'1', type:'RegisterRequest', audience:issuer, did:key.did, admission, username:'Uppercase'
});
const refused = await call(op, invalidName.path, {method:'POST', ...invalidName});
assert.equal(refused.status, 400);
assert.equal(refused.value.error, 'invalid_request');
const first=await signed('register','RegisterRequest',{admission});
const session=await signed('login','LoginRequest',{account_id:key.did});
assert.equal(first.user_id,session.user_id);assert.equal(first.device_id,session.device_id);
const headers={authorization:'Bearer '+session.access_token};
const api='/_matrix/client/v3';
assert.equal(ok(await call(matrix,api+'/account/whoami',{headers})).device_id,session.device_id);
const room=ok(await call(matrix,api+'/createRoom',{headers,method:'POST',body:JSON.stringify({name:'Retention measurement',preset:'private_chat'})})).room_id;
async function event(body){return ok(await call(matrix,api+'/rooms/'+encodeURIComponent(room)+'/send/m.room.message/'+random(),{headers,method:'PUT',body:JSON.stringify({msgtype:'m.text',body})})).event_id;}
const before=await event('disposable retention measurement');
const media=ok(await call(matrix,'/_matrix/media/v3/upload?filename=receipt.txt',{method:'POST',headers:{...headers,'content-type':'text/plain'},body:'disposable media'})).content_uri;
const little=ok(await call(matrix,api+'/sendToDevice/test.siwk.retention/'+random(),{method:'PUT',headers,body:JSON.stringify({messages:{[session.user_id]:{[session.device_id]:{measurement:true}}}})}));
const last=await event('room extremity measurement');
writeFileSync(join(reportDir,'measurement.json'),JSON.stringify({room,before,last,media,user:session.user_id,device:session.device_id}));
console.log('P3 production Compose: HTTPS delegation, private admin routes, real issuer signup, signed renewal, source manifest and persistent Matrix identity passed.');
