# Changelog

Notable changes to SteuerWork, written for the people who run and use it.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Dates are YYYY-MM-DD.

SteuerWork is in early development. It calculates no tax and transmits nothing to the tax administration.

## [Unreleased]

### Added
- SteuerWork now always asks for a login. On the first start it prints a one-time setup code; the setup page asks for it and creates the first account. Existing tax cases stay.
- „Anmelden“ and „Abmelden“; the name in the header opens a small menu with the Bereich and „Abmelden“. A login ends after 12 hours without use and after 14 days at the latest.
- A form from an earlier login or from another website is refused with „Formular abgelaufen“, and nothing changes.
- An account can belong to several Bereiche, such as a household and a practice, and switches between them in the menu under its name. Each Bereich only shows its own tax cases.
- An account with the role „Nur lesen“ sees the tax cases of a Bereich but changes nothing in it.
- „Passwort ändern“ in the menu under the name. It ends every other login of the account; this browser stays signed in.
- After five failed logins for a name within 15 minutes, further attempts wait, from one minute up to 15.
- The database itself keeps each Bereich's data apart (row-level security). Its user needs `CREATEROLE` once, or the role `steuerwork_app` created beforehand.
- A SteuerWork older than the one that last updated the database refuses to start and names both schema versions, instead of working with data it may misread. `reset-password` checks the same.
- Passwords need at least 12 characters and can be shown while typing. `steuerwork reset-password USERNAME` sets a new random password on the server.

