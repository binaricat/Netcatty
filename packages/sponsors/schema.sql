CREATE TABLE IF NOT EXISTS releases (
  version INTEGER PRIMARY KEY,
  published TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')),
  providers TEXT NOT NULL CHECK(json_valid(providers))
);
CREATE TABLE IF NOT EXISTS daily (day TEXT PRIMARY KEY, requests INTEGER NOT NULL);
