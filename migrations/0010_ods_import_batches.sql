-- Import batches from LibreOffice Calc files (ODS), which keep the file's
-- name and hash like CSV files.

ALTER TABLE import_batch
    DROP CONSTRAINT import_batch_source_check,
    ADD CONSTRAINT import_batch_source_check CHECK (source IN ('paste', 'csv', 'ods'));
