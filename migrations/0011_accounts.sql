-- Accounts, how they sign in, which tenants they belong to, and their
-- sessions.
--
-- An account is a person who signs in. It is not tenant-owned: one
-- account can belong to several tenants through memberships. How it signs
-- in lives in identities, one row per method, so a password and later
-- passkeys or an OpenID Connect login can sit side by side.

CREATE TABLE account (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    -- Lowercase, so the same name can't be registered twice in two cases.
    username text NOT NULL UNIQUE CHECK (username ~ '^[a-z0-9._-]{3,40}$'),
    display_name text NOT NULL
        CHECK (char_length(display_name) BETWEEN 1 AND 60 AND display_name = btrim(display_name)),
    created_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE identity (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    account_id uuid NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    method text NOT NULL CHECK (method IN ('password')),
    -- For a password, its argon2id PHC string; never the password itself.
    secret text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

-- One password per account; other methods may have several rows.
CREATE UNIQUE INDEX one_password_per_account ON identity (account_id) WHERE method = 'password';

CREATE TABLE membership (
    tenant_id uuid NOT NULL REFERENCES tenant (id),
    account_id uuid NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    role text NOT NULL CHECK (role IN ('owner', 'editor', 'viewer')),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, account_id)
);

-- A signed-in browser. The token itself is only in the browser's cookie;
-- the server keeps its SHA-256, so a copy of this table signs nobody in.
CREATE TABLE session (
    token_hash bytea PRIMARY KEY CHECK (octet_length(token_hash) = 32),
    account_id uuid NOT NULL,
    -- The tenant the session works in, which must be one of the account's.
    tenant_id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    last_seen_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY (tenant_id, account_id) REFERENCES membership (tenant_id, account_id) ON DELETE CASCADE
);

CREATE INDEX session_by_account ON session (account_id);
