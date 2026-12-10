-- Unknown history remains NULL when migrating existing accounts. Epoch seconds
-- here are independent from the session grant's epoch nanoseconds.
ALTER TABLE users ADD COLUMN first_signup INTEGER;
ALTER TABLE users ADD COLUMN first_signup_ip TEXT;
ALTER TABLE users ADD COLUMN last_login INTEGER;
ALTER TABLE users ADD COLUMN last_login_ip TEXT;
ALTER TABLE users ADD COLUMN password_changed_at INTEGER;
ALTER TABLE users ADD COLUMN failed_login_attempts INTEGER;
ALTER TABLE users ADD COLUMN lockout_seconds INTEGER;
