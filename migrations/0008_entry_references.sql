-- An optional reference to the document behind a payment, such as an
-- invoice number. It belongs to the version, so a correction can add or
-- change it and the earlier value stays visible. Not unique: an invoice
-- paid in parts names the same document several times.

ALTER TABLE entry_version
    ADD COLUMN reference text
        CHECK (char_length(reference) BETWEEN 1 AND 50
               AND reference = btrim(reference)
               AND reference !~ '[[:cntrl:]]');
