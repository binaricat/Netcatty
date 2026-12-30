import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';
import { test } from 'node:test';

const script = fileURLToPath(new URL('./update-nix-release.js', import.meta.url));
const stable = '2.0.0';
const sri = bytes => 'sha256-' + createHash('sha256').update(bytes).digest('base64');

function run(arches, verify, version = stable) {
  const dir = mkdtempSync(join(tmpdir(), 'netcatty-nix-release-'));
  try {
    mkdirSync(join(dir, 'nix'));
    mkdirSync(join(dir, 'artifacts'));
    const release = join(dir, 'nix/release.nix');
    writeFileSync(release, 'unchanged');
    for (const arch of ['x86_64', ...arches]) {
      writeFileSync(join(dir, 'artifacts', `Netcatty-${version}-linux-${arch}.AppImage`), arch);
    }
    const result = spawnSync(process.execPath, [script, '--artifacts', join(dir, 'artifacts'), '--version', 'v' + version], { cwd: dir, encoding: 'utf8' });
    verify(result, readFileSync(release, 'utf8'));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

test('rejects manual RC packages without changing stable metadata', () => {
  run(['aarch64'], (result, text) => {
    assert.notEqual(result.status, 0);
    assert.match(result.stderr, /Expected stable version/);
    assert.equal(text, 'unchanged');
  }, '2.0.1-rc.1');
});

for (const arch of ['aarch64', 'arm64']) {
  test(`uses exact ${arch} AppImage filename and digest`, () => {
    run([arch], (result, text) => {
      assert.equal(result.status, 0, result.stderr);
      assert.equal(text, `{
  version = "${stable}";

  sources = {
    x86_64-linux = {
      appImageArch = "x86_64";
      hash = "${sri('x86_64')}";
    };
    aarch64-linux = {
      appImageArch = "${arch}";
      hash = "${sri(arch)}";
    };
  };
}
`);
    });
  });
}
for (const arches of [[], ['aarch64', 'arm64']]) {
  test(`refuses ${arches.length} ARM candidates without changing metadata`, () => {
    run(arches, (result, text) => {
      assert.notEqual(result.status, 0);
      assert.match(result.stderr, /Expected exactly one ARM Linux AppImage/);
      assert.equal(text, 'unchanged');
    });
  });
}
