-- Row-level security on every tenant-owned table.
--
-- Queries for tenant data run in a transaction that switches to the role
-- steuerwork_app and names its tenant in app.tenant_id (see
-- persistence::scoped). That role owns no table and can't bypass row
-- security, so even a query that forgot its tenant condition sees and
-- writes only rows of that tenant, and nothing without one. Superusers
-- and table owners bypass row security, which is why the switch matters:
-- the migrations, the setup and the account tables keep running as the
-- connecting user.
--
-- Roles belong to the whole PostgreSQL cluster, so the role is created
-- only if it doesn't exist yet. Creating it needs a superuser or the
-- CREATEROLE privilege; an operator without either creates it first:
--     CREATE ROLE steuerwork_app NOLOGIN; GRANT steuerwork_app TO <user>;

DO $$
BEGIN
    IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'steuerwork_app') THEN
        BEGIN
            CREATE ROLE steuerwork_app NOLOGIN NOSUPERUSER NOBYPASSRLS;
        EXCEPTION
            -- Another database of the cluster created it just now.
            WHEN duplicate_object OR unique_violation THEN NULL;
        END;
    END IF;
    -- A superuser may switch to any role; anyone else needs membership.
    IF NOT (SELECT rolsuper FROM pg_roles WHERE rolname = current_user)
        AND NOT pg_has_role(current_user, 'steuerwork_app', 'SET')
    THEN
        EXECUTE format('GRANT steuerwork_app TO %I', current_user);
    END IF;
END
$$;

GRANT USAGE ON SCHEMA public TO steuerwork_app;

-- No DELETE: tenant data is never deleted by the application, and entry
-- versions refuse changes anyway.
GRANT SELECT, INSERT, UPDATE ON tax_case, eligibility_answer, entry, entry_version, import_batch
    TO steuerwork_app;

ALTER TABLE tax_case ENABLE ROW LEVEL SECURITY;
ALTER TABLE eligibility_answer ENABLE ROW LEVEL SECURITY;
ALTER TABLE entry ENABLE ROW LEVEL SECURITY;
ALTER TABLE entry_version ENABLE ROW LEVEL SECURITY;
ALTER TABLE import_batch ENABLE ROW LEVEL SECURITY;

-- Without app.tenant_id the condition is NULL: no row is visible and no
-- row can be written.
CREATE POLICY tenant_isolation ON tax_case
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_isolation ON eligibility_answer
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_isolation ON entry
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_isolation ON entry_version
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', true), '')::uuid);
CREATE POLICY tenant_isolation ON import_batch
    USING (tenant_id = NULLIF(current_setting('app.tenant_id', true), '')::uuid);
