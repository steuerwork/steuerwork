# Tax rule parameters

This directory holds reviewed legal parameters such as thresholds, rates and allowances, grouped by tax year (`rules/<year>/`). Rule *logic* lives in Rust under `src/tax/`. Parameters live here so that a change in the law shows up as a reviewable diff with its source.

Every parameter records:

- a stable rule ID
- the jurisdiction and the period it applies to
- its value, with unit and currency
- the legal citation (paragraph, Absatz, Satz, Nr.)
- the source URL and a hash of the source snapshot that was checked
- its review status

A value is only added after it has been checked against the version of the law that applies to that tax year. Today's consolidated text may already contain later amendments.

There are no rules yet.