- A web interface in German, started with `steuerwork serve`. Its overview page lists tax cases and creates new ones with a name and a tax year.
- Tax cases are stored in PostgreSQL (version 18 or newer) and survive a restart.
- Each tax case has a Steuerinterview: 16 yes/no questions check whether the case fits what this preview supports, an EÜR 2026 for one freelance activity under the Kleinunternehmer rules.
- An answer outside that scope, and every „Weiß nicht“, blocks the case and explains why. Each question says why it is asked; every answer can be changed later.
- If an answer was changed in another tab in the meantime, saving shows the stored answer instead of overwriting it.
- Each tax case has a page for its Einnahmen und Ausgaben: every payment is entered with its kind, payment date, amount and description, and the page adds up receipts and expenses.
- New payments are entered in a table on the Einnahmen und Ausgaben page, one row per payment, also without JavaScript. A „Spalten“ panel explains each column once for all rows.
- Saved payments are rows of the same table, by payment date: change them in place, each change a new version, or tick „Storno“ to cancel one. Cancelled payments stay visible, struck through.
- One „Speichern“ stores new rows, changes and cancellations together, or nothing. A payment changed elsewhere meanwhile is never overwritten: its row shows the stored values and what was typed.
- A clock icon beside the row number of a saved payment leads to its history; a „?“ in each column heading leads to the column's explanation.
- Saving the table checks every filled or changed row; each wrong cell is marked and listed, and everything typed stays. Empty rows are left out.
- In the table, the amount's sign tells the kind: without a sign an Einnahme, with a minus an Ausgabe. The first column takes the Belegnummer instead.
- The table looks like a spreadsheet: a grid of cells that keep their size. Its header row stays at the top of the window while the rows scroll by.
- Columns start at widths that fit invoice numbers, dates and amounts; Beschreibung takes the rest, so the table starts out as wide as the content.
- With JavaScript, the line between two columns can be dragged, or moved with the arrow keys, to give one column more room than its neighbour.
- The table's right edge widens Beschreibung; beyond the content the table scrolls sideways. Column widths are remembered in a cookie.
- A wrong cell gets an outline and a corner mark; its message shows next to it while the cell has focus or the pointer, and all messages are listed above.
- A payment date typed short is completed to the tax year: 15.3. and 15.3.26 become 15.03.2026, in the table and in the correction form. Saving stores it at once.
- With JavaScript, dates and amounts in the table take their usual form as soon as a cell is left, such as 01.01.2026 or -1.234,50.
- With JavaScript, a cell of the table is checked as soon as it is left: a value saving would refuse, such as 31.04. or 12,505, is marked at once with the same message.
- A marked cell loses its mark, and its line in the list of errors, as soon as it holds a value that saving accepts. Empty cells are only checked on saving.
- With JavaScript, a calendar icon in each date cell, or Alt+Down, opens the browser's own calendar; the chosen day is written as 15.03.2026. Choosing can be undone like typing.
- With JavaScript, the table is used like a spreadsheet: arrow keys, Tab, Enter, Home and End move between cells, and Tab reaches the table at the cell last used.
- Typing into a selected cell replaces its value, F2 or Enter edits it in place, and Escape puts back what the cell held before. Enter in the table no longer saves; the button does.
- All keys of the table are listed under „Tastatur“ above it, folded away until opened.
- With JavaScript, several cells of the table can be selected: Shift with the arrow keys or a click, whole rows with Shift+Space or a click on the row number.
- Whole columns are selected with Ctrl+Space or a click on the column heading. Screen readers hear what is selected.
- Ctrl+C copies the selected cells, as tab-separated text and as a table, so they can be pasted into a spreadsheet or a text.
- Ctrl+V pastes cells copied from a spreadsheet or the table itself, from the active cell on or into the selection; rows are added as needed.
- Pasted dates and amounts take their usual form at once. One copied value pasted into a selection fills all of it; cancelled payments are passed over.
- With JavaScript, buttons above the table insert an empty row below the current one and remove new rows; saved payments are cancelled with Storno instead.
- Rückgängig and Wiederholen (Ctrl+Z, Ctrl+Y) step back and forth through typing, pasting, clearing, Storno ticks and rows until the table is saved.
- Alt+Einfg and Alt+Entf insert and remove rows from the keyboard; Entf empties the selected cells.
- With JavaScript, „Weitere Zeilen“ adds rows without reloading the page, and Enter in the last row adds one.
- Leaving the Einnahmen und Ausgaben page with changes in the table that aren't saved yet asks first. Saving, or taking every change back, asks nothing.
- Amounts in forms are shown with thousands separators, such as 1.200,00.
- A payment may name its Belegnummer, such as an invoice number. The list, the entry page with its history and the correction form show it.
- A payment needs a description or a Belegnummer, not both: the document says what was paid. A payment without a description is listed by its Belegnummer.
- Typed amounts may also be written as 15.50, 1 200,50 or 15,- (whole euros). Imported tables keep their stricter reading with the chosen number format.
- Amounts are entered the German way, such as 1.234,50. An amount that could be read two ways, such as 12.50, is refused with an example instead of being guessed.
- Only payments made in the case's tax year can be entered, and the payment date counts, not the invoice date.
- Saving the same form twice, for example by a double click, records the payment only once.
- „Aus Tabelle einfügen“ on the Einnahmen und Ausgaben page previews payments pasted from a spreadsheet or online banking, also without JavaScript. Nothing is stored before „Zahlungen übernehmen“.
- The preview names the delimiter it detected and suggests which column holds the date, the amount and the description, with Soll/Haben read as on a bank statement. Each choice can be changed.
- Every pasted row shows what it would become or why it can't: unreadable dates or amounts, other currencies, payments from another year. Totals cover only the readable rows.
- „Zahlungen übernehmen“ stores exactly the payments the preview shows, all at once or none. If anything changed since the preview, the new preview is shown instead.
- Pasted rows already recorded, or repeated within the paste, are marked and left out unless ticked. Pasting the same table again says when it was taken over before.
- Sending the same import twice stores its payments once; a page afterwards sums up what was taken over.
- „Aus Tabelle einfügen“ also reads CSV files of up to 10 MiB, such as bank exports, through the same preview, also without JavaScript.
- The character set of a CSV file is chosen, UTF-8 or Windows-1252, never guessed. A file that doesn't fit the choice is refused with the line and what to choose instead.
- „Aus Tabelle einfügen“ also reads LibreOffice Calc files (ODS) directly. A file with several sheets offers a choice of „Tabellenblatt“.
- „Aus Tabelle einfügen“ also takes over a column with the Beleg-Nr., such as an invoice number, and shows it in the preview. A column named „Beleg-Nr.“ or „Rechnungsnummer“ is recognised.
- A CSV file exported by SteuerWork reads back in completely, Beleg-Nr. and text starting with = or - included.
- Amounts and dates from an ODS file are read exactly as stored, not as shown, so rounded display or two-digit years don't matter.
- Formulas count with the result the file stored, and the preview says so. An amount with more than two decimal places is rounded to cents and marked.
- Hidden or filtered rows of an ODS file are read too, as a CSV export would; the preview says how many there are.
- Excel files (XLSX and XLS) and password-protected ODS files are recognised and refused with a hint how to save them.
- A chosen file isn't kept on the server between previews; the page sends it back with every preview. The taken-over import records the file's name and a checksum.
- A description may be up to 300 characters long. Long references without spaces wrap inside the list instead of widening it.
- A saved payment can be corrected or cancelled (storniert). Both keep the earlier values: each entry shows every version, and only the latest one counts.
- If an entry was corrected in another tab in the meantime, saving shows the stored values first instead of overwriting them.
- Each tax case has a Berechnung page with the profit of the EÜR: receipts minus expenses of the tax year, in exact cents. A loss keeps its minus sign.
- The Berechnung shows each step with the rule and the paragraph of the EStG it rests on, links to the legal text, and the assumptions the result depends on.
- While the Steuerinterview is open, unclear or outside the supported scope, the Berechnung shows no profit and names every reason, with a link to resolve it.
- The Berechnung draws a bar beside Betriebseinnahmen, Betriebsausgaben and the Gewinn, all to one scale, so their sizes compare at a glance. A loss bar is hatched.
- The Berechnung shows Einnahmen and Ausgaben per month as a table with bars, so it is easy to see when in the year money came in and went out.
- Each tax case has its own Übersicht: the one next step as a button, the steps done so far with a progress bar, and Einnahmen, Ausgaben and Gewinn as figures with bars.
- The list of tax cases now opens a case's Übersicht. On every page of a case, „Alle Steuerfälle“ leads back to the list.
- A newly created tax case opens straight away in its Übersicht, which confirms it and shows the first step.
- The start page shows how SteuerWork works in four numbered steps and states what this preview covers, instead of the outdated notes.
- Each tax case on the start page shows how many steps are done and what comes next, or its Gewinn once calculated.
- The Steuerjahr of a new case comes filled in with the latest year SteuerWork has rules for.
- „Zusammenfassung zum Ausdrucken“ on a case's Übersicht and Berechnung: the result, the monthly chart, every counted payment, the interview's answers and the rules with their sources.
- The Zusammenfassung prints black on white without navigation or buttons, or saves as a PDF through the browser. It is no tax return and names no form lines.
- A Prüfcode on the Zusammenfassung changes with every saved change, so two printouts can be told apart.
- The Zusammenfassung offers every counted payment as a CSV file for Excel, LibreOffice Calc or a tax adviser. Expenses carry a minus sign, so the Betrag column adds up to receipts minus expenses.
- The Zusammenfassung also saves the whole case as one JSON file: every answer, every payment with each correction, and the result with its rules and sources. `docs/case-file.md` describes the format.
- New section „Steuerwissen“: explanations written for SteuerWork, served by the instance itself and readable offline. The first explains the Gewinn in the EÜR, with an example.
- Questions of the Steuerinterview and the Rechenweg of the Berechnung link to the matching explanation, which leads back to where it was opened.
- Each line of the Berechnung links to its step. The steps are always shown, and each sum lists the payments it adds up, with a link to each.
- On start, `serve` waits up to about two minutes for the database, but stops at once if the database address is malformed.
- Light, dark and system colour themes, switched with a single click in the header, also without JavaScript. A cookie remembers the choice.
- Scrollbars, checkboxes and other browser controls take the chosen theme from the first paint, and checkboxes use the SteuerWork colour.
- In a wide import preview, the line number stays in view while the table scrolls sideways.
- Pages below a list, such as a payment, its correction or cancellation and the import, have a link one level up at the top, above their heading.
- Every link to a law names its publisher and which version it shows: the current text, or the copy a rule rests on with the day it was retrieved.
- With JavaScript, a form is not sent a second time while its answer is on the way; the button that sent it shows that it is busy until the next page arrives.
- The SteuerWork logo in the header and as the browser icon.
- Pages, fonts and icons all come from SteuerWork itself; nothing is loaded from other servers.
- The Cabin typeface ships with the program, under its own licence (SIL Open Font License).
- A `Containerfile` for building a container image.
- A `compose.yaml` that runs SteuerWork with PostgreSQL on Docker or rootless Podman.
- In Compose, the database is reachable only through a local socket, so it needs neither a password nor a network.
- Health checks: `/healthz` answers while the program runs, `/readyz` once the database is reachable.
- `steuerwork healthcheck` asks a running server whether it is ready, for use in container health checks.
- Running `steuerwork` without arguments shows its version, its licence and where to get its source code.
- Every page links to the source code.

### Security

- By default SteuerWork listens only on this computer (`127.0.0.1`) and refuses other addresses, as there are no accounts yet.
- In a container it listens inside the container, and the Compose file publishes its port on `127.0.0.1` only.
- Requests naming a foreign host and form submissions from other websites are refused, so websites open in the same browser cannot reach a local SteuerWork.
- Pages carry a strict Content Security Policy and further security headers, run no inline scripts and cannot be embedded in other sites.

[Unreleased]: https://github.com/steuerwork/steuerwork/commits/main
