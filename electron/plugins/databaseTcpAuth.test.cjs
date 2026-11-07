'use strict';
const test=require('node:test'),assert=require('node:assert/strict'),net=require('node:net');
const {PgWire,MysqlWire}=require('./databaseTcpWire.cjs');
const i32=n=>{const b=Buffer.alloc(4);b.writeInt32BE(n);return b;};
const message=(type,body)=>Buffer.concat([Buffer.from(type),i32(body.length+4),body]);
const auth=(kind,body=Buffer.alloc(0))=>message('R',Buffer.concat([i32(kind),body]));
async function endpoint(t,run){const sockets=new Set();const server=net.createServer(s=>{sockets.add(s);s.on('error',()=>{});s.on('close',()=>sockets.delete(s));run(s);});await new Promise(r=>server.listen(0,'127.0.0.1',r));t.after(()=>{for(const s of sockets)s.destroy();server.close();});return {hostname:'127.0.0.1',port:server.address().port,username:'disposable',database:'synthetic',password:'disposable-only',tls:false};}
test('Gauss auth code ten never enters PG SASL or sends a password response',async t=>{
 let responses=0;const c=await endpoint(t,s=>s.once('data',()=>{s.write(auth(10,Buffer.from('SCRAM-SHA-256\0\0')));s.once('data',()=>{responses++;s.write(Buffer.concat([auth(0),message('Z',Buffer.from('I'))]));});}));
 const p=new PgWire('gauss-legacy');t.after(()=>p.close());p.execute=async()=>({rows:[]});await assert.rejects(p.open(c),/Authentication not packaged/);assert.equal(responses,0);
});
test('unknown vendor authentication codes fail closed without response',async t=>{
 let responses=0;const c=await endpoint(t,s=>s.once('data',()=>{s.on('data',()=>responses++);s.write(auth(13));}));const p=new PgWire('gauss-legacy');t.after(()=>p.close());await assert.rejects(p.open(c),/Authentication not packaged/);assert.equal(responses,0);
});
test('PG ReadyForQuery requires AuthenticationOk',async t=>{
 const c=await endpoint(t,s=>s.once('data',()=>s.write(message('Z',Buffer.from('I')))));const p=new PgWire();t.after(()=>p.close());p.execute=async()=>({rows:[]});await assert.rejects(p.open(c),/authentication|Authentication/);
});
test('PG SCRAM cannot finish by skipping server proof',async t=>{
 const c=await endpoint(t,s=>s.once('data',()=>{s.write(auth(10,Buffer.from('SCRAM-SHA-256\0\0')));s.once('data',()=>s.write(Buffer.concat([auth(0),message('Z',Buffer.from('I'))])));}));const p=new PgWire();t.after(()=>p.close());p.execute=async()=>({rows:[]});await assert.rejects(p.open(c),/authentication|Authentication/);
});
test('unknown MySQL auth plugin is rejected even for an empty password',()=>{
 const m=new MysqlWire();for(const password of ['', 'synthetic'])assert.throws(()=>m.auth('unpackaged_vendor_auth',password,Buffer.alloc(20)),/Authentication not packaged/);
 assert.equal(m.auth('mysql_native_password','',Buffer.alloc(20)).length,0);
});
