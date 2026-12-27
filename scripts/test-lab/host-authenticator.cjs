// Exercise the upstream host editor with isolated data and its real preview handler.
const assert = require("node:assert/strict");
const {createRequire} = require("node:module");
const path = require("node:path");
const source = path.resolve(process.argv[2] || path.join(__dirname, "../../../netcatty"));
process.chdir(source);
const load = createRequire(path.join(source, "package.json"));
const {JSDOM} = load("jsdom");
const dom = new JSDOM("<body><div id='root'></div></body>", {url:"http://localhost", pretendToBeVisual:true});
const win = dom.window;
for (const key of ["document", "navigator", "HTMLElement", "HTMLInputElement", "HTMLButtonElement", "Element", "Node", "NodeFilter",
    "MutationObserver", "Event", "CustomEvent", "MouseEvent", "KeyboardEvent", "FocusEvent", "PointerEvent"]) {
    Object.defineProperty(globalThis, key, {value:win[key], configurable:true});
}
globalThis.window = win;
for (const key of ["getComputedStyle", "requestAnimationFrame", "cancelAnimationFrame"])
    globalThis[key] = win[key].bind(win);
globalThis.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
globalThis.IS_REACT_ACT_ENVIRONMENT = true;
load("tsx/cjs");
win.netcatty = {previewTotp:async data => load("./electron/bridges/totpBridge.cjs").previewTotpInput(data)};
const React = load("react");
const root = load("react-dom/client").createRoot(document.querySelector("#root"));
const {HostTotpFields} = load("./components/HostTotpFields.tsx");
const {TooltipProvider} = load("./components/ui/tooltip.tsx");
let current;
const initial = {id:"fixture", hostname:"localhost", protocol:"ssh", totp:{
    uri:"otpauth://totp/fixture?secret=JBSWY3DPEHPK3PXP", autoSubmit:false, promptPattern:"^Test code:$"
}};
const flush = {current:null};
function Form() {
    const [host, setForm] = React.useState(initial);
    current = host;
    return React.createElement(TooltipProvider, null, React.createElement(HostTotpFields,
        {t:key=>key, form:host, setForm, effectiveProtocol:"ssh", flushRef:flush}));
}
async function click(label) {
    const found = [...document.querySelectorAll("button")].filter(x=>x.textContent.trim()===label).pop();
    assert.ok(found, label);
    await React.act(async()=>{found.click(); await new Promise(resolve=>setTimeout(resolve,30));});
}
async function type(id,value) {
    const input = document.getElementById(id);
    assert.ok(input,id);
    await React.act(async()=>{
        Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype,"value").set.call(input,value);
        input.dispatchEvent(new win.Event("input",{bubbles:true}));
    });
}
async function run(){
    try {
        await React.act(async()=>root.render(React.createElement(Form)));
        await click("hostDetails.totp.edit");
        assert.equal(document.querySelector("#host-totp-secret").value,"");
        await type("host-totp-secret","GEZDGNBVGY3TQOJQ");
        await click("common.cancel");
        assert.deepEqual(current,initial);
        await click("hostDetails.totp.edit");
        await type("host-totp-pattern","(");
        await click("common.save");
        assert.ok(document.body.textContent.includes("hostDetails.totp.error.pattern"));
        await type("host-totp-pattern"," ^New code:$ ");
        await type("host-totp-secret","GEZDGNBVGY3TQOJQ");
        const toggle = document.querySelector("[role=switch]");
        await React.act(async()=>toggle.click());
        await React.act(async()=>assert.ok((await flush.current()).ok));
        assert.equal(current.totp.promptPattern,"^New code:$");
        assert.equal(current.totp.autoSubmit,true);
        assert.ok(current.totp.uri.includes("GEZDGNBVGY3TQOJQ"));
        await click("hostDetails.totp.edit");
        await click("hostDetails.totp.clear");
        const cancel = document.querySelector("[role=alertdialog]") || [...document.querySelectorAll("[role=dialog]")].at(-1);
        const button = [...cancel.querySelectorAll("button")].find(x=>/cancel/i.test(x.textContent) || /取消/.test(x.textContent));
        assert.ok(button,"remove confirmation cancel");
        await React.act(async()=>button.click());
        assert.ok(current.totp);
        await click("hostDetails.totp.clear");
        await click("hostDetails.totp.clear");
        assert.equal(current.totp, undefined);
        console.log("Original editor verified: cancel, validation, host save, per-host switch, cancelled and accepted removal.");
    } finally {
        await React.act(async()=>root.unmount());
        win.close();
    }
}
run().catch(error=>{console.error(error); process.exitCode=1;});
