-- HTTP record serialization/expiry is owned by tower-sessions-sqlx-store.
CREATE TABLE tower_sessions (
    id TEXT PRIMARY KEY NOT NULL,
    data BLOB NOT NULL,
    expiry_date INTEGER NOT NULL
);
CREATE INDEX tower_sessions_expiry ON tower_sessions(expiry_date);

-- Authorization is separate from middleware records: a late save cannot issue
-- a new grant or change its credential version. No Core IDs are persisted.
CREATE TABLE session_grants (
    token TEXT PRIMARY KEY NOT NULL,
    account_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    credential_version INTEGER NOT NULL,
    expires_at_ns INTEGER NOT NULL
);
CREATE INDEX session_grants_account ON session_grants(account_id);
CREATE INDEX session_grants_expiry ON session_grants(expires_at_ns);
