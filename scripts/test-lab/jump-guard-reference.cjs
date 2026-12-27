const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");

exports.test = async ({makeWindow,click,until,dialIds}) => {
  const [bastion,target] = JSON.parse(process.env.NETCATTY_JUMP_LAB);
  const read = (container,file) => execFileSync("docker", ["exec",container,"sh","-c",'if test -f "$1"; then cat "$1"; fi',"sh",file],{encoding:"utf8"}).trim();
  function counts(container) {
    const log = read(container,"/tmp/remote-copy-sshd.log");
    return ["Connection from ","Accepted password for nctclone"].map(prefix=>log.split("\n").filter(line=>line.includes(prefix)).length);
  }
  const rejected = {telnet:"hop-telnet", "mosh-destination":"Mosh does not support jump host chains",
    "et-destination":"EternalTerminal currently supports at most one jump host"};
  for (const protocol of ["mosh","et",...Object.keys(rejected)]) {
    const before = [counts(bastion),counts(target)];
    dialIds.length=0;
    const win=await makeWindow("hop="+protocol),web=win.webContents;
    const state=()=>web.executeJavaScript("document.querySelector('output').textContent");
    try {
      await click(win,"document.querySelector('button')");
      if (rejected[protocol]) {
        await until("unsupported jump route error",async()=>await state()==="disconnected" &&
          await web.executeJavaScript(`document.body.innerText.includes(${JSON.stringify(rejected[protocol])})`));
        assert.deepEqual(dialIds,[]);
        assert.deepEqual([counts(bastion),counts(target)],before);
        console.log(protocol, "refused in terminal with no bridge dial, TCP connections or authentication on either server");
        continue;
      }
      await until(protocol+" SSH terminal connected",async()=>await state()==="connected");
      const path="/tmp/netcatty-jump-"+protocol;
      const field="document.querySelector('.xterm-helper-textarea')";
      await web.executeJavaScript(field+".focus()");
      await web.debugger.sendCommand("Input.insertText",{text:'{ tty; id -un; echo "$SSH_CONNECTION"; } > '+path});
      for (const type of ["keyDown","keyUp"]) await web.debugger.sendCommand("Input.dispatchKeyEvent",{type,key:"Enter",code:"Enter",windowsVirtualKeyCode:13});
      const tty=await until("remote interactive target returned evidence",()=>{
        const result=read(target,path).split("\n");
        return result.length===3 && result;
      });
      assert.match(tty[0],/^\/dev\/pts\/\d+$/);
      assert.equal(tty[1],"nctclone");
      assert.equal(tty[2].split(" ")[0],process.env.NETCATTY_JUMP_IP);
      assert.equal(read(bastion,path),"");
      assert.deepEqual(dialIds,["guard-"+protocol]);
      for (const [index,container] of [bastion,target].entries()) {
        assert.deepEqual(counts(container),before[index].map(count=>count+1));
      }
      console.log(protocol+" SSH hop",tty,"each owned endpoint accepted exactly one TCP/authentication");
    } catch (error) {
      console.error("Observed status and visible terminal",await state(),await web.executeJavaScript("document.body.innerText"),dialIds);
      throw error;
    } finally { win.destroy(); }
  }
};
