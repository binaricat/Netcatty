const {execFileSync}=require("node:child_process");
const assert=require("node:assert/strict");
module.exports=async function verifyPhysicalPath({c,js,web,key,deadline,snap,pause}) {
 for(const side of ["right"]){
  const bar="#"+side+' [data-section="terminal-sftp-path"]',inp=bar+" input",home=(await snap())[side];
  const enter=async(value)=>{
    await pause(350);await c(bar,2);
    await deadline(()=>js('(()=>{const e=document.querySelector('+JSON.stringify(inp)+');return e&&e.selectionStart===0&&e.selectionEnd===e.value.length;})()'));
    await web.insertText(value);
    await deadline(()=>js('document.querySelector('+JSON.stringify(inp)+')?.value==='+JSON.stringify(value)));
    key("Return");await deadline(()=>js('!document.querySelector('+JSON.stringify(inp)+')'));
  };
  await enter(home+"/path-source/jump/..");await pause(900);
  const before=await snap();console.log("LINK",side,before[side],before[side+"Files"].filter(f=>f.endsWith("-marker")));
  await c("#pref");await c('#right [data-file="shared"] [data-section]',2);await deadline(()=>js('window.fileNow().open'));
  const doc=await js("window.fileNow()");console.log("EDITOR",doc);assert.equal(doc.content,"B-body");
  await c("#remote-draft");key("a",["control"]);await pause(100);await web.insertText("saved-from-release");await deadline(()=>js('window.fileNow().content==="saved-from-release"'));
  await c("#save-file");const read=d=>execFileSync("docker",["exec",process.env.NETCATTY_REFERENCE_CONTAINER,"cat",home+"/"+d+"/shared.txt"],{encoding:"utf8"});
  await deadline(async()=>read("path-target")==="saved-from-release");assert.equal(read("path-source"),"A-body");console.log("WRITE",read("path-source"),read("path-target"));
  await c("#copy-proof");await deadline(async()=> (await js("window.statusNow().transfers")).some(t=>t.status==="completed"));
  assert.equal(read("path-source/copy-here"),"saved-from-release");console.log("COPY",read("path-source/copy-here"));
  await c("#delete-proof");
  await deadline(() => js("document.querySelector('[role=dialog]')?.textContent.includes('delete-only.txt')"));
  await deadline(() => js('document.activeElement?.textContent === "Delete"'));
  if (process.env.NETCATTY_SFTP_DELETE_CANCEL === "1") {
    key("Escape");
  } else {
    await c("[role=dialog] button.bg-destructive");
  }
  await deadline(() => js("!document.querySelector('[role=dialog]')"));
  const files = (...args) => execFileSync("docker", ["exec", "-w", home, process.env.NETCATTY_REFERENCE_CONTAINER, "sh", "-ec", ...args], {encoding:"utf8"});
  if (process.env.NETCATTY_SFTP_DELETE_CANCEL === "1") {
    assert.equal(files("cat path-source/delete-only.txt path-target/delete-only.txt"), "AB");
    console.log("DELETE cancellation kept both fixtures.");
  } else {
    assert.equal(files("test ! -e path-target/delete-only.txt && cat path-source/delete-only.txt"), "A");
    console.log("DELETE confirmation removed only the B fixture.");
  }
  await c('#right [data-file="parent"] [data-section]',2);
  await deadline(async()=> (await snap()).rightFiles.includes("inside-link-marker"));
  console.log("UP",(await snap()).right,(await snap()).rightFiles);assert.equal((await snap()).right,home+"/path-source/jump");

 }
};
