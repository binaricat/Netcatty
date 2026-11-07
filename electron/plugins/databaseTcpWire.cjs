"use strict";
// Bounded host-owned wire clients. No plugin-supplied URL, socket path, module or file.
const net = require("node:net");
const tls = require("node:tls");
const crypto = require("node:crypto");
const u32 = n => { const b = Buffer.alloc(4); b.writeInt32BE(n); return b; };
const u16 = n => { const b = Buffer.alloc(2); b.writeInt16BE(n); return b; };
const str = s => Buffer.from(s + "\0");
const digest = (name, ...parts) => crypto.createHash(name).update(Buffer.concat(parts)).digest();
const xor = (a, b) => Buffer.from(a.map((v, i) => v ^ b[i]));
class Reader {
  constructor(socket) {
    this.socket = socket; this.buffer = Buffer.alloc(0); this.waiter = null; this.error = null;
    this.data = b => { if (this.buffer.length + b.length > 2 * 1024 * 1024) return this.fail(); this.buffer = Buffer.concat([this.buffer, b]); this.wake(); };
    this.failed = () => this.fail();
    socket.on("data", this.data); socket.on("error", this.failed); socket.on("close", this.failed);
  }
  fail() { this.error = new Error("Database transport closed or exceeded limits"); this.socket.destroy(); this.wake(); }
  wake() { const w = this.waiter; this.waiter = null; w?.(); }
  async read(n) {
    if (!Number.isSafeInteger(n) || n < 0 || n > 1024 * 1024) { this.fail(); throw this.error; }
    while (this.buffer.length < n) { if (this.error) throw this.error; await new Promise(r => { this.waiter = r; }); }
    const b = this.buffer.subarray(0, n); this.buffer = this.buffer.subarray(n); return b;
  }
  detach() { this.socket.off("data", this.data); this.socket.off("error", this.failed); this.socket.off("close", this.failed); }
}
async function connect(config, retain) {
  const socket = net.connect({host:config.hostname, port:config.port}); retain(socket);
  await new Promise((resolve, reject) => { socket.once("connect", resolve); socket.once("error", reject); socket.once("close", () => reject(new Error("Database transport closed"))); });
  socket.setNoDelay(true); return socket;
}
async function secure(socket, config) {
  const secured = tls.connect({socket, host:config.hostname, servername:net.isIP(config.hostname) ? undefined : config.hostname, rejectUnauthorized:true, minVersion:"TLSv1.2"});
  await new Promise((resolve, reject) => { secured.once("secureConnect", resolve); secured.once("error", reject); }); return secured;
}
// Anonymous ? bindings outside strings/comments; reject unsupported lexical forms.
// Reject multi-statement payloads, dollar quotes and backslash escapes rather than
// silently interpreting them differently between wire families.
function bind(sql, values, family) {
  let out = "", index = 0;
  for (let i = 0; i < sql.length; i++) {
    const c = sql[i], n = sql[i+1];
    if (c === ";" || c === "$" || c === "\\" || c === "#") throw new Error("Unsupported SQL syntax");
    if ((c === "-" && n === "-") || (c === "/" && n === "*")) throw new Error("SQL comments are unavailable");
    if (c === "\u0027" || c === "\u0022" || c === "`") {
      const end = c; out += c; let closed = false;
      while (++i < sql.length) { const v=sql[i]; if (v === "\\") throw new Error("SQL backslash escapes are unavailable"); out += v; if (v === end) { if (sql[i+1] === end) out += sql[++i]; else { closed=true; break; } } }
      if (!closed) throw new Error("Unterminated SQL string");
    } else if (c === "?") {
      if (index >= values.length) throw new Error("Binding count mismatch");
      const v = values[index++];
      out += family === "postgres" ? "$" + index : v === null ? "NULL" : typeof v === "boolean" ? v ? "TRUE" : "FALSE" : typeof v === "number" ? String(v) : "CONVERT(X\u0027" + Buffer.from(v).toString("hex") + "\u0027 USING utf8mb4)";
    } else out += c;
  }
  if (index !== values.length) throw new Error("Binding count mismatch"); return out;
}
class PgWire {
  constructor(authPolicy = 'postgres') {
    if (!['postgres', 'gauss-legacy'].includes(authPolicy)) throw Error('Authentication policy not packaged');
    this.socket = null; this.authPolicy = authPolicy;
  }
  close() { this.socket?.destroy(); }
  async message() { const h=await this.reader.read(5); return [String.fromCharCode(h[0]), await this.reader.read(h.readInt32BE(1)-4)]; }
  send(type, b) { this.socket.write(Buffer.concat([Buffer.from(type), u32(b.length+4), b])); }
  async open(c) {
    this.socket = await connect(c, socket => { this.socket=socket; }); this.reader = new Reader(this.socket);
    if (c.tls) { this.socket.write(Buffer.concat([u32(8),u32(80877103)])); if ((await this.reader.read(1))[0]!==83) throw new Error("TLS required"); this.reader.detach(); this.socket=await secure(this.socket,c); this.reader=new Reader(this.socket); }
    const body=Buffer.concat([u32(196608),str("user"),str(c.username),str("database"),str(c.database),str("client_encoding"),str("UTF8"),Buffer.from([0])]); this.socket.write(Buffer.concat([u32(body.length+4),body]));
    let scram, authenticated = false, challenged = false;
    for (;;) {
      const [t,b]=await this.message(); if(t==="Z") { if(!authenticated) throw Error('Database authentication incomplete'); break; } if(t==="E") throw new Error("Database authentication failed"); if(t!=="R") continue;
      if(b.length<4||authenticated) throw Error('Invalid authentication state');
      const kind=b.readInt32BE(0);
      if(kind===0) { if(b.length!==4 || (scram && !scram.verified)) throw Error('Database authentication proof incomplete'); authenticated=true; continue; }
      // Gauss SHA256 uses code 10 too, but is not PostgreSQL SASL. Never
      // reinterpret that challenge or suggest changing server authentication.
      if(this.authPolicy==='gauss-legacy' && ![3,5].includes(kind)) throw Error('Authentication not packaged');
      if([3,5,10].includes(kind)) { if(challenged) throw Error('Invalid authentication state'); challenged=true; }
      if(kind===3 && b.length!==4 || kind===5 && b.length!==8) throw Error('Invalid authentication challenge');
      if(kind===3) this.send("p",str(c.password));
      else if(kind===5) { const inner=digest("md5",Buffer.from(c.password+c.username)).toString("hex"); this.send("p",str("md5"+digest("md5",Buffer.from(inner),b.subarray(4)).toString("hex"))); }
      else if(kind===10) {
        if(!b.subarray(4).toString().split("\0").includes("SCRAM-SHA-256")) throw new Error("Authentication not packaged");
        const nonce=crypto.randomBytes(24).toString("base64"), first="n=,r="+nonce; scram={nonce,first}; const initial=Buffer.from("n,,"+first); this.send("p",Buffer.concat([str("SCRAM-SHA-256"),u32(initial.length),initial]));
      } else if(kind===11 && scram && !scram.signature) {
        const server=b.subarray(4).toString(), fields=Object.fromEntries(server.split(",").map(p=>[p.slice(0,1),p.slice(2)])); const iterations=Number(fields.i);
        if(!fields.r?.startsWith(scram.nonce)||fields.r.length<=scram.nonce.length||!Number.isInteger(iterations)||iterations<4096||iterations>1000000) throw new Error("Invalid authentication challenge");
        const salted=crypto.pbkdf2Sync(c.password.normalize("NFKC"),Buffer.from(fields.s,"base64"),iterations,32,"sha256"), key=crypto.createHmac("sha256",salted).update("Client Key").digest();
        const final="c=biws,r="+fields.r, auth=scram.first+","+server+","+final;
        const signature=crypto.createHmac("sha256",digest("sha256",key)).update(auth).digest(); scram.signature=crypto.createHmac("sha256",crypto.createHmac("sha256",salted).update("Server Key").digest()).update(auth).digest("base64");
        this.send("p",Buffer.from(final+",p="+xor(key,signature).toString("base64")));
      } else if(kind===12 && scram?.signature && !scram.verified) { if(b.subarray(4).toString()!=="v="+scram.signature) throw new Error("Invalid server signature"); scram.verified=true; }
      else throw new Error("Authentication not packaged");
    }
    // Session-level read-only remains in force across all user queries.
    await this.execute("SET default_transaction_read_only = on",[]); await this.execute("SET statement_timeout = 3000",[]);
  }
  async execute(sql, parameters=[], maxRows=100) {
    const p=parameters.map(v=>v===null?u32(-1):(()=>{const b=Buffer.from(String(v));return Buffer.concat([u32(b.length),b]);})());
    this.send("P",Buffer.concat([str(""),str(sql),u16(0)]));
    this.send("B",Buffer.concat([str(""),str(""),u16(0),u16(p.length),...p,u16(0)]));
    this.send("D",Buffer.from([80,0])); this.send("E",Buffer.concat([str(""),u32(maxRows+1)])); this.send("S",Buffer.alloc(0));
    const columns=[], rows=[]; let error=false, bytes=0, truncated=false;
    for (;;) {
      const [t,b]=await this.message();
      if(t==="Z") break; if(t==="E") error=true;
      if(t==="T") { let pos=2; const count=b.readUInt16BE(0);if(count>32)throw Error("Column limit exceeded");for(let i=0;i<count;i++){const end=b.indexOf(0,pos);if(end<0||end+19>b.length)throw Error("Invalid metadata");columns.push(b.subarray(pos,end).toString());pos=end+19;} }
      if(t==="D") {let pos=2; const row=[];const count=b.readUInt16BE(0);if(count!==columns.length)throw Error("Invalid row");for(let i=0;i<count;i++){const len=b.readInt32BE(pos);pos+=4;if(len < -1 || pos+Math.max(0,len)>b.length)throw Error("Invalid row length");row.push(len===-1?null:b.subarray(pos,pos+len).toString());if(len>=0)pos+=len;}bytes+=b.length;if(rows.length<maxRows&&bytes<96000)rows.push(row);else truncated=true;}
      if(t==="s") truncated=true;
    }
    if(error) throw new Error("Database statement rejected");return {columns,rows,truncated};
  }
}
const lenenc = (b, p) => { const n=b[p]; if(n<251)return [n,p+1]; if(n===251)return [null,p+1]; if(n===252)return [b.readUInt16LE(p+1),p+3]; if(n===253)return [b.readUIntLE(p+1,3),p+4]; if(n===254){const v=Number(b.readBigUInt64LE(p+1));if(!Number.isSafeInteger(v))throw Error("Invalid packet");return [v,p+9];}throw Error("Invalid packet"); };
class MysqlWire {
  constructor(){this.socket=null;this.seq=0;}
  close(){this.socket?.destroy();}
  async packet(){const h=await this.reader.read(4);if(h[3]!==this.seq)throw Error("Invalid packet sequence");this.seq=(h[3]+1)&255;return this.reader.read(h.readUIntLE(0,3));}
  send(b){const h=Buffer.alloc(4);h.writeUIntLE(b.length,0,3);h[3]=this.seq++ &255;this.socket.write(Buffer.concat([h,b]));}
  auth(plugin,password,salt){if(!['mysql_native_password','caching_sha2_password'].includes(plugin))throw Error('Authentication not packaged');if(!password)return Buffer.alloc(0);const b=Buffer.from(password);if(plugin==="mysql_native_password"){const a=digest("sha1",b);return xor(a,digest("sha1",salt,digest("sha1",a)));}if(plugin==="caching_sha2_password"){const a=digest("sha256",b);return xor(a,digest("sha256",digest("sha256",a),salt));}throw Error("Authentication not packaged");}
  async open(c){
    this.socket=await connect(c, socket => { this.socket=socket; });this.reader=new Reader(this.socket);const b=await this.packet();let pos=b.indexOf(0,1)+1;if(b[0]!==10||pos<2)throw Error("Unsupported MySQL handshake");pos+=4;const saltA=b.subarray(pos,pos+8);pos+=9;const low=b.readUInt16LE(pos);pos+=2;pos+=3;const high=b.readUInt16LE(pos);pos+=2;const caps=(high*65536+low)>>>0;const authLength=b[pos++];pos+=10;const saltB=b.subarray(pos,pos+Math.max(13,authLength-8));pos+=saltB.length;const salt=Buffer.concat([saltA,saltB]).subarray(0,20);let plugin=b.subarray(pos).toString().replace(/\0.*$/s,"")||"mysql_native_password";
    let flags=(0x200|0x8000|0x80000|0x8|0x4)>>>0;if(c.tls)flags|=0x800;if((caps&0x200)===0)throw Error("Protocol not packaged");
    const header=Buffer.alloc(32);header.writeUInt32LE(flags,0);header.writeUInt32LE(1024*1024,4);header[8]=45;
    if(c.tls){if(!(caps&0x800))throw Error("TLS required");this.send(header);this.reader.detach();this.socket=await secure(this.socket,c);this.reader=new Reader(this.socket);}
    const auth=this.auth(plugin,c.password,salt);this.send(Buffer.concat([header,str(c.username),Buffer.from([auth.length]),auth,str(c.database),str(plugin)]));
    for(;;){const reply=await this.packet();if(reply[0]===0)break;if(reply[0]===255)throw Error("Database authentication failed");if(reply[0]===254){const end=reply.indexOf(0,1);plugin=reply.subarray(1,end).toString();this.send(this.auth(plugin,c.password,reply.subarray(end+1).subarray(0,20)));}else if(reply[0]===1&&reply[1]===3&&plugin==='caching_sha2_password')continue;else if(reply[0]===1&&reply[1]===4&&c.tls&&plugin==='caching_sha2_password')this.send(str(c.password));else throw Error("Authentication requires verified TLS");}
    await this.execute("SET SESSION TRANSACTION READ ONLY");
  }
  async execute(sql,parameters=[],maxRows=100){
    this.seq=0;this.send(Buffer.concat([Buffer.from([3]),Buffer.from(sql)]));let b=await this.packet();if(b[0]===255)throw Error("Database statement rejected");if(b[0]===0)return {columns:[],rows:[],truncated:false};
    const [count]=lenenc(b,0);if(count>32)throw Error("Column limit exceeded");const columns=[];
    for(let i=0;i<count;i++){b=await this.packet();let pos=0,name="";for(let j=0;j<6;j++){const [n,start]=lenenc(b,pos);if(j===4)name=b.subarray(start,start+n).toString();pos=start+n;}columns.push(name);}
    b=await this.packet();if(b[0]!==254)throw Error("Invalid metadata terminator");const rows=[];let bytes=0,truncated=false,packets=0;
    for(;;){b=await this.packet();if(b[0]===254&&b.length<9)break;if(b[0]===255)throw Error("Database statement rejected");if(++packets>10000)throw Error("Result exceeds transport budget");const row=[];let pos=0;for(let i=0;i<count;i++){const [n,start]=lenenc(b,pos);row.push(n===null?null:b.subarray(start,start+n).toString());pos=start+(n??0);}bytes+=b.length;if(rows.length<maxRows&&bytes<96000)rows.push(row);else truncated=true;}
    return {columns,rows,truncated};
  }
}
module.exports={PgWire,MysqlWire,bind};
