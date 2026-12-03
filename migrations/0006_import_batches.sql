-- Payments taken over from a pasted table, with where each came from.
--
-- An import batch is one commit of an import: the rows of one paste
-- that the user confirmed. Its id is handed out with the import form, so
-- the same form sent twice stores one batch, not two. The hash of the
-- table's content recognises the same records sent again in a new form.
-- The pasted text itself is not kept.

CREATE TABLE import_batch (
    tenant_id uuid NOT NULL,
    case_id uuid NOT NULL,
    id uuid NOT NULL,
    -- Files (CSV, ODS) will follow with their name and file hash.
    source text NOT NULL CHECK (source IN ('paste')),
    -- SHA-256 of the cells, trimmed, independent of how they were written.
    content_sha256 bytea NOT NULL CHECK (octet_length(content_sha256) = 32),
    -- How the table was read: delimiter, number format, first line read
    -- and which column held what, columns counted from 1. Text values.
    mapping jsonb NOT NULL CHECK (jsonb_typeof(mapping) = 'object'),
    created_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, id),
    -- Lets entries point at a batch of their own case only.
    UNIQUE (tenant_id, case_id, id),
    FOREIGN KEY (tenant_id, case_id) REFERENCES tax_case (tenant_id, id)
);

CREATE INDEX import_batch_by_content ON import_batch (tenant_id, case_id, content_sha256);

CREATE FUNCTION refuse_import_batch_change() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'import batches are records of what happened and are never changed or deleted';
END
$$;

CREATE TRIGGER import_batch_is_history
    BEFORE UPDATE OR DELETE ON import_batch
    FOR EACH ROW EXECUTE FUNCTION refuse_import_batch_change();

-- An imported entry names its batch and the source line of its row, the
-- line on which the row starts. Entries recorded by hand have neither.
ALTER TABLE entry
    ADD COLUMN import_batch_id uuid,
    ADD COLUMN source_line integer CHECK (source_line >= 1),
    ADD CONSTRAINT entry_import_source_complete
        CHECK ((import_batch_id IS NULL) = (source_line IS NULL)),
    ADD CONSTRAINT entry_import_batch_of_same_case
        FOREIGN KEY (tenant_id, case_id, import_batch_id)
        REFERENCES import_batch (tenant_id, case_id, id),
    ADD CONSTRAINT entry_one_per_source_line
        UNIQUE (tenant_id, import_batch_id, source_line);
