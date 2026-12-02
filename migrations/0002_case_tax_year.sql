-- The tax year a case is about.
--
-- New cases always get one. It stays nullable only because cases created
-- before this column existed have no year, and none can be made up for
-- them; the application shows such a case as lacking its year.

ALTER TABLE tax_case
    ADD COLUMN tax_year smallint CHECK (tax_year BETWEEN 1000 AND 9999);
