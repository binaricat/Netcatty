// Only the three exact collector strings from the pinned package are accepted.
// These replies are synthetic and the commands are never executed.
import assert from 'node:assert/strict';
import { resolve } from 'node:path';

export function collectorsFor(host, packages) {
  const collectors = host('tsx/cjs/api').require(
    resolve(packages, 'monitor/src/domain/collectors.ts'), import.meta.filename,
  );
  const approved = new Map([
    [collectors.buildPrimaryStatsCommand(), 'primary'],
    [collectors.buildLinuxDiskCommand(), 'disk'],
    [collectors.buildGpuProbeCommand(), 'gpu'],
  ]);
  assert.equal(approved.size, 3);
  return approved;
}

export function metrics(label, cpu, n) {
  return [
    'OSFAM:linux', `CPURAW:${1500 + n * 100} ${800 + n * (100 - cpu)} 4 0`, 'CORES:4',
    'MEMINFO:8388608 2097152 262144 1048576 1048576 1048576 2097152 524288 4194304',
    `NET:eth0:${n * 75000}:${n * 9600}`, `DISKIO:${100 + n};sda:${n * 100}:${n * 20}`,
    'PARTITIONIO:', 'DISKMOUNTS:', `HOST:${label}`, 'OS:Debian 12', 'KERNEL:6.1.0',
    `UPTIME:${5000 + n}`, 'LOAD:0.40 0.35 0.30',
  ].join('|') + '\n';
}
