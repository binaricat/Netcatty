"use strict";
const test=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const {DatabaseTcpService,registry}=require('./databaseTcpService.cjs');
const {bind}=require('./databaseTcpWire.cjs');
const {createDefinitionValidator}=require('./contractValidator.cjs');
const owner={pluginId:'test.db',runtimeId:'a',sourceOwner:'source',sourceId:'local',securityPrincipal:'p'};
const hooks={authorize:async()=>{},authenticate:async()=>{}};
test('registry copies, schema IDs, verified families and vendor fail-closed distinction',()=>{
 assert.deepEqual(registry,require('../../packages/plugin-contract/schema/database-drivers.json'));
 const ids=createDefinitionValidator('DatabaseDriverId');
 for(const d of registry){assert.equal(createDefinitionValidator('DatabaseDriverProfile')(d),true);assert.equal(ids(d.id),true);assert.ok(d.fields.length);assert.ok(d.source);}
 assert.equal(new Set(registry.map(d=>d.id)).size,registry.length);
 for(const id of ['mysql','mariadb','goldendb','tidb','oceanbase'])assert.equal(registry.find(d=>d.id===id).wireFamily,'mysql');
 for(const id of ['postgres','opengauss','gaussdb','highgo','kingbase','vastbase','uxdb'])assert.equal(registry.find(d=>d.id===id).wireFamily,'postgres');
 assert.equal(registry.find(d=>d.id==='gbase8c').wireFamily,'unpackaged');
 assert.equal(registry.find(d=>d.id==='kingbase').defaultPort,54321);
});
test('TCP request schema refuses URLs, arbitrary fields, bad ports and engines',()=>{
 const valid=createDefinitionValidator('DatabaseTcpOpenRequest');const request={driverId:'postgres',hostname:'127.0.0.1',port:5432,database:'fixture',username:'reader',password:'ephemeral',tls:false};
 assert.equal(valid(request),true);
 for(const patch of [{port:0},{port:65536},{port:'5432'},{hostname:'tcp://host'},{path:'/tmp/socket'},{driverId:'guess'},{secretRef:'forged'}])assert.equal(valid({...request,...patch}),false);
});
test('wire binding never interpolates strings and rejects ambiguous or multiple statements',()=>{
 assert.equal(bind("SELECT ?, '?', \"?\"",['x'],'postgres'),"SELECT $1, '?', \"?\"");
 assert.equal(bind('SELECT ?, ?, ?, ?',["x' OR TRUE",null,true,42],'mysql'),"SELECT CONVERT(X'7827204f522054525545' USING utf8mb4), NULL, TRUE, 42");
 for(const sql of ['SELECT ?; DROP TABLE x','SELECT $$text$$','SELECT ? -- hi',"SELECT 'unterminated",'SELECT :named'])assert.throws(()=>bind(sql,[1],'postgres'));
 assert.throws(()=>bind('SELECT ?',[],'mysql'));
});
test('unpackaged and non-TLS remote addresses fail before permissions or dialing',async()=>{
 const s=new DatabaseTcpService();let calls=0;const h={...hooks,authorize:async()=>{calls++;}};
 await assert.rejects(s.open({driverId:'oracle'},owner,h),/not packaged/);
 await assert.rejects(s.open({driverId:'postgres',hostname:'remote.example',tls:false},owner,h),/TLS/);
 assert.equal(calls,0);assert.equal(s.sessions.size,0);
});
test('cancellation closes a real pending TCP socket and prevents late handle publication',async(t)=>{
 const net=require('node:net');const sockets=new Set();const server=net.createServer(socket=>{sockets.add(socket);socket.on('close',()=>sockets.delete(socket));});
 await new Promise(r=>server.listen(0,'127.0.0.1',r));t.after(()=>{for(const socket of sockets)socket.destroy();server.close();});
 const controller=new AbortController(),service=new DatabaseTcpService();t.after(()=>service.release());
 const opening=service.open({driverId:'mysql',hostname:'127.0.0.1',port:server.address().port,database:'fixture',username:'reader',password:'',tls:false},{...owner,signal:controller.signal},hooks);
 while(!sockets.size)await new Promise(setImmediate);controller.abort();await assert.rejects(opening,/cancelled/);assert.equal(service.sessions.size,0);
});
const fixturePath=process.env.NETCATTY_TEST_DATABASE_FIXTURE;
const config=fixturePath&&fs.existsSync(fixturePath)?JSON.parse(fs.readFileSync(fixturePath)):{};
test('verified TLS rejects an IP target with a trusted DNS-only certificate before PG startup',{skip:!fixturePath?'SKIPPED_NO_FIXTURE: disposable TLS output directory required':false},async(t)=>{
 const path=require('node:path'),net=require('node:net'),tls=require('node:tls');const {execFileSync,execFile}=require('node:child_process');const {promisify}=require('node:util');
 const dir=path.join(path.dirname(fixturePath),'tls');fs.mkdirSync(dir,{recursive:true,mode:0o700});
 const key=path.join(dir,'key.pem'),cert=path.join(dir,'cert.pem');
 execFileSync('openssl',['req','-x509','-newkey','rsa:2048','-nodes','-keyout',key,'-out',cert,'-days','1','-subj','/CN=localhost','-addext','subjectAltName=DNS:localhost'],{stdio:'ignore'});fs.chmodSync(key,0o600);
 const secureContext=tls.createSecureContext({key:fs.readFileSync(key),cert:fs.readFileSync(cert)});const sockets=new Set();let startupSeen=false;
 const server=net.createServer(socket=>{sockets.add(socket);socket.on('error',()=>{});socket.once('data',data=>{
  assert.equal(data.readInt32BE(4),80877103);socket.write('S');const secured=new tls.TLSSocket(socket,{isServer:true,secureContext});sockets.add(secured);secured.on('error',()=>{});secured.on('data',()=>{startupSeen=true;secured.destroy();});
 });});
 await new Promise(r=>server.listen(0,'127.0.0.1',r));t.after(()=>{for(const socket of sockets)socket.destroy();server.close();fs.unlinkSync(key);});
 const script=`const {PgWire}=require(${JSON.stringify(require.resolve('./databaseTcpWire.cjs'))});const p=new PgWire();p.open({hostname:'127.0.0.1',port:${server.address().port},database:'test',username:'test',password:'',tls:true}).then(()=>{process.exitCode=1;},e=>{if(e.code!=='ERR_TLS_CERT_ALTNAME_INVALID')process.exitCode=1;}).finally(()=>p.close());`;
 await promisify(execFile)(process.execPath,['-e',script],{env:{PATH:process.env.PATH,NODE_EXTRA_CA_CERTS:cert},timeout:10000});
 assert.equal(startupSeen,false,'Credentials/startup reached a server with the wrong certificate name');
});
for(const engine of ['postgres','mysql'])test(`real ${engine} TCP authentication/schema/bound SELECT/owner/write/close`,{skip:!config[engine]?(engine==='mysql'?'SKIPPED_NO_LOCAL_SERVER: local binaries/cache absent; offline fixture preparation attempted':'SKIPPED_NO_FIXTURE: set NETCATTY_TEST_DATABASE_FIXTURE to disposable connections.json'):false},async(t)=>{
 const service=new DatabaseTcpService();t.after(()=>service.release());const opened=await service.open(config[engine],owner,hooks);const s=service.get(opened.handleId,owner);
 assert.equal(opened.engine,engine);assert.equal(opened.fixture,false);assert.equal(opened.readOnly,true);assert.ok(!('password' in opened));
 assert.throws(()=>service.get(opened.handleId,{...owner,runtimeId:'foreign'}),/Unknown/);
 const schema=await service.schema(s,owner,hooks);assert.ok(schema.tables.some(t=>t.name==='inventory'));assert.ok(schema.tables.some(t=>t.kind==='view'));assert.equal(schema.tables.find(t=>t.name==='inventory').columns.find(c=>c.name==='id').primaryKey,true);assert.equal(schema.tables.find(t=>t.name==='inventory').columns.find(c=>c.name==='id').nullable,false);
 const result=await service.query(s,{sql:'SELECT product, quantity, note FROM inventory WHERE id = ?',parameters:[1],mode:'read'},owner,hooks);
 assert.match(result.rows[0][0],/Loopback/);assert.equal(result.rows[0][1],'37');assert.equal(result.rows[0][2],null);
 const injection=await service.query(s,{sql:'SELECT product FROM inventory WHERE product = ?',parameters:["x' OR TRUE --"],mode:'read'},owner,hooks);assert.equal(injection.rows.length,0);
 const limited=await service.query(s,{sql:'SELECT * FROM inventory ORDER BY id',parameters:[],mode:'read',maxRows:1},owner,hooks);assert.equal(limited.rows.length,1);assert.equal(limited.truncated,true);
 await assert.rejects(service.query(s,{sql:'DELETE FROM inventory',parameters:[],mode:'write'},owner,hooks),/read-only/);
 await assert.rejects(service.query(s,{sql:'WITH deleted AS (DELETE FROM inventory RETURNING *) SELECT * FROM deleted',parameters:[],mode:'read'},owner,hooks),/failed/);
 assert.equal(service.sessions.size,0);
 const bad={...config[engine],password:'incorrect-disposable-password'};await assert.rejects(service.open(bad,owner,hooks),/failed/);assert.equal(service.sessions.size,0);
 const fresh=await service.open(config[engine],owner,hooks);service.release(c=>c.runtimeId===owner.runtimeId);assert.throws(()=>service.get(fresh.handleId,owner),/Unknown/);
});
test('base PG query routing for explicit profiles is NOT_VENDOR_QUALIFIED',{skip:!config.postgres?'SKIPPED_NO_FIXTURE':false},async(t)=>{
 const service=new DatabaseTcpService();t.after(()=>service.release());
 for(const [driverId,variant] of [['highgo','highgo-pg'],['kingbase','kingbase-pg'],['uxdb',undefined]]){
  const opened=await service.open({...config.postgres,driverId,...(variant?{variant}:{})},owner,hooks);assert.equal(opened.driverId,driverId);
  const s=service.get(opened.handleId,owner);const r=await service.query(s,{sql:'SELECT quantity FROM inventory WHERE id=?',parameters:[1],mode:'read'},owner,hooks);assert.deepEqual(r.rows,[['37']]);service.close(s);
 }
});
test('public TCP route reuses host permission/source checks and revocation cleanup',{skip:!config.postgres?'SKIPPED_NO_FIXTURE':false},async(t)=>{
 const {PluginSqliteFixtureService,FEATURE}=require('./sqliteFixtureService.cjs');const {PluginHostRpcRegistry}=require('./hostRpcRegistry.cjs');
 let revoke;const grants=[];let source='local';
 const identity={...owner,pluginVersion:'test',runtimeKind:'browser',manifest:{features:{optional:[FEATURE,'database.tcp.v1']}}};
 const service=new PluginSqliteFixtureService({enabled:true,database:{getActivePlugin:()=>({enabled:true,source:{id:source}}),getRetainedPluginSource:()=>({id:source}),privateOwner:()=>owner.sourceOwner,publicPluginId:()=>owner.pluginId},runtimeSupervisor:{getRuntimeIdentity:()=>identity},permissionEngine:{onDidRevoke:fn=>{revoke=fn;return{dispose(){}};},authorize:async(c,d)=>{grants.push(d);d.validateBeforeGrant();}}});t.after(()=>service.shutdown());
 const registry=new PluginHostRpcRegistry();service.register(registry);const routes=registry.createRoutes({...identity,assertCurrent(){}});const call=(method,params)=>routes.requestHandlers['database.'+method](params,{});
 await assert.rejects(call('openTcp',{...config.postgres,path:'/tmp/socket'}),/contract/);
 let opened=await call('openTcp',config.postgres);assert.ok(grants.some(g=>g.resources[0]==='database:tcp'));
 const schema=await call('readSchema',{handleId:opened.handleId});assert.ok(schema.tables.some(t=>t.name==='inventory'));
 const r=await call('query',{handleId:opened.handleId,sql:'SELECT quantity FROM inventory WHERE id=?',parameters:[1],mode:'read'});assert.deepEqual(r.rows,[['37']]);
 revoke({pluginId:owner.pluginId});assert.equal(service.tcp.sessions.size,0);await assert.rejects(call('query',{handleId:opened.handleId,sql:'SELECT 1',parameters:[],mode:'read'}),/Unknown/);
 opened=await call('openTcp',config.postgres);source='changed';await assert.rejects(call('readSchema',{handleId:opened.handleId}),/binding/);service.releaseRuntime(owner.runtimeId);assert.equal(service.tcp.sessions.size,0);
});
