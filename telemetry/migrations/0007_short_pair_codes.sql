CREATE TABLE IF NOT EXISTS sync_pair_codes (
  code TEXT PRIMARY KEY NOT NULL CHECK (length(code) = 4),
  sync_id TEXT NOT NULL,
  source_token_hash TEXT NOT NULL,
  source_public_key TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS sync_pair_codes_group_idx ON sync_pair_codes(sync_id, expires_at);

CREATE TABLE IF NOT EXISTS sync_pair_requests (
  request_id TEXT PRIMARY KEY NOT NULL,
  sync_id TEXT NOT NULL,
  pair_code TEXT NOT NULL,
  target_token_hash TEXT NOT NULL,
  target_public_key TEXT NOT NULL,
  source_public_key TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'approved', 'denied')),
  encrypted_payload TEXT
);

CREATE INDEX IF NOT EXISTS sync_pair_requests_group_idx ON sync_pair_requests(sync_id, state, expires_at);
CREATE INDEX IF NOT EXISTS sync_pair_requests_target_idx ON sync_pair_requests(request_id, target_token_hash);
