// Wire the production row callbacks to a strictly scoped test filesystem and an actual SFTP channel.
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const path = require("node:path");
const {createRequire} = require("node:module");
const {promisify} = require("node:util");

module.exports = async function transferService(ipcMain, source, dir) {
  const {Client} = createRequire(path.join(source,"package.json"))("ssh2");
  const client = new Client();
  const connected = new Promise((resolve,reject)=>{client.once("ready",resolve);client.once("error",reject);});
  client.connect({host:"127.0.0.1",port:Number(process.env.NETCATTY_REFERENCE_SSH_PORT),
    username:"nctclone",password:process.env.NETCATTY_REFERENCE_SSH_PASSWORD});
  await connected;
  const channel = await promisify(client.sftp).call(client);
  const readRemote = promisify(channel.readFile).bind(channel);
  const writeRemote = promisify(channel.writeFile).bind(channel);
  const paths = {local:path.join(dir,"local"),remote:"/home/nctclone"};
  await fs.mkdir(path.join(paths.local,"nested"),{recursive:true});
  await promisify(channel.mkdir).call(channel,path.posix.join(paths.remote,"nested"));
  const cases = new Map();
  const navigations = new Set();
  for(const side of ["local","remote"]) {
    for(const mode of ["list","tree"]) {
      const basename=side+"-"+mode+".txt";
      const parent=mode==="tree"?path.join(paths[side],"nested"):paths[side];
      const content=Buffer.from("SFTP "+side+" "+mode+"\n");
      const input=path.join(parent,basename);
      const local=side==="local";
      if(local) await fs.writeFile(input,content); else await writeRemote(input,content);
      cases.set(basename,{parent,content,input,side:local?"left":"right",connection:local?"local":"ssh",received:false});
    }
  }
  ipcMain.handle("sftp-fixture-paths",()=>paths);
  ipcMain.handle("sftp-fixture-navigate",async (_,side,entry)=>{
    assert(["left","right"].includes(side)); assert.equal(entry.name,"nested");
    const local=side==="left";
    const directory=path.join(local?paths.local:paths.remote,"nested");
    const stat=local?await fs.stat(directory):await promisify(channel.stat).call(channel,directory);
    assert(stat.isDirectory());
    navigations.add(side);
    console.log(side,"opened actual list directory",directory);
  });
  ipcMain.handle("sftp-fixture-transfer",async (_,args)=>{
    const [[entry],sourceSide,targetSide,options]=args;
    const c=cases.get(entry.name);
    assert(c && !c.received,"unexpected transfer "+entry.name);
    assert.equal(sourceSide,c.side);
    assert.equal(targetSide,c.side==="left"?"right":"left");
    assert.deepEqual(options,{sourceConnectionId:c.connection,sourcePath:c.parent});
    assert.equal(entry.sourceConnectionId,c.connection);
    assert.equal(entry.sourcePath,c.parent);
    assert.equal(entry.isDirectory,false);
    const local=c.side==="left";
    const bytes=local?await fs.readFile(c.input):await readRemote(c.input);
    const destination=path.join(local?paths.remote:paths.local,entry.name);
    if(local) await writeRemote(destination,bytes); else await fs.writeFile(destination,bytes);
    assert.deepEqual(local?await readRemote(destination):await fs.readFile(destination),c.content);
    c.received=true;
    console.log(sourceSide,targetSide,entry.name,"source",c.parent,"exact transferred bytes",c.content.length);
  });
  return {cases, navigations, close:()=>{channel.end();client.end();}};
};
