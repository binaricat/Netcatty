CREATE TABLE plugins (
  id TEXT PRIMARY KEY,
  enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
  active_version TEXT,
  installed_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE TABLE plugin_versions (
  plugin_id TEXT NOT NULL REFERENCES plugins(id) ON DELETE CASCADE,
  version TEXT NOT NULL,
  manifest_json TEXT NOT NULL,
  archive_sha256 TEXT NOT NULL,
  package_relative_path TEXT NOT NULL,
  installed_at INTEGER NOT NULL,
  PRIMARY KEY (plugin_id, version)
);
CREATE TABLE plugin_runtime_state (
  plugin_id TEXT NOT NULL,
  plugin_version TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'stopped',
  runtime_kind TEXT,
  last_error TEXT,
  quarantined_at INTEGER,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (plugin_id, plugin_version),
  FOREIGN KEY (plugin_id, plugin_version)
    REFERENCES plugin_versions(plugin_id, version) ON DELETE CASCADE
);
CREATE TABLE plugin_crashes (
  plugin_id TEXT NOT NULL,
  plugin_version TEXT NOT NULL,
  crashed_at INTEGER NOT NULL,
  FOREIGN KEY (plugin_id, plugin_version)
    REFERENCES plugin_versions(plugin_id, version) ON DELETE CASCADE
);
CREATE INDEX plugin_crashes_lookup
  ON plugin_crashes(plugin_id, plugin_version, crashed_at);
CREATE TABLE plugin_kv (
  plugin_id TEXT NOT NULL REFERENCES plugins(id) ON DELETE CASCADE,
  key TEXT NOT NULL,
  value_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (plugin_id, key)
);
CREATE TABLE plugin_settings (
  plugin_id TEXT NOT NULL,
  setting_id TEXT NOT NULL,
  scope TEXT NOT NULL CHECK (scope IN ('application', 'workspace', 'host', 'session', 'device')),
  scope_id TEXT NOT NULL,
  value_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (plugin_id, setting_id, scope, scope_id)
);
CREATE INDEX plugin_settings_lookup
  ON plugin_settings(plugin_id, scope, scope_id, setting_id);
CREATE TABLE plugin_view_state (
  plugin_id TEXT NOT NULL,
  view_id TEXT NOT NULL,
  scope_id TEXT NOT NULL,
  state_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (plugin_id, view_id, scope_id)
);
CREATE INDEX plugin_view_state_lookup
  ON plugin_view_state(plugin_id, scope_id, view_id);
CREATE TABLE plugin_permission_grants (
  plugin_id TEXT NOT NULL,
  permission TEXT NOT NULL,
  resource TEXT NOT NULL,
  resource_kind TEXT NOT NULL CHECK (resource_kind IN ('exact', 'directory')),
  declaration_hash TEXT NOT NULL,
  granted_at INTEGER NOT NULL,
  PRIMARY KEY (plugin_id, permission, resource)
);
CREATE TABLE plugin_secrets (
  plugin_id TEXT NOT NULL,
  key TEXT NOT NULL,
  secret_ref TEXT NOT NULL UNIQUE,
  ciphertext BLOB NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (plugin_id, key)
);
CREATE INDEX plugin_secrets_ref_lookup
  ON plugin_secrets(plugin_id, secret_ref);
CREATE TABLE plugin_security_audit (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  plugin_id TEXT NOT NULL,
  event TEXT NOT NULL,
  details_json TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX plugin_security_audit_lookup
  ON plugin_security_audit(plugin_id, created_at DESC);
CREATE TABLE plugin_sync_sidecars (
  plugin_id TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('settings', 'account_baseline', 'crdt_baseline')),
  key TEXT NOT NULL,
  value_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (plugin_id, kind, key)
);
CREATE INDEX plugin_sync_sidecars_lookup
  ON plugin_sync_sidecars(plugin_id, kind, key);
CREATE TABLE plugin_sync_provider_bindings (
  provider_id TEXT PRIMARY KEY,
  plugin_id TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE TABLE plugin_host_preferences (key TEXT PRIMARY KEY, value_json TEXT NOT NULL, updated_at INTEGER NOT NULL);
CREATE TABLE plugin_source_bindings (plugin_id TEXT PRIMARY KEY, source_json TEXT NOT NULL);
PRAGMA user_version = 7;
