-- Tenants and tax cases.
--
-- A tenant is the data-isolation boundary, such as a household or a
-- business. Every tenant-owned table carries a non-null tenant_id from its
-- first migration, and its primary key starts with it, so later tables can
-- use composite foreign keys that cannot point into another tenant.
--
-- Migrations are forward-only: never edit one that has been released.

CREATE TABLE tenant (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    name text NOT NULL CHECK (name <> '')
);

-- Single-tenant mode, the default, starts with exactly one tenant.
INSERT INTO tenant (name) VALUES ('Standard');

CREATE TABLE tax_case (
    tenant_id uuid NOT NULL REFERENCES tenant (id),
    id uuid NOT NULL DEFAULT uuidv7(),
    label text NOT NULL
        CHECK (char_length(label) BETWEEN 1 AND 100 AND label = btrim(label)),
    PRIMARY KEY (tenant_id, id)
);
