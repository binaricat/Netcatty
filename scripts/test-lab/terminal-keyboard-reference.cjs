// Run from the Electron checkout to validate GPUI's keyboard session fixtures.
const assert = require("node:assert/strict");
const path = require("node:path");
const source = require("node:module").createRequire(path.join(process.cwd(), "package.json"));
source("tsx/cjs");
const { Terminal } = source("@xterm/xterm");
const { evaluateKeyboardEvent } = source("./node_modules/@xterm/xterm/src/common/input/Keyboard.ts");
const { moveToCellSequence } = source("./node_modules/@xterm/xterm/src/browser/input/MoveToCell.ts");
const nativeKeyboard = source("./node_modules/@xterm/xterm/src/common/input/KittyKeyboard.ts");
const keyboard = source("./components/terminal/runtime/kittyKeyboardProtocol.ts");
const runtime = source("./components/terminal/runtime/kittyKeyboardRuntime.ts");

async function verify(enhanced) {
  const term = new Terminal({ allowProposedApi: true, vtExtensions: { kittyKeyboard: true } });
  const native = new nativeKeyboard.KittyKeyboard();
  const state = keyboard.createKittyKeyboardModeState();
  let output = "";
  const append = bytes => { output += bytes; };
  term.onData(append);
  if (enhanced) runtime.installKittyKeyboardProtocolHandlers(term.parser, state, append);
  async function exchange(data, expected) {
    output = "";
    await new Promise(resolve => term.write(data, resolve));
    assert.equal(output, expected);
  }
  function key(key, code, phase, mods, expected) {
    const event = { key, code, type: phase === 3 ? "keyup" : "keydown", repeat: phase === 2,
      getModifierState: () => false, ...mods };
    const bytes = enhanced ? keyboard.encodeKittyKeyEvent(state, event)
      : native.evaluate(event, term._core.coreService.kittyKeyboard.flags, phase).key;
    assert.equal(bytes, expected);
  }
  try {
    const backspace = {key:"Backspace",keyCode:8,altKey:true,getModifierState:()=>false};
    assert.equal(evaluateKeyboardEvent(backspace,false,true,enhanced).key,"\x1b\x7f");
    await exchange("\x1b[2;5H","");
    assert.equal(moveToCellSequence(6,1,term._core._bufferService,false),"\x1b[C\x1b[C");
    await exchange("\x1b[?1049h\x1b[?1h\x1b[2;5H","");
    assert.equal(moveToCellSequence(6,1,term._core._bufferService,true),"\x1bOC\x1bOC");
    await exchange("\x1b[?1049l\x1b[?1l","");
    await exchange("\x1b[?u", "\x1b[?0u");
    await exchange("\x1b[>1u\x1b[?u", "\x1b[?1u");
    key("Enter", "Enter", 1, { shiftKey: true }, "\x1b[13;2u");
    key("c", "KeyC", 1, { ctrlKey: true }, "\x1b[99;5u");
    key("Escape", "Escape", 1, {}, "\x1b[27u");
    await exchange("\x1b[>27u\x1b[?u", "\x1b[?27u");
    key("a", "KeyA", 1, {}, "\x1b[97;;97u");
    key("a", "KeyA", 2, {}, enhanced ? "\x1b[97;1:2;97u" : "\x1b[97;;97u");
    key("a", "KeyA", 3, {}, "\x1b[97;1:3u");
    await exchange("\x1b[<u\x1b[?u", "\x1b[?1u");
    await exchange("\x1b[=4u\x1b[>1u\x1b[<2u\x1b[?u", "\x1b[?0u");
    const restored = enhanced ? "\x1b[?4u" : "\x1b[?0u";
    await exchange("\x1b[=4u\x1b[>1u\x1b[<u\x1b[?u", restored);
    await exchange("\x1b[?1049h\x1b[?u", "\x1b[?0u");
    await exchange("\x1b[=2u\x1b[?1049l\x1b[?u", restored);
    await exchange("\x1b[=4u\x1b[=3;2u\x1b[=1;3u\x1b[?u", "\x1b[?6u");
    await exchange("\x1bc\x1b[?u", "\x1b[?0u");
    console.log(enhanced ? "Netcatty keyboard reference passed" : "xterm keyboard reference passed");
  } finally {
    term.dispose();
  }
}
(async () => { await verify(false); await verify(true); })().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
