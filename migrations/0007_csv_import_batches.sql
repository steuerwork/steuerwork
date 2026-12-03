-- Import batches from uploaded CSV files, with the file's name and hash.
--
-- The file itself is not kept. Its name is the label the browser sent,
-- cleaned of path components and control characters; the hash is of the
-- bytes whose rows were taken over. Pasted batches have neither.

ALTER TABLE import_batch
    DROP CONSTRAINT import_batch_source_check,
    ADD CONSTRAINT import_batch_source_check CHECK (source IN ('paste', 'csv')),
    ADD COLUMN file_name text
        CHECK (char_length(file_name) BETWEEN 1 AND 255 AND file_name !~ '[[:cntrl:]]'),
    ADD COLUMN file_sha256 bytea CHECK (octet_length(file_sha256) = 32),
    ADD CONSTRAINT import_batch_file_of_file_sources
        CHECK ((source = 'paste') = (file_name IS NULL)
               AND (file_name IS NULL) = (file_sha256 IS NULL));
