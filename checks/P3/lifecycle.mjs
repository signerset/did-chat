import {execFileSync} from 'node:child_process';
import assert from 'node:assert/strict';
import {request} from 'node:https';
import {createHash} from 'node:crypto';
import {readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {client, device, random} from '../../../did-root-auth/checks/devices.mjs';
const [site, port, state, reportDir] = process.argv.slice(2);
const ca=readFileSync(join(state,'mas/ca.pem'));
const matrix='matrix.'+site, op='op.'+site, issuer='https://'+op;
function call(host,path,{method='GET',body,headers={}}={}) {
  return new Promise((resolve,reject)=>{
    const req=request({hostname:'127.0.0.1',port,servername:host,path,method,ca,agent:false,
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
assert.equal(cfg[process.env.DISCOVERY_NAMESPACE+'.did_login'].mode,'oidc');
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
const phone = device('p256');
const boundToken = execFileSync('deploy/operator', ['invite', '--private-settings', state, '--subject', phone.did],
  {encoding: 'utf8'}).trim();
async function registerWithInvitation(signer) {
  const signed = client(port, issuer).make(signer, 'register', {admission: {type: 'issuer', token: boundToken}});
  return call(op, signed.path, {method: 'POST', body: signed.body, headers: signed.headers});
}
const wrongKey = await registerWithInvitation(device('p256'));
assert.equal(wrongKey.status, 403);
assert.equal(wrongKey.value.error, 'admission_invalid');
assert.equal(ok(await registerWithInvitation(phone)).account_id, phone.did);
console.log('P3-13: did-login refused another key and admitted the matching P-256 key with the same invitation.');

for (const file of ['admission.json','recipient-admission.json']) {
  const token=execFileSync('deploy/operator',['invite','--private-settings',state],{encoding:'utf8'}).trim();
  writeFileSync(join(reportDir,file),JSON.stringify({type:'issuer',token}),{mode:0o600});
}
const env={...process.env,CHAT_TEST_NAMESPACE:process.env.DISCOVERY_NAMESPACE,CHAT_TEST_SITE:site,CHAT_TEST_PORT:port,CHAT_TEST_CA:join(state,'mas/ca.pem'),CHAT_TEST_STORE:reportDir,RUST_MIN_STACK:'8388608'};
execFileSync('cargo',['test','--locked','-p','did-chat-core','--test','matrix','--','--ignored','--exact','issuer_login_and_refresh'],{env,stdio:'inherit'});
const session=JSON.parse(execFileSync('python3',['-c','import json,sqlite3,sys; db=sqlite3.connect(sys.argv[1]); db.row_factory=sqlite3.Row; print(json.dumps(dict(db.execute("SELECT access AS access_token,user_id,device_id FROM oauth_session WHERE generation>=2").fetchone())))',join(reportDir,'probe/core.sqlite')],{encoding:'utf8'}));
const headers={authorization:'Bearer '+session.access_token};
const api='/_matrix/client/v3';
assert.equal(ok(await call(matrix,api+'/account/whoami',{headers})).device_id,session.device_id);
const room=ok(await call(matrix,api+'/createRoom',{headers,method:'POST',body:JSON.stringify({name:'Retention measurement',preset:'private_chat'})})).room_id;
async function event(body){return ok(await call(matrix,api+'/rooms/'+encodeURIComponent(room)+'/send/m.room.message/'+random(),{headers,method:'PUT',body:JSON.stringify({msgtype:'m.text',body})})).event_id;}
const before=await event('disposable retention measurement');
const media=ok(await call(matrix,'/_matrix/media/v3/upload?filename=receipt.txt',{method:'POST',headers:{...headers,'content-type':'text/plain'},body:'disposable media'})).content_uri;
const little=ok(await call(matrix,api+'/sendToDevice/org.oma3.chat.retention/'+random(),{method:'PUT',headers,body:JSON.stringify({messages:{[session.user_id]:{[session.device_id]:{measurement:true}}}})}));
const last=await event('room extremity measurement');
writeFileSync(join(reportDir,'measurement.json'),JSON.stringify({room,before,last,media,user:session.user_id,device:session.device_id}));
console.log('P3 production Compose: HTTPS delegation, private admin routes, real issuer signup, MAS refresh, source manifest and persistent Matrix identity passed.');
