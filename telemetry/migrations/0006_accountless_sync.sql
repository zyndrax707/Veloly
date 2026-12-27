CREATE TABLE IF NOT EXISTS sync_groups (
  sync_id TEXT PRIMARY KEY NOT NULL,
  ciphertext TEXT,
  revision INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS sync_devices (
  token_hash TEXT PRIMARY KEY NOT NULL,
  sync_id TEXT NOT NULL,
  created_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS sync_devices_group_idx ON sync_devices(sync_id);

CREATE TABLE IF NOT EXISTS sync_invites (
  invite_hash TEXT PRIMARY KEY NOT NULL,
  sync_id TEXT NOT NULL,
  expires_at INTEGER NOT NULL,
  used_at INTEGER
);

CREATE INDEX IF NOT EXISTS sync_invites_expiry_idx ON sync_invites(expires_at);
