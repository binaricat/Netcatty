const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

module.exports = async ({local, remote, localDir, remoteDir, docker, navigate, press, main, until, xdo, paneSelector}) => {
  const folder = "folder-proof", files = ["retry-proof.txt","second-proof.txt"];
  fs.writeFileSync(path.join(localDir,files[1]),"second source");
  fs.mkdirSync(path.join(localDir,folder));
  fs.writeFileSync(path.join(localDir,folder,"source-child"),"source child");
  docker("mkdir",remoteDir+"/"+folder);
  docker("sh","-ec",'printf first-existing > "$1";printf second-existing > "$2";printf target-child > "$3"',
         "sh", remoteDir+"/"+files[0], remoteDir+"/"+files[1], remoteDir+"/"+folder+"/target-child");
  docker("chown","-R","nctclone",remoteDir);
  await navigate(remote,remoteDir);
  await navigate(local,localDir);
  const item=(side,name)=>"[...document.querySelectorAll("+JSON.stringify(paneSelector(side)+" span")+")].find(n=>n.innerText.trim()==="+JSON.stringify(name)+")";
  await press(item(local,files[0]));
  xdo("key","ctrl+a","ctrl+c");
  await press(item(remote,"readable-marker"));
  xdo("key","ctrl+v");

  const dialog="document.querySelector('[role=dialog][data-state=open]')";
  const focus=()=>main("(()=>{const n=document.activeElement;return n.type==='checkbox'?'Apply to all':n.innerText?.trim()})()");
  const seen=new Set();
  while(seen.size<3) {
    const current=await until("next queued conflict",async()=>{
      const text=await main("("+dialog+")?.innerText || ''");
      return [folder,...files].find(name=>!seen.has(name)&&text.includes(name));
    });
    seen.add(current);
    const directory=current===folder;
    const preferred=directory?"Merge":"Replace";
    await until("preferred action refreshed for "+current,async()=>await focus()===preferred);
    const cycle=directory?["Stop","Skip","Duplicate","Merge","Replace","Close"]:
      ["Apply to all","Stop","Skip","Duplicate","Replace","Close"];
    let ix=cycle.indexOf(preferred);
    for(const delta of [1,-1]){
      for(let n=0;n<cycle.length;n++){
        ix=(ix+delta+cycle.length)%cycle.length;
        xdo("key",delta===1?"Tab":"shift+Tab");
        await until("focus on "+cycle[ix],async()=>await focus()===cycle[ix]);
      }
    }
    console.log(current,"default",preferred,"Tab/Shift+Tab",cycle);
    if(!directory) {
      const checkbox="("+dialog+").querySelector('input[type=checkbox]')";
      assert.equal(await main(checkbox+".checked"),false);
      xdo("key","Tab","Tab");
      await until("focus on group option",async()=>await focus()==="Apply to all");
      xdo("key","space");
      await until("group checked",()=>main(checkbox+".checked"));
      xdo("key","space");
      await until("group unchecked",()=>main("!("+checkbox+".checked)"));
      xdo("key","Escape");
    } else {
      xdo("key","Return");
    }
  }
  await until("all decisions closed",()=>main("!("+dialog+")"));
  await until("directory merge copied source child",()=>docker("sh","-c",'test ! -f "$1" || cat "$1"',"sh",remoteDir+"/"+folder+"/source-child")==="source child");
  assert.equal(docker("cat",remoteDir+"/"+files[0]),"first-existing");
  assert.equal(docker("cat",remoteDir+"/"+files[1]),"second-existing");
  assert.equal(docker("cat",remoteDir+"/"+folder+"/target-child"),"target-child");
  console.log("both file destinations kept original bytes; directory kept both children");
};
