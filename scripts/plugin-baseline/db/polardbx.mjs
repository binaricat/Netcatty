import assert from 'node:assert/strict';

// PolarDB-X is the distributed edition. This does not qualify the managed
// PolarDB MySQL service. The V1 catalog uses the same "polardb" selector.
export const polarDBX = [
  'polardbx/polardb-x:v2.5.0_5.4.21-20260918-arm64@sha256:7774f98cb8a9d2ad6a643bb0ef2cf7b72912e7a9b3609dde5eb9fcd5c5a2e365',
  8527, 'probe', 'probe',
];

export function preparePolarDBX(docker, id) {
  const exec = (source) => docker(['exec', id, 'bash', '-ec', source]);
  // The image's published bootstrap account stays inside the disposable
  // container. Only the generated per-run credentials reach the plugin.
  const admin = 'source /home/polarx/polardbx/build/run/bin/polardb-x.sh; $MYSQL_CN -NB --connect-timeout=2';
  let version;
  try {
    version = exec(admin + ' -e "SELECT VERSION()"');
  } catch {
    return false;
  }
  assert.match(version, /-PXC-5\.4\.21-20260918$/, 'Expected the pinned PolarDB-X compute node');
  console.error('PolarDB-X:', version);
  exec(admin + ` <<SQL
CREATE DATABASE probe;
CREATE USER 'probe'@'%' IDENTIFIED BY '$PROBE_PASSWORD';
GRANT ALL ON probe.* TO 'probe'@'%';
SQL`);
  return true;
}
