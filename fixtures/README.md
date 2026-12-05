# Test fixtures

Synthetic test cases only. Real taxpayer data never belongs here, not even anonymised.

Each golden fixture records:

- its synthetic input facts
- the expected results, derived **independently** of the code under test (by hand, from an official reference calculator within its terms of use, or from a reviewed workpaper), with that derivation written down
- the legal source and the tax year
- the assumptions it relies on and the coverage it exercises
- who reviewed it, and when

There are no golden tax fixtures yet. `import/` holds synthetic files for the table import, with how they were made.
