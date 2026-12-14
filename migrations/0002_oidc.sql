-- Add OIDC subject linking and single-use PKCE/state storage

ALTER TABLE users ADD COLUMN oidc_subject TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS idx_users_oidc_subject
    ON users(oidc_subject)
    WHERE oidc_subject IS NOT NULL;

CREATE TABLE IF NOT EXISTS oidc_states (
    state TEXT PRIMARY KEY,
    nonce TEXT NOT NULL,
    code_verifier TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
);

CREATE INDEX IF NOT EXISTS idx_oidc_states_expires_at ON oidc_states(expires_at);
