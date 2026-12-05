CREATE TABLE users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('USER', 'ADMIN')),
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    credential_version INTEGER NOT NULL DEFAULT 0 CHECK (credential_version >= 0)
);
