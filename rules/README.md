# Tax rule parameters

This directory holds reviewed legal parameters such as thresholds, rates and allowances, grouped by tax year (`rules/<year>/`). Rule *logic* lives in Rust under `src/tax/`. Parameters live here so that a change in the law shows up as a reviewable diff with its source.

Every rule and parameter records:

- a stable rule ID
- the jurisdiction and the period it applies to
- its value, with unit and currency, if it has one
- the legal citation (paragraph, Absatz, Satz, Nr.)
- the source URL and a hash of the source snapshot that was checked
- its review status

A value is only added after it has been checked against the version of the law that applies to that tax year. Today's consolidated text may already contain later amendments.

A rule without a value, such as "profit is receipts minus expenses", records the same, plus the exact text of the sentence it cites, its inputs, its rounding and its scope.

## Source snapshots

Statutes come from the XML download of Gesetze im Internet, one ZIP file per law. Its consolidated text is not the official promulgation, so each source also says what is known about its applicability to the tax year.

The download is rebuilt regularly with a new build date, so a hash of the whole file changes even when the law doesn't. The snapshot hash covers only the text of one paragraph instead: the SHA-256 of its `<textdaten>` element, byte for byte. That element holds the paragraph's text and its footnotes. To check a recorded hash against a fresh download, here for § 11 EStG:

```sh
curl -sSO https://www.gesetze-im-internet.de/estg/xml.zip
unzip -p xml.zip | grep -F '<enbez>§ 11</enbez>' | grep -o '<textdaten>.*</textdaten>' | tr -d '\n' | sha256sum
```

Each paragraph is one line of the XML file, which the command relies on. A different hash means the text or a footnote changed: read the new text, then update the rule, its tests and its help article in separate reviewed commits.

## Files

- [`2026/eur.toml`](2026/eur.toml): the EÜR for 2026.
