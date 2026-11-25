// Stop the disposable provider after a real MAS side effect and before its database transaction commits.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {request} from 'node:https';
import {readFileSync} from 'node:fs';
import {device,wire,random} from '../../../did-root-auth/checks/devices.mjs';

const [instance,port,root]=process.argv.slice(2);
if(!/^(ci-[a-z0-9-]+|i2-validation)$/.test(instance))throw Error('requires a disposable test instance');
const site=instance+'.siwk.test',project='didchat-personal-'+instance,op=project+'-op-1',pg=project+'-postgres-1';
const ca=readFileSync(root+'/mas/ca.pem'),hostname='op.'+site,issuer='https://'+hostname;
const docker=(...args)=>execFileSync('docker',args,{encoding:'utf8',stdio:['pipe','pipe','pipe']}).trim();
function sql(db,query,vars={}){
  const params=Object.entries(vars).flatMap(([k,v])=>['-v',k+'='+v]);
  return execFileSync('docker',['exec','-i',pg,'psql','-XqAt','-v','ON_ERROR_STOP=1','-U','postgres','-d',db,...params],{encoding:'utf8',input:query}).trim();
}
function send(host,path,method,body,headers={}){
  return new Promise((resolve,reject)=>{
    const req=request({hostname:'127.0.0.1',servername:host,port,ca,path,method,headers:{host,...headers}},res=>{
      let data='';res.on('data',x=>data+=x);res.on('end',()=>{let v;try{v=JSON.parse(data);}catch{v={};}resolve({status:res.statusCode,v});});});
    req.on('error',reject);req.end(body);
  });
}
function post(d,name,type,fields){
  const path='/did-root-auth/v1/'+name;
  const msg=wire(d,path,{version:'1',type,audience:issuer,did:d.did,...fields});
  return send(hostname,path,'POST',msg.body,msg.headers);
}
const delay=ms=>new Promise(done=>setTimeout(done,ms));
const ok=r=>{assert.equal(r.status,200,r.v?.error);return r.v;};
async function crash(step,operation){
  assert.ok(['account_created','session_created','session_revoked','device_removed'].includes(step));
  sql('didlogin',`CREATE OR REPLACE FUNCTION i2_pause() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.step='${step}' THEN PERFORM pg_sleep(30); END IF; RETURN NEW; END; $$;
    CREATE TRIGGER i2_gate BEFORE UPDATE OF step ON operations FOR EACH ROW EXECUTE FUNCTION i2_pause();`);
  try{
    const stopped=operation().catch(()=>({status:0}));
    let sleeping=false;
    for(let i=0;i<90;i++){
      if(sql('didlogin',"SELECT count(*) FROM pg_stat_activity WHERE datname='didlogin' AND wait_event='PgSleep'")!=='0'){sleeping=true;break;}
      await delay(80);
    }
    assert.ok(sleeping,'did not reach the '+step+' persistence boundary');
    docker('kill','--signal=KILL',op);
    assert.notEqual((await stopped).status,200);
  }finally{
    sql('didlogin','DROP TRIGGER IF EXISTS i2_gate ON operations; DROP FUNCTION IF EXISTS i2_pause();');
    docker('start',op);
    for(let n=0;n<50;n++){if((await send(hostname,'/ready','GET').catch(()=>({status:0}))).status===200)break;await delay(120);}
  }
}
const admin=operation=>{
  const secret=readFileSync(root+'/provider/operator-credential','utf8').trim();
  return execFileSync('docker',['exec','-i',op,'curl','-sSf','--config','-'],{encoding:'utf8',input:
    'url="http://127.0.0.1:8091/admin/v1/operations"\nheader="Authorization: Bearer '+secret+'"\nheader="Content-Type: application/json"\ndata='+JSON.stringify(JSON.stringify({operation}))+'\n'});
};
for(const step of ['account_created','session_created']){
  const a=device(),name='recover-'+random();
  const reg=()=>post(a,'register','RegisterRequest',{username:name});
  await crash(step,reg);const obtained=ok(await reg());
  assert.equal(obtained.account_id,a.did);
  assert.equal(sql('mas',"SELECT count(*),count(DISTINCT u.user_id),count(DISTINCT s.personal_session_id) FROM users u JOIN personal_sessions s ON s.actor_user_id=u.user_id WHERE u.username=:'name'",{name}),'1|1|1');
  const matrix='matrix.'+site;
  const devices=ok(await send(matrix,'/_matrix/client/v3/devices','GET',undefined,{authorization:'Bearer '+obtained.access_token}));
  assert.deepEqual(devices.devices.map(v=>v.device_id),[obtained.device_id]);
  const remove=()=>post(a,'keys/remove','KeyRemovalRequest',{account_id:a.did,remove_did:a.did});
  await crash(step==='account_created'?'session_revoked':'device_removed',remove);
  admin('reconcile');
  assert.equal(sql('didlogin',"SELECT state FROM enrollments WHERE did=:'did'",{did:a.did}),'removed');
  assert.equal(sql('synapse',"SELECT count(*) FROM devices WHERE user_id=:'mxid' AND device_id=:'device'",{mxid:obtained.user_id,device:obtained.device_id}),'0');
}
const abandoned=device(),name='abandon-'+random();
await crash('session_created',()=>post(abandoned,'register','RegisterRequest',{username:name}));
sql('didlogin',"UPDATE operations SET updated_at=0 WHERE enrollment_id IN (SELECT enrollment_id FROM enrollments WHERE did=:'did')",{did:abandoned.did});
admin('reconcile');
assert.equal(sql('didlogin',"SELECT state FROM accounts WHERE account_id=:'did'",{did:abandoned.did}),'abandoned');
assert.equal(sql('mas',"SELECT u.locked_at IS NOT NULL AND s.revoked_at IS NOT NULL FROM users u JOIN personal_sessions s ON u.user_id=s.actor_user_id WHERE u.username=:'name'",{name}),'t');
const blocked=await post(device(),'register','RegisterRequest',{username:name});assert.equal(blocked.v.error,'username_taken');
console.log('I2-02/03/08/09: process crashes at MAS persistence boundaries, adoption, removal reconciliation, abandoned user lock and retained name passed');
