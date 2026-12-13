# The case file (`steuerwork-case`, version 1)

The Zusammenfassung of a tax case offers the whole case as one JSON file, at `/cases/{id}/case.json`. It is meant for keeping, for a tax adviser's tools and for other programs. It holds everything recorded about the case, every correction included, and the result SteuerWork worked out from it, with the rules and sources behind it.

SteuerWork can't read the file back in yet; restoring a case belongs to backup and restore.

## Conventions

- UTF-8 JSON, one object, indented, ending in a line break. The file name is `steuerfall-{Steuerjahr}-{Prüfcode}.json`.
- **Amounts are strings**, never JSON numbers: euros with a point and exactly two decimal places, a leading `-` when negative (`"1234.50"`, `"-0.05"`). Read them as exact decimals or as integer cents, never as floating point.
- Dates are ISO 8601 (`"2026-01-31"`); times are UTC with a `Z` (`"2026-02-03T11:30:00.5Z"`), with as many fractional digits as needed.
- Codes are lowercase `snake_case` and stable. A field that has no value is `null`, never left out, unless this document says otherwise.
- `format_version` counts up whenever a change could make an older reader misread the file. Adding a field does not count it up; a reader ignores fields it doesn't know.

## Top level

| Field | Content |
|---|---|
| `format` | Always `"steuerwork-case"`. |
| `format_version` | `1`. |
| `created_with` | The program and its version, such as `"SteuerWork 0.1.0"`. |
| `data_code` | The Prüfcode, eight hex digits, the same as on the Zusammenfassung and in the CSV file's name. It changes whenever the year, an answer, an entry or a rule of the year changes. It tells versions of a case apart; it is no signature. |
| `case` | `id` (UUID), `label`, `tax_year` (a number, or `null` for old cases without one). |
| `interview` | Every question of the Steuerinterview in interview order (below). |
| `entries` | Every entry with all its versions (below). |
| `result` | The EÜR profit, or why there is none (below). |

## `interview`

One object per question: `question` (the stable key, such as `"resident_all_year"`), `title` (the German short title shown in SteuerWork) and `answer`:

- `"yes"`, `"no"`: answered.
- `"unknown"`: answered with „Weiß nicht“. It blocks the result until cleared up.
- `"unanswered"`: no answer yet.

## `entries`

Ordered like the Zusammenfassung: by the payment date of the latest version, then by `id`. Each entry has an `id` (UUID) and `versions`, oldest first. Only the latest version counts, and only if it isn't cancelled. A version has:

| Field | Content |
|---|---|
| `version` | 1 for the payment as first recorded, then counting up without gaps. |
| `recorded_at` | When the version was stored. |
| `kind` | `"receipt"` (Einnahme) or `"expense"` (Ausgabe). |
| `paid_on` | Payment date. |
| `amount` | Always positive; `kind` says the direction. |
| `description` | Text, or `null`. |
| `reference` | The document number (Beleg-Nr.), or `null`. |
| `cancelled` | `true` for the version that cancels the entry; it repeats the values before it. |

## `result`

`status` says which of two forms follows.

**`"calculated"`**: the case is within the supported scope.

| Field | Content |
|---|---|
| `tax_year` | The year the rules are for. |
| `receipts`, `expenses` | `amount` (sum of the counted payments of that kind) and `count`. |
| `profit` | Receipts minus expenses; negative for a loss. |
| `steps` | The trace in calculation order: `quantity` (`receipts`, `expenses`, `profit`), `amount`, and `rule` with `id`, `version`, `citation` and `source` (`id`, `title`, `url`, `retrieved` date, `snapshot_sha256` of the text the rule rests on). |
| `assumptions` | What the result relies on and SteuerWork can't check: `all_payments_entered` (every payment of the year is entered, none twice), `only_business_payments` (no private payments among them). |

**`"blocked"`**: `reasons`, never empty, each with a `reason` code and, where it has one, a further field:

| `reason` | Further field | Meaning |
|---|---|---|
| `year_missing` | | The case has no tax year. |
| `year_unsupported` | `tax_year` | SteuerWork has no rules for that year. |
| `unanswered` | `question` | The question has no answer yet. |
| `unknown_answer` | `question` | Answered with „Weiß nicht“. |
| `out_of_scope` | `question` | The answer puts the case outside the supported scope. |
| `paid_in_other_year` | `count` | Entries with a payment date outside the tax year. |
| `too_large` | | A sum is too large to calculate exactly. |

The fields `question`, `tax_year` and `count` appear only with the reasons above.

## What the file is not

It is no tax return, no official form and no ELSTER data. It names no form lines, since their mapping to the Anlage EÜR has not been officially verified. The profit is neither taxable income nor a tax.
