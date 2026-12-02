-- Manually recorded receipts and expenses, with every version kept.
--
-- An entry is one payment of a case. Its content lives in versions: the
-- first is the payment as recorded, every later one a correction or a
-- cancellation. A version is never changed or deleted, so what was
-- recorded before a correction stays visible. Only the latest version of
-- an entry counts.
--
-- The entry id is chosen when the form for a new entry is shown, so the
-- same form sent twice stores one entry, not two.

CREATE TABLE entry (
    tenant_id uuid NOT NULL,
    case_id uuid NOT NULL,
    id uuid NOT NULL,
    PRIMARY KEY (tenant_id, id),
    FOREIGN KEY (tenant_id, case_id) REFERENCES tax_case (tenant_id, id)
);

CREATE INDEX entry_by_case ON entry (tenant_id, case_id);

CREATE TABLE entry_version (
    tenant_id uuid NOT NULL,
    entry_id uuid NOT NULL,
    -- 1 for the payment as first recorded, then counting up without gaps.
    version integer NOT NULL CHECK (version >= 1),
    kind text NOT NULL CHECK (kind IN ('receipt', 'expense')),
    paid_on date NOT NULL,
    -- Whole cents, more than zero and at most 999,999,999.99 euros.
    amount_cents bigint NOT NULL CHECK (amount_cents BETWEEN 1 AND 99999999999),
    description text NOT NULL
        CHECK (char_length(description) BETWEEN 1 AND 200 AND description = btrim(description)),
    -- A cancelled entry no longer counts but stays visible. The version
    -- that cancels it repeats the content of the one before.
    cancelled boolean NOT NULL DEFAULT false,
    recorded_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, entry_id, version),
    FOREIGN KEY (tenant_id, entry_id) REFERENCES entry (tenant_id, id)
);

-- Versions are history. Correcting one means adding the next.
CREATE FUNCTION refuse_entry_version_change() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'entry versions are never changed or deleted; add a new version instead';
END
$$;

CREATE TRIGGER entry_version_is_history
    BEFORE UPDATE OR DELETE ON entry_version
    FOR EACH ROW EXECUTE FUNCTION refuse_entry_version_change();
