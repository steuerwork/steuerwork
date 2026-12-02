# Source and data licences

The AGPL covers SteuerWork's code. It does not automatically cover legal texts, administrative documents, datasets or model weights. This file records the terms of each external source the project stores, indexes or redistributes, at the level of the individual document and version.

For each source, record its title, issuing body, URL, retrieval date, content hash, the legal basis for reuse (for example official works under § 5 UrhG), any attribution or modification requirements, and whether it may be redistributed.

Commercial commentary, textbooks and publisher annotations are excluded unless explicit rights have been obtained. Linking to a source without storing it is always possible.

## Stored sources

| Source | Issuing body | Stored as | Retrieved | Basis for reuse | Redistribution |
|---|---|---|---|---|---|
| Einkommensteuergesetz (EStG), § 4 Abs. 3 Satz 1 and § 11 Abs. 1 Satz 1, Abs. 2 Satz 1, consolidated text from [Gesetze im Internet](https://www.gesetze-im-internet.de/estg/) | Bundesministerium der Justiz und für Verbraucherschutz, Bundesamt für Justiz | the quoted sentences in [`rules/2026/eur.toml`](rules/2026/eur.toml), with a SHA-256 of each paragraph's text | 2026-12-03 | Statutes are official works without copyright (§ 5 Abs. 1 UrhG). The quotes are verbatim and unchanged. | Yes |

Only the cited sentences are stored, not the downloaded files. The consolidated text is not the official promulgation in the Bundesgesetzblatt.
