'use strict';
const test=require('node:test'),assert=require('node:assert/strict');
const {resolveProfile,metadataQueries}=require('./databaseDriverProfiles.cjs');
const {DatabaseTcpService}=require('./databaseTcpService.cjs');
const {createDefinitionValidator}=require('./contractValidator.cjs');
const owner={pluginId:'test',runtimeId:'r',sourceOwner:'o',sourceId:'s',securityPrincipal:'p'};
test('explicit variants choose transport/auth/defaults and reject ambiguous or unsupported products',()=>{
 for(const id of ['goldendb','opengauss','gaussdb','kingbase','highgo','vastbase','gbase8c'])assert.throws(()=>resolveProfile(id),/variant/i);
 assert.equal(resolveProfile('gaussdb','gaussdb-dws').defaultPort,8000);
 assert.equal(resolveProfile('gaussdb','gaussdb-mysql').wireFamily,'mysql');
 assert.equal(resolveProfile('kingbase','kingbase-pg').metadata,'sys');
 assert.equal(resolveProfile('vastbase','vastbase-g100-pg').modeCheck,'pg-compatibility');
 assert.equal(resolveProfile('postgres').authPolicy,'postgres');
 for(const [id,variant] of [['gbase8c','gbase-8a'],['gbase8c','gbase-8s'],['gbase8c','gbase-8c'],['gaussdb','gaussdb-native'],['kingbase','kingbase-oracle'],['highgo','highgo-secure'],['vastbase','vastbase-e100'],['vastbase','vastbase-g100-other'],['postgres','gaussdb-dws'],['gaussdb','unknown']])assert.throws(()=>resolveProfile(id,variant),/variant|not packaged/i);
});
test('schema accepts only known variant tokens; runtime checks ownership of tokens',()=>{
 const valid=createDefinitionValidator('DatabaseTcpOpenRequest');const base={driverId:'gaussdb',variant:'gaussdb-dws',hostname:'127.0.0.1',port:8000,database:'db',username:'reader',password:'',tls:false};assert.equal(valid(base),true);assert.equal(valid({...base,variant:'guess'}),false);
});
test('unavailable and mismatched variants fail before authorization or socket creation',async()=>{
 const service=new DatabaseTcpService();let calls=0;const hooks={authorize:async()=>calls++,authenticate:async()=>calls++};
 for(const request of [{driverId:'gaussdb'},{driverId:'gbase8c',variant:'gbase-8s'},{driverId:'postgres',variant:'gaussdb-dws'}])await assert.rejects(service.open(request,owner,hooks),/variant|not packaged/i);
 assert.equal(calls,0);assert.equal(service.sessions.size,0);
});
test('Kingbase metadata uses native sys catalog and PG stays scoped/bound/bounded',()=>{
 const kes=metadataQueries(resolveProfile('kingbase','kingbase-pg')),pg=metadataQueries(resolveProfile('postgres'));
 assert.match(kes.columns,/sys_catalog.sys_index/);assert.match(kes.columns,/sys_catalog.sys_attribute/);assert.doesNotMatch(kes.columns,/pg_catalog/);
 assert.match(pg.columns,/pg_catalog.pg_index/);
 for(const query of [kes,pg]){assert.match(query.tables,/current_schema\(\)/);assert.match(query.columns,/table_name=\$1/);assert.match(query.columns,/LIMIT 32/);}
});
test('Vastbase validates PG mode before publishing a handle; rejects modes without fallback',async()=>{
 const {validateServerMode}=require('./databaseDriverProfiles.cjs');let statements=[];
 for(const mode of ['PG','P'])await validateServerMode({execute:async sql=>{statements.push(sql);return{rows:[[mode]]};}},resolveProfile('vastbase','vastbase-g100-pg'));
 for(const mode of ['A','B','MSSQL','unknown',null])await assert.rejects(validateServerMode({execute:async()=>({rows:[[mode]]})},resolveProfile('vastbase','vastbase-g100-pg')),/mode/i);
 assert.ok(statements.every(sql=>sql.includes('datcompatibility')&&!/SET|ALTER/i.test(sql)));
});
test('service executes Kingbase adapter metadata with bound table names and native boolean flags',async()=>{
 const {EventEmitter}=require('node:events');const service=new DatabaseTcpService();const statements=[];
 const profile=resolveProfile('kingbase','kingbase-pg');const socket=new EventEmitter();socket.destroyed=false;
 const client={socket,close(){socket.destroyed=true;},execute:async(sql,values=[])=>{statements.push({sql,values});return sql===metadataQueries(profile).tables?{rows:[['quoted\'name','BASE TABLE'],['stock','VIEW']]}:{rows:[['id','integer','NO','t'],['note','text','YES','f']]};}};
 const s={id:'synthetic',owner,client,profile,driver:{wireFamily:'postgres'}};service.sessions.set(s.id,s);
 const result=await service.schema(s,owner,{authorize:async()=>{},authenticate:async()=>{}});assert.equal(result.tables[0].columns[0].primaryKey,true);assert.equal(result.tables[0].columns[0].nullable,false);assert.equal(result.tables[1].kind,'view');assert.deepEqual(statements[1].values,["quoted'name"]);assert.ok(!statements[1].sql.includes("quoted'name"));service.release();
});
