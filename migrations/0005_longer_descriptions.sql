-- Descriptions may hold up to 300 characters.
--
-- An imported bank row puts the counterparty and the purpose of a
-- transfer together into one description, which often runs past 200
-- characters. Existing versions stay valid: only the upper bound rises.

ALTER TABLE entry_version
    DROP CONSTRAINT entry_version_description_check,
    ADD CONSTRAINT entry_version_description_check
        CHECK (char_length(description) BETWEEN 1 AND 300 AND description = btrim(description));
