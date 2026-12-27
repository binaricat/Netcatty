const assert = require("node:assert/strict");
const {execFileSync} = require("node:child_process");
module.exports = async ({spec, main, until, press, xdo, name, marker, chosen, find, delay}) => {
 const allDlg = "[...document.querySelectorAll('[role=dialog][data-state=open]')]";
 const d = allDlg+".at(-1)";
 const edit= "("+d+")?.querySelector('input')";
 const val=()=>main("("+edit+")?.value");
 const txt=(scope,label)=>"[..."+scope+"].find(n=>n.innerText.trim()==="+JSON.stringify(label)+" && n.getBoundingClientRect().width>0)";
 const btn=label=>txt("("+d+").querySelectorAll('button')",label);
 const menu=label=>txt("document.querySelectorAll('[role=menuitem]')",label);
 const docker=(...args)=>execFileSync("docker",["exec",spec.container,...args],{encoding:"utf8"});
 const path="/home/nctclone/"+name+"-protected.txt";
 docker("sh","-ec",'printf original > "$1"; chown nctclone "$1"',"sh",path);
 const fname=path.split("/").pop();
 async function open(label,icon) {
    const b=find("button:has(."+icon+")");
    if(await main("!!("+b+") && ("+b+").getBoundingClientRect().width>0")) await press(b);
    else { await press(find("button:has(.lucide-ellipsis)")); await press(txt("document.querySelectorAll('button')",label)); }
    await until(label+" dialog",()=>main("!!("+edit+")"));
 }
 async function close() {xdo("key","Escape");await until("closed dialog",()=>main(allDlg+".length===0"));}
 async function type(s){xdo("key","ctrl+a");xdo("type","--clearmodifiers","--",s);await until("typed",async()=>await val()===s);}
 async function measure(label) {
    const dimensions = await main(`(async()=>{
      const dialog = ${d};
      await Promise.all(dialog.getAnimations().map(animation=>animation.finished.catch(()=>{})));
      const rect = dialog.getBoundingClientRect();
      return [rect.width,rect.height];
    })()`);
    console.log(name,label,dimensions);
 }
 await open("New Folder","lucide-folder-plus");
 await measure("New Folder");
 assert.equal(await val(),"");assert(await main("("+btn("Create")+").disabled"));await close();
 await press(chosen(marker));
 xdo("key","ctrl+shift+n");
 await until("shortcut opens New Folder",()=>main("!!("+edit+")"));
 assert.equal(await val(),"");await close();
 await open("New File","lucide-file-plus");await measure("New File");assert.equal(await val(),"untitled (2).txt");await close();
 await press(chosen(marker),3);await press(menu("New File"));
 assert.equal(await val(),"untitled (2).txt");await close();
 await press(find('[aria-label="Switch to tree view"]'));
 await press(chosen("visible-lab"),3);await press(menu("New File"));
 assert.equal(await val(),"");await type(name+"-child.txt"); xdo("key","Return");await until("nested target",()=>docker("sh","-c",'test -f "$1" && echo yes || :',"sh","/home/nctclone/visible-lab/"+name+"-child.txt").trim()==="yes");
 await press(find('[aria-label="Switch to list view"]'));
 // Refresh through the real pane so the renderer has the independently created file in its listing.
 const refresh=find("button:has(.lucide-refresh-cw)");
 if (await main("!!("+refresh+") && ("+refresh+").getBoundingClientRect().width>0")) await press(refresh);
 else {await press(find("button:has(.lucide-ellipsis)"));await press(txt("document.querySelectorAll('button')","Refresh"));}
 await until("existing in visible list",()=>main("!!("+chosen(fname)+")"));
 assert.equal(docker("cat",path),"original");
 await open("New File","lucide-file-plus");await type(fname);await press(btn("Create"));
 await until("button truncates existing file",()=>docker("stat","-c","%s",path).trim()==="0");
 await until("button dismissed creation after direct write",()=>main(allDlg+".length===0"));
 console.log(name,"Create button wrote zero bytes without confirmation");
 docker("sh","-ec",'printf keyboard-original > "$1"',"sh",path);
 await open("New File","lucide-file-plus");await type(fname);
 assert.equal(docker("cat",path),"keyboard-original");
 xdo("key","Return");
 await until("one Return truncated the file in the released renderer",()=>docker("stat","-c","%s",path).trim()==="0");
 await until("closed after one Return",()=>main(allDlg+".length===0"));
 console.log(name,"one physical Enter submitted the existing file and activated Replace");
 console.log(name,"empty folder disabled; suggested case-insensitive untitled (2).txt; tree file blank and created in target");
};
