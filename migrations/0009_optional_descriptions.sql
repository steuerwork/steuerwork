-- A payment needs a description or a document reference, not both.
--
-- The document named by the reference says what the payment was for, so
-- a description may be left out when there is one. Without either the
-- payment couldn't be traced, which the database refuses. Existing
-- versions all have a description and stay valid.

ALTER TABLE entry_version
    ALTER COLUMN description DROP NOT NULL,
    DROP CONSTRAINT entry_version_description_check,
    ADD CONSTRAINT entry_version_description_check
        CHECK (char_length(description) BETWEEN 1 AND 300 AND description = btrim(description)),
    ADD CONSTRAINT entry_version_traceable
        CHECK (description IS NOT NULL OR reference IS NOT NULL);
