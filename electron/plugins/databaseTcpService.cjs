"use strict";
const {randomUUID}=require("node:crypto");
const {PgWire,MysqlWire,bind}=require("./databaseTcpWire.cjs");
const {PluginRpcError,RPC_ERRORS}=require("./rpcRouter.cjs");
const {createDefinitionValidator}=require("./contractValidator.cjs");
const registry=require("./generated/database-drivers.json");
const {resolveProfile,metadataQueries,validateServerMode}=require('./databaseDriverProfiles.cjs');
const fail=(code,message)=>new PluginRpcError(RPC_ERRORS[code],message);
const ownerKeys=["pluginId","runtimeId","sourceOwner","sourceId","securityPrincipal"];
class DatabaseTcpService {
  constructor(){this.sessions=new Map();this.closed=false;}
  get(id,context){const s=this.sessions.get(id);if(!s||ownerKeys.some(k=>s.owner[k]!==context[k]))throw fail("permissionDenied","Unknown database session");return s;}
  close(s){if(this.sessions.get(s.id)!==s)return;this.sessions.delete(s.id);clearTimeout(s.idle);s.abort?.();s.client.close();}
  release(predicate=()=>true){for(const s of this.sessions.values())if(predicate(s.owner))this.close(s);}
  async run(s,context,authenticate,work,timeout=3000){
    if(s.busy)throw fail("failedPrecondition","A database operation is already active");s.busy=true;
    let timer,abort;
    try {
      const cancellation=new Promise((_,reject)=>{abort=()=>{s.client.close();reject(fail("cancelled","Database operation cancelled"));};s.abort=abort;context.signal?.addEventListener("abort",abort,{once:true});timer=setTimeout(()=>{s.client.close();reject(fail("deadlineExceeded","Database deadline exceeded"));},timeout);});
      context.signal?.throwIfAborted();
      const result=await Promise.race([Promise.resolve().then(()=>{this.get(s.id,context);context.signal?.throwIfAborted();return work();}),cancellation]);
      await authenticate(context);this.get(s.id,context);
      if(!s.client.socket || s.client.socket.destroyed)throw new Error("Database transport closed");
      return result;
    }catch(error){this.close(s);if(error instanceof PluginRpcError)throw error;throw fail("unavailable","Database connection or statement failed. Check authentication, server compatibility and TLS.");}
    finally{clearTimeout(timer);context.signal?.removeEventListener("abort",abort);s.abort=null;s.busy=false;}
  }
  async open(request,context,{authorize,authenticate}){
    const driver=registry.find(d=>d.id===request.driverId);
    let profile;
    try{profile=resolveProfile(request.driverId,request.variant);}catch(error){throw fail('unsupported',error.message);}
    if(this.closed)throw fail("unavailable","Database TCP service stopped");
    if(!request.tls && !["127.0.0.1","::1"].includes(request.hostname))throw fail("permissionDenied","Verified TLS is required outside loopback");
    if([request.database,request.username,request.password].some(v=>v.includes("\0")))throw fail("invalidArgument","Invalid connection field");
    await authorize(context,`${driver.label} @ ${request.hostname}:${request.port} / ${request.database}`);await authenticate(context);
    if(this.sessions.size>=8||[...this.sessions.values()].filter(s=>s.owner.runtimeId===context.runtimeId).length>=2)throw fail("resourceExhausted","Database session budget reached");
    const client=profile.wireFamily==="postgres"?new PgWire(profile.authPolicy):new MysqlWire();
    const s={id:randomUUID(),client,driver,profile,owner:context,busy:false};this.sessions.set(s.id,s);
    s.idle=setTimeout(()=>this.close(s),600000);s.idle.unref();
    await this.run(s,context,authenticate,async()=>{await client.open(request);await validateServerMode(client,profile);},8000);
    s.client.socket.once("close",()=>this.close(s));
    const result={handleId:s.id,engine:profile.wireFamily,driverId:driver.id,label:driver.label,readOnly:true,fixture:false};
    if(!createDefinitionValidator("DatabaseTcpOpenResult")(result)){this.close(s);throw fail("unavailable","Invalid database session");}return result;
  }
  async schema(s,context,hooks){
    await hooks.authorize(context);this.get(s.id,context);
    return this.run(s,context,hooks.authenticate,async()=>{
      const pg=s.profile.wireFamily==="postgres", metadata=metadataQueries(s.profile);
      const tables=await s.client.execute(metadata.tables);
      const result={tables:[]};
      for(const [name,kind] of tables.rows){
        const rows=await s.client.execute(pg?metadata.columns:bind(metadata.columns,[name],'mysql'),pg?[name]:[]);
        result.tables.push({name,kind:kind==="VIEW"?"view":"table",columns:rows.rows.map(([name,type,nullable,pk])=>({name,type,nullable:nullable==="YES",primaryKey:pg?pk==="t":pk==="PRI"}))});
      }
      if(!createDefinitionValidator("DatabaseSchemaResult")(result))throw Error("Schema exceeds contract");return result;
    });
  }
  async query(s,request,context,hooks){
    if(request.mode!=="read")throw fail("permissionDenied","Network sessions are read-only");
    const sql=bind(request.sql,request.parameters,s.profile.wireFamily);
    if(!/^\s*(SELECT|WITH|EXPLAIN)\b/i.test(sql)||/\b(INTO|OUTFILE|DUMPFILE|LOAD_FILE|SLEEP|BENCHMARK|SET_CONFIG|PG_SLEEP|DBLINK)\b/i.test(sql))throw fail("permissionDenied","Read query rejected");
    await hooks.authorize(context);this.get(s.id,context);
    const start=Date.now();
    return this.run(s,context,hooks.authenticate,async()=>{
      await s.client.execute(s.profile.wireFamily==="postgres"?"BEGIN READ ONLY":"START TRANSACTION READ ONLY");
      try {
        const r=await s.client.execute(sql,s.profile.wireFamily==="postgres"?request.parameters:[],request.maxRows??100);
        const result={...r,changes:0,elapsedMs:Date.now()-start};
        if(!createDefinitionValidator("DatabaseQueryResult")(result))throw Error("Result exceeds contract");return result;
      }finally{await s.client.execute("ROLLBACK");}
    },request.timeoutMs??3000);
  }
}
module.exports={DatabaseTcpService,registry};
