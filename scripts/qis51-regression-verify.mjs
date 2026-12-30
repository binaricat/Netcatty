import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { join } from 'node:path';

const dir = process.argv[2] ?? 'evidence/qis51-regression';
const image = name => join(dir, `${name}.png`);
const convert = args => execFileSync('convert', args, { maxBuffer: 8 * 1024 * 1024 });
const pixel = (name, x, y) => convert([image(name), '-format', `%[pixel:p{${x},${y}}]`, 'info:']).toString();
const assert = (condition, message) => { if (!condition) throw new Error(message); };
const selected = 'srgb(205,228,249)';
const background = 'srgb(241,244,248)';
const hovered = 'srgb(233,236,241)';
for (const [file, y, color] of [
  ['private-k0', 350, selected], ['private-k1', 415, selected],
  ['private-k2', 459, selected], ['private-k3', 415, selected],
  ['private-hover', 459, hovered], ['private-exit', 459, background],
  ['private-key-rest', 459, selected], ['private-end', 635, selected],
]) {
  const actual = pixel(file, 30, y - 225);
  assert(actual === color, `${file} y=${y}: expected ${color}, got ${actual}`);
}
for (const [a, b] of [['private-end', 'private-end-again'], ['private-start', 'private-start-again']]) {
  const result = spawnSync('compare', ['-metric', 'AE', '-fuzz', '1%', image(a), image(b), 'null:'], { encoding: 'utf8' });
  assert(result.status === 0 && result.stderr.trim() === '0', `${a}/${b}: AE=${result.stderr.trim()}`);
}
console.log('Keyboard/hover: expected pixels and repeated boundary frames match.');

const W = 180, H = 430;
function windows(name) {
  const data = convert([image(name), '-crop', '180x430+63+5', '+repage', '-depth', '8', 'gray:-']);
  const result = [];
  for (let y = 70; y < H - 20; y++) {
    const mask = Buffer.alloc(2000);
    let dark = 0, n = 0;
    for (let dy = 0; dy < 20; dy++) for (let x = 0; x < 100; x++) {
      const v = data[(y + dy) * W + x] < 150 ? 1 : 0;
      dark += v;
      mask[n++] = v;
    }
    if (dark > 18) result.push([y + 230, createHash('md5').update(mask).digest('hex')]);
  }
  return result;
}
const base = Object.fromEntries(['p-initial', 'p-last'].map(name => [name, windows(name)]));
const hosts = [
  ['10-node', '10node', 'p-initial', 405], ['2fa-gate', '2fa', 'p-initial', 449],
  ['abc-box', 'abclower', 'p-initial', 494], ['ABC-box', 'ABCupper', 'p-initial', 536],
  ['alpha-10', 'alpha10', 'p-initial', 581], ['alpha-2', 'alpha2', 'p-initial', 626],
  ['Alpha-api', 'alphaapi', 'p-last', 305], ['Äpfel-srv', 'apfel', 'p-last', 349],
  ['beta', 'beta', 'p-last', 394], ['db-02', 'db02', 'p-last', 436],
  ['legacy-telnet', 'telnet', 'p-last', 482], ['ünter', 'unter', 'p-last', 526],
  ['zeta-web', 'zeta', 'p-last', 570], ['中文服务器', 'zhongwen-selected', 'p-last', 612],
];
for (const [label, template, viewport, start] of hosts) {
  const hashes = new Set(windows(`search-${template}`).map(([, hash]) => hash));
  const matches = base[viewport].filter(([y, hash]) => y >= start && y <= start + 13 && hashes.has(hash));
  assert(matches.length > 0, `No exact label-mask match for ${label} at ${viewport}:${start}`);
}
console.log('Host label mask order:', hosts.map(h => h[0]).join(' | '));
for (const name of ['search-debian', 'electron-debian']) {
  assert(pixel(name, 36, 298) === 'srgb(168,29,51)', `${name}: Debian background mismatch`);
}
for (const name of ['p-initial', 'electron-mixed']) {
  assert(pixel(name, 36, 194) === 'srgb(0,136,255)', `${name}: fallback background mismatch`);
}
console.log('Avatar background pixels: fallback #0088ff, Debian #a81d33 on both sides.');
for (const [name, x, expected] of [
  ['target-01-local', 799, 'srgb(223,227,233)'],
  ['target-02-new', 799, 'srgb(219,222,229)'],
  ['target-02-new', 909, 'srgb(223,227,233)'],
  ['target-04-host', 799, 'srgb(219,222,229)'],
  ['target-04-host', 906, 'srgb(223,227,233)'],
]) {
  const actual = pixel(name, x, 29);
  assert(actual === expected, `${name} x=${x}: expected ${expected}, got ${actual}`);
}
console.log('Right-pane tab edges: one Local tab, then two tabs before/after host selection.');
