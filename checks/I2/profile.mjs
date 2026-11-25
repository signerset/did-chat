import assert from 'node:assert/strict';
import {request} from 'node:https';
import {readFileSync} from 'node:fs';
import {generateKeyPairSync} from 'node:crypto';
import {device,wire,random} from '../../../did-root-auth/checks/devices.mjs';
const [site,port,certificate]=process.argv.slice(2);
const ca=readFileSync(certificate), issuer='https://op.'+site;
const matrix='matrix.'+site,provider='op.'+site;
function send(host,path,method='GET',body,headers={}){
  return new Promise((resolve,reject)=>{
    const req=request({hostname:'127.0.0.1',port,path,method,servername:host,ca,headers:{host,...headers}},res=>{
      const parts=[];res.on('data',p=>parts.push(p));res.on('end',()=>{let value;try{value=JSON.parse(Buffer.concat(parts));}catch{value={};}resolve({status:res.statusCode,value});});
    });req.on('error',reject);req.end(body);
  });
}
const ok=r=>{assert.equal(r.status,200,r.value?.error);return r.value;};
const api='/_matrix/client/v3';
const matrixCall=(path,token,body)=>send(matrix,api+path,body?'POST':'GET',body&&JSON.stringify(body),{authorization:'Bearer '+token,'content-type':'application/json'});
const route='/did-root-auth/v1/';
const siwk=(d,path,type,fields)=>{const req=wire(d,route+path,{version:'1',type,audience:issuer,did:d.did,...fields});return send(provider,req.path,'POST',req.body,req.headers);};
const a=device(),b=device('p256'),other=device();
const discovery=ok(await send(matrix,'/.well-known/matrix/client'));
assert.deepEqual(discovery['test.siwk.did_login'],{base_url:issuer,mode:'personal_sessions'});
const enrolled=ok(await siwk(a,'register','RegisterRequest',{username:'i2-'+random()}));
const account=enrolled.account_id;assert.equal(account,a.did);
const who=await matrixCall('/account/whoami',enrolled.access_token);const alice=ok(who);assert.equal(alice.user_id,enrolled.user_id);assert.equal(alice.device_id,enrolled.device_id);
const code=ok(await siwk(a,'keys/authorize','KeyAuthorizationRequest',{account_id:account,new_did:b.did})).enrollment_code;
const next=ok(await siwk(b,'keys/enroll','KeyEnrollmentRequest',{account_id:account,enrollment_code:code}));
assert.equal(next.user_id,alice.user_id);assert.notEqual(next.device_id,alice.device_id);
function master(){
  const key=generateKeyPairSync('ed25519').publicKey.export({format:'jwk'}).x;
  const x=Buffer.from(key,'base64url').toString('base64').replace(/=+$/,'');
  return {master_key:{user_id:alice.user_id,usage:['master'],keys:{['ed25519:'+x]:x}}};
}
const upload=body=>matrixCall('/keys/device_signing/upload',next.access_token,body);
const allow=d=>siwk(d,'cross-signing/allow-reset','AllowCrossSigningResetRequest',{account_id:account});
ok(await upload(master()));
assert.equal((await upload(master())).status,401);
assert.equal((await allow(other)).value.error,'key_not_enrolled');
assert.equal((await siwk(a,'cross-signing/allow-reset','WrongType',{account_id:account})).value.error,'invalid_request');
assert.equal((await upload(master())).status,401);
ok(await allow(b));ok(await upload(master()));
const deadline=ok(await allow(b)).updatable_without_uia_before_ms;
assert.ok(deadline>Date.now()&&deadline<Date.now()+601000);
console.log('I2 signed reset authorization opened the Synapse window; waiting for server-enforced expiry');
ok(await siwk(b,'keys/remove','KeyRemovalRequest',{account_id:account,remove_did:a.did}));
assert.equal((await siwk(a,'login','LoginRequest',{account_id:account})).value.error,'key_not_enrolled');
assert.equal((await siwk(a,'register','RegisterRequest',{})).value.error,'account_id_reserved');
let rejected=false;
for(let i=0;i<250;i++){
  const status=(await matrixCall('/account/whoami',enrolled.access_token)).status;
  if([401,403].includes(status)){rejected=true;break;}
  assert.equal(status,200);await new Promise(done=>setTimeout(done,500));
}
assert.ok(rejected,'retained removed credential remained usable');
const devices=ok(await matrixCall('/devices',next.access_token)).devices;
assert.ok(devices.some(d=>d.device_id===next.device_id));assert.ok(!devices.some(d=>d.device_id===enrolled.device_id));
console.log('I2 removed original key, preserved Matrix user and rejected the retained credential');
while(Date.now()<=deadline+500){await new Promise(done=>setTimeout(done,Math.min(5000,deadline+501-Date.now())));}
assert.equal((await upload(master())).status,401);
console.log('I2-04/06/07/08/14: discovery, live reset window including expiry, enrollment and removal passed');
