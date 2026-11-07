"use strict";
// Host-owned profiles. Public tokens and data come only from the contract registry.
const registry = require('./generated/database-drivers.json');
function resolveProfile(driverId, variant) {
  const driver = registry.find(d => d.id === driverId);
  if (!driver) throw Error('Driver not packaged');
  let profile;
  if (driver.variants) {
    profile = driver.variants.find(v => v.id === variant);
    if (!profile) throw Error('Choose a supported database variant');
  } else {
    if (variant !== undefined) throw Error('Database variant does not match driver');
    profile = { ...driver, authPolicy: driver.wireFamily === 'postgres' ? 'postgres' : 'mysql', metadata: driver.wireFamily === 'postgres' ? 'pg' : 'mysql', modeCheck: 'none' };
  }
  if (!['postgres', 'mysql'].includes(profile.wireFamily)) throw Error('Database variant driver not packaged');
  return profile;
}
function metadataQueries(profile) {
  if (profile.metadata === 'mysql') return {
    tables: 'SELECT table_name, table_type FROM information_schema.tables WHERE table_schema = DATABASE() ORDER BY table_name LIMIT 32',
    columns: 'SELECT column_name, data_type, is_nullable, column_key FROM information_schema.columns WHERE table_schema=DATABASE() AND table_name=? ORDER BY ordinal_position LIMIT 32',
  };
  const prefix = profile.metadata === 'sys' ? 'sys' : 'pg';
  return {
    tables: 'SELECT table_name, table_type FROM information_schema.tables WHERE table_schema = current_schema() ORDER BY table_name LIMIT 32',
    columns: `SELECT c.column_name, c.data_type, c.is_nullable, EXISTS (SELECT 1 FROM ${prefix}_catalog.${prefix}_index i JOIN ${prefix}_catalog.${prefix}_class r ON r.oid=i.indrelid JOIN ${prefix}_catalog.${prefix}_namespace n ON n.oid=r.relnamespace JOIN ${prefix}_catalog.${prefix}_attribute a ON a.attrelid=r.oid AND a.attnum=ANY(i.indkey) WHERE i.indisprimary AND n.nspname=c.table_schema AND r.relname=c.table_name AND a.attname=c.column_name) FROM information_schema.columns c WHERE c.table_schema=current_schema() AND c.table_name=$1 ORDER BY c.ordinal_position LIMIT 32`,
  };
}
async function validateServerMode(client, profile) {
  if (profile.modeCheck !== 'pg-compatibility') return;
  const result = await client.execute('SELECT datcompatibility FROM pg_catalog.pg_database WHERE datname = current_database()', [], 1);
  if (result.rows.length !== 1 || !['PG', 'P'].includes(result.rows[0][0])) throw Error('Unsupported database compatibility mode');
}
module.exports = { resolveProfile, metadataQueries, validateServerMode };
