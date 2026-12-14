# UI components and icons

This is the catalogue of the building blocks SteuerWork's pages are made of: what each one is for, when to use it, when to use something else, and the markup that goes with it. It covers every component and icon in use as of 2026-12-04, found by scanning `templates/`, `static/css/base.css`, `ui/src/` and `static/icons/`.

Read it before any UI work. A page should be built from these components, not from markup and classes of its own.

Debug builds (`cargo run -- serve`) show every component and icon at `/dev/components`, filled with invented values: the place to check one in both themes, at 320 px, in forced-colours mode or with a screen reader. Each section there has the id of its entry here, so `/dev/components#status-panel` shows the status panel. Release builds don't have the page.

## Contents

1. [How to use this catalogue](#how-to-use-this-catalogue)
2. [Rules for every component](#rules-for-every-component)
3. [Choosing a component](#choosing-a-component)
4. [Page shell and navigation](#page-shell-and-navigation)
5. [Page structure](#page-structure)
6. [Actions](#actions)
7. [Forms](#forms)
8. [Status and messages](#status-and-messages)
9. [Data display](#data-display)
10. [Utilities](#utilities)
11. [Icons](#icons)
12. [Planned components](#planned-components)
13. [Consolidation backlog](#consolidation-backlog)
14. [References](#references)

## How to use this catalogue

1. Describe what the page needs to say or ask, then look it up in [Choosing a component](#choosing-a-component). The decision tables there point to one entry.
2. Use that entry's markup and classes as they are. Its rules on when not to use it count as much as the rules on when to use it.
3. If nothing fits, check whether a native HTML element does the job. If it does not, add a new entry to this file in the same change as the component: name, purpose, when to use, when not to use, markup, accessibility and states. Put its CSS in `base.css` under a comment that names it, and add a specimen to `templates/components.html` in a section whose id is the entry's anchor; `tests/web_components.rs` fails until it is there.
4. A component used a second time becomes an Askama partial (`templates/<name>.html`, included with `{% include %}`) or a macro. Don't copy its markup to a third page.
5. When a component changes, update its entry here in the same commit.

Each entry has a status:

| Status | Meaning |
|---|---|
| **Partial** | A shared template exists. Include it; don't copy its markup. |
| **Pattern** | Shared CSS, but each page writes the markup itself. Copy the markup from the entry exactly, or better, turn it into a partial first (see the [backlog](#consolidation-backlog)). |
| **Page-specific** | Used on one page only. Promote it to Pattern or Partial when a second page needs it, rather than building a look-alike. |
| **Planned** | Part of the design system, not built yet. Build it only when a real page needs it, and then by the rules given here. |

## Rules for every component

These apply to every component and are not repeated in each entry.

- **Native first.** Links navigate, buttons in forms change data, `fieldset` and `legend` group choices, `table` holds tables, `details` folds content away. Every flow works without JavaScript; scripts only enhance what the server already renders.
- **One primary action per task region.** A form or card has at most one primary button. Everything else is secondary, quiet or a link.
- **Never colour alone.** Every state is carried by text, backed by an icon or shape, and only then by colour. Colours come from the semantic token pairs in `tokens.css` (`--sw-success` on `--sw-success-bg`, and so on); never raw values, never a pair the tokens don't define.
- **Unknown is not zero.** Show what isn't known as „Nicht ermittelt“ or „keine“, never as `0,00 €` or an empty cell that looks like zero.
- **Targets.** Anything clickable is at least 44 px (`--sw-target-min`) in both directions. The only exception is an [icon link](#icon-link) inside a dense table cell, which keeps the WCAG minimum of 24 px because the cell around it has its own use.
- **Both themes, forced colours, print, 320 px.** Every component works in light and dark, in forced-colours mode, in print and from 320 CSS px wide without page-level horizontal scrolling.
- **Sentence case, never `text-transform`.** German copy avoids pronouns where it stays natural and otherwise uses „du“ (see `CONTRIBUTING.md`).
- **The server decides.** No component computes tax, validates with authority or decides what is allowed in the browser.

## Choosing a component

### Which message?

| Situation | Use | Not |
|---|---|---|
| A submit failed: invalid fields, a conflict, nothing to save | [Error summary](#error-summary) at the top, focused, plus a [field error](#field-error) at each field | a status panel, a toast |
| The action just done succeeded, on a page whose purpose is something else (the table after saving) | [Status panel](#status-panel), `success`, before the `h1`, with `role="status"` | an error summary, a notice |
| A page whose only purpose is to report an outcome (payments imported) | `h1` names the outcome, then a [status panel](#status-panel) with the details, with `role="status"` | a status panel without heading context |
| The state of the case or item limits what is possible (interview open, not supported, cancelled) | [Status panel](#status-panel), `warning`, `danger` or `neutral`, after the lead | a notice card |
| A standing limitation of the whole page the user must know before acting („Vorschau“, „Noch nichts gespeichert“) | [Notice card](#notice-card), at most one per page | a status panel (it isn't a state of the data) |
| A short remark on one form section or a suggestion that needs checking | [Inline notice](#inline-notice) | a notice card |
| Why something is asked, and its legal basis | [Help panel](#help-panel) beside the form | a notice |
| What each column of a table means | [Column help](#column-help) | a tooltip, a help panel per column |
| The state of one item in a list | [Status tag](#status-tag) | a status panel per row |

Never use toasts, messages that disappear on their own, modal alerts or `role="alert"` for ordinary updates.

### Button or link?

| The control… | Use |
|---|---|
| goes to another page or a place on this one, and is the page's main next step | link styled as [primary button](#primary-button) (`a.button`) |
| goes elsewhere as an alternative to that step | link styled as [secondary button](#secondary-button) (`a.button.button-secondary`) |
| leads one level up from a sub-page | [back link](#back-link) at the top |
| goes elsewhere, and is not a main step: cancel, details | plain link, in the [action row](#action-row) if it belongs to a form |
| changes data | `<button type="submit">` in a `<form method="post">`: [primary](#primary-button) or [secondary](#secondary-button) |
| destroys or cancels something that can't easily be undone | [danger button](#danger-button), only on its own confirmation page |
| acts on another part of the page through a script (insert a row, undo) | [icon button](#icon-button) in a [toolbar](#toolbar) |

### Showing data

| What | Use | Not |
|---|---|---|
| One or a few headline sums | [Totals](#totals) | a table with one row |
| The key figures of a case at a glance, each with what it is or why it is missing | [Metric card](#metric-card) | totals without a note, a figure without its source |
| The one thing to do next on a case | [Next step](#next-step) | several equal buttons, a list of everything open |
| The steps of a case in order, each with its state | [Task list](#task-list) with a [progress](#progress) bar above | a status list (that is for answers) |
| The facts of one object, as label and value | [Value list](#value-list) | a two-column table |
| Rows and columns to read or compare | [Data table](#data-table) in a [scroll region](#table-scroll-region) | a list of cards, a grid of `div`s |
| A calculation's lines and its total | [Calculation table](#calculation-table) | totals |
| How large amounts are next to each other | [Bar](#bar) beside each amount | a chart without the numbers, colour as good or bad |
| Many like values to enter or change (payments, later assets, trips) | [Editable table](#editable-table) | one form per value |
| Which version of a case's data a printout shows | [Data code](#data-code) | a print date alone, a version number |
| How a result was reached, step by step with sources | [Calculation trace](#calculation-trace) | prose |
| A link to a law or other official text | [Legal reference](#legal-reference) | a bare link |
| Items that each have a state and a link (questions and answers) | [Status list](#status-list) | a table |
| Reasons why something is blocked | [Reasons list](#reasons-list) inside its status panel | loose paragraphs |
| A simple list of links | a plain `ul` (like `.case-list`) | cards |

### Asking for input

| What | Use |
|---|---|
| Short free text (a name, a reference) | [Text field](#text-field) |
| A few characters (a year, a date) | [Text field](#text-field) with `.field-short` |
| A euro amount | [Money field](#money-field) |
| A date | [Text field](#text-field), short, German format `TT.MM.JJJJ`; the calendar button is an enhancement of the editable table only |
| One of two to about five answers | [Choice group](#choice-group) with radio buttons |
| One of many or long options, or a setting with a sensible current value | [Select field](#select-field) |
| A single opt-in („trotzdem übernehmen“) | [Checkbox choice](#checkbox-choice) |
| A question that is the whole page | [Question](#question) |
| A pasted table | [Textarea](#textarea) |
| A file | [File field](#file-field) |
| Many like values | [Editable table](#editable-table) |

Questions about facts offer „Weiß nicht“ where the answer might not be known, and never preselect an answer that wasn't saved.

Every form that posts starts with `{% include "csrf_field.html" %}`, the session's form token, as its first child: the server reads only the start of the body to check it, and refuses a form without it with „Formular abgelaufen“. Login and setup have no session yet and leave it out. A test checks every template.

## Page shell and navigation

All of these live in `templates/base.html`. Pages don't add their own.

### Shell

**Partial** · `.shell`, `.masthead`, `.mainnav`, `main`, `.site-footer` · `base.html`

A grid: header, navigation, content, footer. Below 64 rem the navigation is a wrapping row under the header; from 64 rem it is a side column of `--sw-nav-width`. `main` is at most `--sw-content-max` wide.

- Every page extends `base.html` and fills `{% block title %}` and `{% block content %}`.
- The title is „Page – SteuerWork“, or for a sub-page „Page – Section – SteuerWork“. After a failed submit it starts with „Fehler: “.
- Don't add fixed or sticky bars over the content; they cover fields and the on-screen keyboard.

### Skip link

**Partial** · `.skip-link` · `base.html`

„Zum Inhalt springen“, the first focusable element, visible only on focus. It targets `main#content` (`tabindex="-1"`, no focus ring).

### Brand

**Partial** · `.brand`, `.brand-logo-light`, `.brand-logo-dark` · `base.html`

The official logo (`static/icons/logo-light.svg` or `logo-dark.svg`, unchanged) and the word SteuerWork, linking to the overview. The image is decorative (`alt=""`); the link text names it. Both images are in the page; CSS shows the one for the current theme. The logo is not an icon: never draw it through the icon mask, recolour or redraw it.

### Theme switch

**Partial** · `.theme-switch`, `.theme-option` · `base.html`

Three icon buttons (System, Hell, Dunkel) in a form that posts to `/theme`. Each is a submit button with `aria-pressed`, a `title` and a hidden name; the chosen one shows its filled icon in the primary colour. It works without JavaScript and needs no apply button.

- Only in the header (and later in settings). Don't add other preferences to it.
- It is the model for any future set of mutually exclusive icon buttons: `aria-pressed` for the state, a filled `-chosen` icon as the second cue.

### Account menu

**Partial** · `details.account-menu`, `.account-menu-panel` · `base.html`

The signed-in person's name at the end of the header, as a disclosure that opens a small panel: the active Bereich („Bereich“ is the UI word for a tenant, see DESIGN.md D09) with the role in words („Verwalten“, „Bearbeiten“, „Nur lesen“), „Bereich wechseln“ with one button per other Bereich when there are any, and „Abmelden“; each a POST form. It works without JavaScript and is on every page behind the login; the login and setup pages have neither it nor the main navigation (`.shell-signed-out`).

- Only account things belong in it: Bereich and role, switching, signing out, later „Passwort ändern“. Not settings of a case.
- Switching always lands on the overview of the new Bereich, with a success panel naming it.
- Buttons in the closed panel have no transition: a transition started while it is hidden never ends.

### Main navigation

**Partial** · `.mainnav` · `base.html`, `Nav` in `src/web/mod.rs`

Links to the sections of the current case. The current section has `aria-current="page"` and the `primary-soft` background.

- „Übersicht“ first and „Steuerwissen“ last are on every page; the sections of a case come between them on the pages of a case, including an article opened from one.
- On a case's pages „Übersicht“ leads to that case's own overview (`/cases/{id}`), elsewhere to the list of cases (`/`). The [case context](#case-context) leads to the list from a case.
- Add a link only for a page that exists and works; never a disabled or „bald verfügbar“ entry.
- A sub-page (an entry, a question) marks its section as current.

### Back link

**Pattern** · `a.back-link` in `{% block back %}` of `base.html` · `entry.html`, `entry_correct.html`, `entry_cancel.html`, `entries_import.html`

The way from a sub-page one level up, at the top of the page: after the case context, before any error summary and the `h1`. The page fills the block; `base.html` places it, so it is in the same spot everywhere.

```askama
{% block back %}<a class="back-link" href="{{ entry_url }}">Zurück zum Eintrag</a>{% endblock %}
```

- One level up, named by where it leads: „Zurück zu Einnahmen und Ausgaben“ from an entry or the import, „Zurück zum Eintrag“ from its correction or cancellation. Not „Zurück“ alone, and not the browser's history.
- An [article](#article) is the exception: opened from the overview, a question or the calculation of a case, it leads back there („Zurück zur Übersicht“, „Zurück zur Frage“, „Zurück zur Berechnung“), otherwise to „Steuerwissen“. The page it came from passes its own path as `?back=`; only those three kinds of page of one of the tenant's cases are accepted.
- Every sub-page has one, except outcome pages (the import result leads on with its own buttons) and interview questions (they have the [step navigation](#step-navigation)). Top-level pages, which the main navigation reaches, have none.
- A form that can be abandoned also has „Abbrechen“ in its [action row](#action-row); other back links don't go there.

### Case context

**Partial** · `.case-context` · `base.html`

„Steuerfall: *Name* · Steuerjahr 2026 · Alle Steuerfälle“ at the top of every page that belongs to a case, the last part a link to the list of cases. Pages get it by setting the shell's case; they never print it themselves. A missing year reads „Steuerjahr fehlt“.

### Footer

**Partial** · `.site-footer` · `base.html`

Version, licence and source link. External links say so in text: „(externer Link)“.

## Page structure

### Page header

**Pattern** · `h1` followed by `p.lead` · every page

The page's single `h1`, then an optional lead paragraph: one to three sentences on what the page is for. Both come after any [error summary](#error-summary) or outcome panel and after the case context.

- Exactly one `h1` per page. On a [question](#question) page the `h1` sits in the `legend`.
- The lead explains; it doesn't repeat the title or give instructions that belong to a field.
- Abbreviations are explained on first use: `<abbr title="Einnahmenüberschussrechnung">EÜR</abbr>`.

### Card

**Pattern** · `section.card` with `aria-labelledby` its `h2` · most pages

A white (light) or slate (dark) surface for one topic of a page: a form, a list, a result.

```html
<section class="card" aria-labelledby="totals-title">
  <h2 id="totals-title">Summen</h2>
  …
</section>
```

- Use it to group what belongs together; a page of a few paragraphs needs none.
- Always a heading, `h2`, and the section labelled by it. Inside a card, sub-headings are `h3`.
- Don't nest cards. Don't use a card to highlight a message: that is a [notice card](#notice-card) or a [status panel](#status-panel).

### Layout with help

**Page-specific** · `.with-help` · `question.html`

The form first, the [help panel](#help-panel) beside it from 64 rem (3 : 2), below it on narrow screens. Use it for any guided form with contextual help; the main content always comes first in the source.

### Stack

**Pattern** · `form.stack` · `overview.html`, `entry_correct.html`, `entries_import.html`

A vertical rhythm for a form: fields and groups 16 px apart, left-aligned. Every form with more than one field uses it.

### Action row

**Pattern** · `div.actions` · several pages

The buttons and links that finish a form or lead on from a page, in one row that wraps. The primary action comes first; „Abbrechen“ comes last.

```html
<div class="actions">
  <button type="submit">Korrektur speichern</button>
  <a href="…">Abbrechen</a>
</div>
```

- One primary action per row.
- Links in the row get the 44 px target.
- The row keeps 24 px to whatever follows it and adds nothing at the end of a card or form.

## Actions

### Primary button

**Pattern** · `button[type="submit"]`, `a.button` · every form

The main action of a form or page, filled with `--sw-primary`. Every submit button is primary by default.

- The label is a verb phrase that says what happens: „Steuerfall anlegen“, „Zahlungen speichern“, „3 Zahlungen übernehmen“. Not „OK“, „Weiter“ or „Absenden“.
- One per task region.
- A link gets `class="button"` only when it is the page's main next step („Steuerinterview fortsetzen“).
- Never disabled. If the action can't be taken, leave it out and say why next to where it would be, or let the server answer with an error summary.
- The one exception is the busy state, which no template writes: while a form is on its way, `static/js/submit-once.js` (on every page) marks the button that sent it with `aria-disabled="true"` and a progress pointer, and ignores further submissions of that form. It lets go when the next page arrives, when the page comes back from the browser history, or after five seconds. Every submit button gets it; a form needs nothing for it. The server must still store each submission at most once.

### Secondary button

**Pattern** · `.button.button-secondary` · `entries.html`, `import_batch.html`

A second way forward beside the primary action, in `--sw-primary-soft`: „Aus Tabelle einfügen“ next to „Zahlungen eintragen“, „Weitere Zeilen“ next to „Zahlungen speichern“.

- Only next to a primary action. On its own, a plain link is enough.
- On a `<button>` it needs both classes, `button button-secondary`.

### Danger button

**Page-specific** · `button.button-danger` · `entry_cancel.html`

For an action that destroys or cancels data and can't simply be undone: „Eintrag stornieren“.

- Only on a confirmation page (or later a confirmation dialog) that names what will happen. The step that leads there is a plain link or secondary button, never a danger button.
- The label names the consequence; the page heading asks the question („Eintrag stornieren?“) and the lead says what remains possible afterwards.
- Never on a `<a>`: a destructive action is a POST.
- Most actions don't need it: corrections create new versions and are not destructive.

### Quiet action (link)

**Pattern** · a plain `<a>` · `entry.html`, `entry_correct.html`, `entries_import.html`

Cancel and secondary destinations („Abbrechen“, „Stornieren“ on the entry page, which leads to the confirmation). In an [action row](#action-row) it comes after the buttons. The way back one level is a [back link](#back-link) at the top instead.

### Print actions

**Page-specific** · `div.print-actions`, `button[data-print]`, `ui/src/print-button.ts` · `summary.html`

The summary's print button with the way to print without it. The button („Drucken oder als PDF speichern“, with the print icon) is `hidden` in the HTML; `static/js/print-button.js` shows it and opens the browser's print dialog, where the page can also be saved as a PDF. The muted sentence under it says how to print with the keyboard, so the page is usable without the script.

- A primary-styled button, since printing is what the page is for; it is not a form submit.
- Hidden in print, like the navigation, the theme switch, the back link, the [summary link](#summary-link) and the link in the [case context](#case-context).
- Print itself: always the light tokens on white, `@page` margins of 15 mm, table headers repeat on each page, totals print once at the end, rows and short cards are not split (long lists may run on), icons and bars keep their colour.

### Icon button

**Page-specific** · `.sheet-tools button`, `.date-button` · `entries.html`, `ui/src/entry-table.ts`

A button that shows only an icon. Use it only in a [toolbar](#toolbar) or inside a control (the calendar button in a date cell), where space is short and the action repeats.

```html
<button type="button" data-action="undo" aria-label="Rückgängig" aria-keyshortcuts="Control+Z" aria-disabled="true" title="Rückgängig (Strg+Z)">
  <span class="icon icon-undo" aria-hidden="true"></span>
</button>
```

- `aria-label` names the action; `title` repeats it as the tooltip and adds the shortcut. A tooltip never replaces the name.
- An action that is currently impossible uses `aria-disabled="true"` (still focusable, dashed border, muted icon), not `disabled`.
- Every shortcut also has this visible control.
- For a form submit or a main action use a text button; icons alone are for repeated tool actions.

### Icon link

**Pattern** · `a.icon-link` · `entries.html`

A link that shows only an icon, inside a dense table cell: the column's „?“ leading to its explanation, the clock leading to an entry's history.

```html
<a class="icon-link" href="#help-date">
  <span class="icon icon-help" aria-hidden="true"></span>
  <span class="visually-hidden">Erklärung</span>
</a>
```

- The name is hidden text inside the link.
- 24 px inside a table cell; 44 px everywhere else (the stacked table view enlarges it).
- Outside dense tables, write the link text instead.

### Toolbar

**Page-specific** · `.sheet-tools` · `entries.html`

A row of [icon buttons](#icon-button) acting on the editable table, shown only once the script has made the table a grid. `role="toolbar"`, an `aria-label` („Zeilen“), `focusgroup="toolbar wrap"`, groups divided by `role="separator"`.

- Only for actions on another part of the page that need a script. Never for navigation or form submits.
- Hidden (`hidden`) until the script enables it, so nothing appears that doesn't work.

## Forms

Labels sit above their controls; help and errors sit between the label and the control, so screen-magnifier users find them. Validation happens on the server after submit; values are kept after an error.

### Field

**Partial** · `templates/fields.html` (macros `text`, `money`, `textarea`, `file`) and `templates/select_field.html` · `.field`, `.field-help`, `.field-error`, `.field-required` · `overview.html`, `entry_fields.html`, `entries_import.html`

The frame for one control: label, optional help, optional error, control. Every text, money, textarea and file field comes from a macro in `fields.html`, which writes the label, requirement, help, error, `aria-describedby` and `aria-invalid` the same way each time; never write this markup by hand.

```askama
{% import "fields.html" as fields %}
{% call fields::text("label", "Bezeichnung", form.label, label_error,
  requirement = "Pflichtangabe", required = true,
  help = "Ein Name zum Wiederfinden, höchstens 100 Zeichen.") %}{% endcall %}
```

renders, with an error:

```html
<div class="field">
  <label for="label">Bezeichnung <span class="field-required">(Pflichtangabe)</span></label>
  <p class="field-help" id="label-help">Ein Name zum Wiederfinden, höchstens 100 Zeichen.</p>
  <p class="field-error" id="label-error"><span class="visually-hidden">Fehler:</span> Bezeichnung eingeben.</p>
  <input type="text" id="label" name="label" value="…" required autocomplete="off"
    aria-describedby="label-help label-error" aria-invalid="true">
</div>
```

- Always a visible `label`; never a placeholder instead of one.
- `aria-describedby` lists the help and, when present, the error, in that order; `aria-invalid="true"` only with an error.
- Mark requirements in text: „(Pflichtangabe)“ with `required`, „(optional)“ where a form mixes both. A conditional requirement says its condition: „(Pflichtangabe ohne Beleg-Nr.)“.
- Help says what to enter and gives an example in the expected format; it doesn't repeat the label.
- `.field-wide` lifts the reading-width limit (textarea and file do this themselves); `.field-short` (`width = "short"`) limits text inputs to 8 rem.
- Help with a value in it uses the `format` filter: `help = "Höchstens {} Zeichen."|format(Description::MAX_CHARS)`.
- The id is also the control's name.
- `autocomplete` is set deliberately: `off` for tax data that the browser shouldn't suggest, the proper token for personal data later.

### Text field

**Partial** · `fields::text` in `templates/fields.html`

For text, dates and numbers alike. Use `inputmode="numeric"` for whole numbers and `inputmode="decimal"` for amounts, never `type="number"` (it rounds, rejects „1.234,50“ and changes values on scroll).

### Password field

**Partial** · `fields::password(id, label, error, autocomplete, …)` in `templates/fields.html`, `.password-input`, `ui/src/password-reveal.ts` · `login.html`, `setup.html`

A password input that never shows a value sent before, with `autocomplete` `current-password` to sign in or `new-password` to choose one, so password managers fill in or suggest. Next to it a secondary button „Anzeigen“/„Verbergen“ (`aria-pressed`) shows what was typed; the script reveals the button, so without JavaScript the field works as usual. Instead of a second field to repeat a new password.

- Pages with it load `static/js/password-reveal.js`.
- The help of a new password names the length („Mindestens 12 Zeichen“) and suggests several words and a password manager; no rules about character classes.

### Money field

**Partial** · `fields::money` in `templates/fields.html`, `.money-input` · `entry_fields.html`

A text input with `inputmode="decimal"` and a „€“ after it (`aria-hidden`, since the label says „Betrag in Euro“). The server parses the exact amount; ambiguous input is refused with an example („Zum Beispiel 1.234,50.“). Use it for every single amount outside the editable table.

### Textarea

**Partial** · `fields::textarea` in `templates/fields.html` · `entries_import.html`

For pasted tables and other multi-line text. It keeps lines unwrapped (`white-space: pre`) and scrolls inside itself, so columns stay recognisable. Set `spellcheck="false"` for data.

### File field

**Partial** · `fields::file` in `templates/fields.html` · `entries_import.html`

The native file input, its button styled like a secondary button. Restrict `accept` to what the server reads, name the size limit in the help and keep the chosen file's name visible after a round trip (`.file-name`).

### Select field

**Partial** · `templates/select_field.html`, `SelectField` in `src/web/import.rs` · `entries_import.html`

A native `select` with label, help and error. Use it for a choice among many options, or for settings that always have a value (encoding, delimiter, which column holds what).

```askama
{% let field = SelectField { id: "delimiter", label: "Trennzeichen", help: Some(…), options: …, error: None } %}
{% include "select_field.html" %}
```

- For two to five answers to a question, use a [choice group](#choice-group): all options stay visible.
- Don't replace it with a custom dropdown.

### Choice group

**Pattern** · `fieldset` with `legend`, `.choices`, `label.choice` with a radio · `question.html`, `entry_fields.html`, `entries_import.html`

Radio buttons as large bordered targets; the chosen one gets a 2 px primary border.

```html
<fieldset class="field" aria-describedby="kind-error">
  <legend>Art <span class="field-required">(Pflichtangabe)</span></legend>
  <p class="field-error" id="kind-error">…</p>
  <div class="choices choices-inline">
    <label class="choice"><input type="radio" name="kind" id="kind-receipt" value="receipt"> Einnahme</label>
    <label class="choice"><input type="radio" name="kind" id="kind-expense" value="expense"> Ausgabe</label>
  </div>
</fieldset>
```

- `.choices` stacks them; `.choices-inline` puts short ones side by side.
- Nothing is preselected unless it is the saved answer or a default the server can justify.
- Offer „Weiß nicht“ for facts the user may not know. It is a real answer, stored and shown as unresolved, never turned into „Nein“.
- An error links to the first radio (`#kind-receipt`).

### Checkbox choice

**Page-specific** · `label.choice` with a checkbox · `entries_import.html` (`.include`), `.storno` in the editable table

One independent yes/no, such as taking a duplicate over anyway or cancelling a row. Its label says what ticking it does („Zeile 3 trotzdem übernehmen“). Don't use a checkbox for a question with an answer that must be given; that is a choice group.

### Question

**Page-specific** · `.question-form`, `legend > h1` · `question.html`

A page that asks one question: the question is the `h1` inside the `legend` of its choice group, followed by optional help and the choices, then „Speichern“. Beside it a [help panel](#help-panel), below it the [step navigation](#step-navigation). Use it for every interview question; one question, or one short coherent group, per page.

### Settings group

**Page-specific** · `fieldset.settings`, `fieldset.settings-group` · `entries_import.html`

A titled group of related selects (`.settings`, legend in heading size), with sub-groups marked by a line at their start (`.settings-group`). Use it where many settings describe how something is read, never for questions about facts.

### Error summary

**Partial** · `messages::error_summary` in `templates/messages.html`, `.error-summary` · `overview.html`, `question.html`, `entries.html`, `entry_correct.html`, `entry_cancel.html`, `entries_import.html`

Shown first in `main`, above the `h1`, after a submit that stored nothing. It is focused on load and lists each problem as a link to its control. The macro writes the frame, the focus and the heading; the page writes only the body.

```askama
{% import "messages.html" as messages %}
{% call messages::error_summary("Korrektur nicht gespeichert") %}
  <ul>
    <li><a href="#amount">Betrag eingeben, zum Beispiel 1.234,50.</a></li>
  </ul>
{% endcall %}
```

renders:

```html
<div class="error-summary" tabindex="-1" autofocus aria-labelledby="errors-title">
  <h2 id="errors-title">Korrektur nicht gespeichert</h2>
  <ul>
    <li><a href="#amount">Betrag eingeben, zum Beispiel 1.234,50.</a></li>
  </ul>
</div>
```

- The heading says what didn't happen („… nicht gespeichert“, „Nichts gespeichert“), not „Fehler“.
- Each message is the same text as the field's error and says what to do.
- A conflict (changed elsewhere in the meantime) is a paragraph, not a list, and says what is shown now and how to proceed.
- The page title starts with „Fehler: “.
- At most one per page, and never together with a success panel.

### Field error

**Pattern** · `.field-error` (forms), `.cell-error` (editable table) · with every field

The message at the control, in `--sw-danger`, with hidden „Fehler:“ before it, linked by `aria-describedby`. The control gets `aria-invalid="true"` and a 2 px danger border. Don't show errors on fields the user hasn't submitted yet.

## Status and messages

### Status panel

**Partial** · `messages::status_panel` in `templates/messages.html`, `.status-panel.status-{tone}` · `interview.html`, `question.html`, `entries.html`, `entry.html`, `calculation.html`, `entries_import.html`, `import_batch.html`, `dashboard.html`

A coloured panel whose `h2` carries a status icon and a statement. It reports a state the user needs to act on or know about. The macro writes the panel, its tone, the icon and the heading; the page writes only the body.

```askama
{% import "messages.html" as messages %}
{% call messages::status_panel("warning", "Noch offen") %}
  <p>3 von 16 Fragen beantwortet. …</p>
{% endcall %}
```

A heading with a count or a choice in it is built first with `{% let title %}…{% endlet %}` and passed as `title`. `role = "status"` marks the outcome of the action just done, `focus = true` an outcome that stored nothing; `id` names the heading where a page has more than one panel.

| Tone | Meaning | Examples |
|---|---|---|
| `success` | verified or completed by the server | „Im unterstützten Umfang“, „3 Zahlungen übernommen“, „Gespeichert“ |
| `warning` | open, unresolved, needs checking; can be resolved | „Noch offen“, „Noch ungeklärt“, „Noch keine Berechnung möglich“ |
| `danger` | not possible or not supported in this version | „Nicht unterstützt“, „Keine Berechnung möglich“ |
| `neutral` | a final state that is neither good nor bad | „Storniert“ |

- The heading is the status in words; it must make sense without colour or icon. The body says why and what to do, with a link to where it can be done.
- `success` only for what the server confirmed, never for „probably fine“.
- Placement: an outcome of the last action goes before the `h1`; a state of the case or item goes after the lead.
- Focus and announcement follow the outcome of the submit that led to the page. If it stored nothing (a stale preview), the panel takes focus (`focus = true`), as an [error summary](#error-summary) does. If it succeeded, even when a resent form stored nothing twice, the panel is announced (`role = "status"`) and focus stays where the page puts it. A panel that reports a state rather than an outcome gets neither.
- One state panel per topic. Several problems go into one panel as a [reasons list](#reasons-list).
- `info` has tokens but no panel tone; neutral information is a [notice card](#notice-card).

### Status tag

**Pattern** · `span.status.tone-{tone}` with `status_icon.html` · `interview.html`, `dashboard.html`

The state of one item in a list, as icon and coloured word: „Passt“, „Offen“, „Ungeklärt“, „Nicht unterstützt“. Same tones and rules as the status panel. Use it in lists and tables, never alone as a page's message.

### Notice card

**Pattern** · `section.card.notice` · `overview.html`, `calculation.html`, `entries_import.html`

A card on `--sw-info-bg` with an `h2` in `--sw-info`, for a standing limitation of the page that applies whatever the data: „Vorschau mit kleinem Umfang“, „Vorschau: nur der Gewinn“, „Noch nichts gespeichert“.

- At most one per page, after the lead.
- Not for a state that changes with the data (use a [status panel](#status-panel)) and not for something that went wrong (use an [error summary](#error-summary)).
- Not for marketing or tips; information that most users need to act belongs in the text itself.

### Inline notice

**Page-specific** · `p.notice-inline` · `entries_import.html`

A short tinted paragraph inside a form or section, for a remark about a choice there that needs checking: „Soll und Haben sind umgekehrt vorgeschlagen … Vor dem Übernehmen prüfen.“ One or two sentences; no heading, no list. More than that is a notice card or a status panel.

### Help panel

**Page-specific** · `aside.help-panel` · `question.html`

The „Warum diese Frage?“ panel beside a question: a short explanation, the legal basis as a list of [legal references](#legal-reference) to the current version with the warning that it doesn't apply to every tax year, a [knowledge link](#knowledge-link) to the section of an article that explains more (where one does), and the review state („noch nicht fachlich geprüft“) in `.help-review`. It is always available without an assistant and is placed in the same spot on every page that has one. Use it for background, not for instructions the user needs to answer (those go in the field help).

### Column help

**Page-specific** · `aside.column-help` · `entries.html`

The „Spalten“ panel beside or above an editable table: a `dl` that explains each column once, with ids the controls reference through `aria-describedby` and the column headings link to. Use it for every editable table instead of help per cell.

### Live status

**Page-specific** · `#sheet-status` (`.visually-hidden`, `aria-live="polite"`, `aria-atomic="true"`) · `entries.html`

A hidden polite live region for what a script did without moving focus (the selected range, cells copied, undo and redo). Use one per enhanced widget, always present in the HTML. Server-rendered outcomes don't use live regions; they use a status panel and, for errors, focus.

## Data display

### Amount

**Pattern** · `.amount` · everywhere a sum appears

Every euro amount is wrapped in `.amount`: tabular figures, no line break. It is formatted by the server in German (`1.234,50 €`, `-49,90 €`); the sign is always shown for negative values and never replaced by colour. An unknown amount reads „Nicht ermittelt“.

### Totals

**Partial** · `figures::receipts_and_expenses` in `templates/figures.html`, `dl.totals`, `p.muted` · `entries.html`, `import_batch.html`, `entries_import.html`; written out once in `calculation.html`

Headline sums as a description list: the label above, the amount large, the count after it. A muted paragraph (`p.muted`) below says what is included. Receipts and expenses with their counts come from the macro, which also chooses singular or plural of what is counted:

```askama
{% import "figures.html" as figures %}
{% call figures::receipts_and_expenses(receipts, receipt_count, expenses, expense_count, "Eintrag", "Einträgen") %}{% endcall %}
<p class="muted">Stornierte Einträge zählen nicht mit.</p>
```

renders, for the receipts:

```html
<dl class="totals">
  <div>
    <dt>Einnahmen</dt>
    <dd><span class="amount">30.000,00 €</span> aus 4 Einträgen</dd>
  </div>
</dl>
<p class="muted">Stornierte Einträge zählen nicht mit.</p>
```

- Use it for two to four headline figures. More belong in a table.
- Always say what the figure counts (the muted note); never colour a sum as good or bad.
- A single figure without a count, such as the calculation's „Nicht ermittelt“, is written out as one `div` with `dt` and `dd` in the same `dl.totals`. Give it a macro in `figures.html` once a second page needs it.
- On a case's overview the same figures are [metric cards](#metric-card), which add a bar and what each figure is.

### Bar

**Partial** · `figures::bar(value, max, series)` in `templates/figures.html`, `meter.bar` · `calculation.html` (result table, month chart)

A horizontal bar that pictures an amount against the largest amount it is compared with, so sizes can be compared at a glance. It is a native `meter` with whole cents as `value` and `max` (the server writes them; no floating point, no inline style, no script), styled in `base.css` for each engine.

```askama
{% import "figures.html" as figures %}
{% call figures::bar(line.bar.value, line.bar.max, "receipts") %}{% endcall %}
```

renders:

```html
<meter class="bar bar-receipts" min="0" max="3000000" value="3000000" aria-hidden="true"></meter>
```

- Always next to the amount in text, never instead of it; the bar is hidden from assistive technology for that reason, and the table it sits in stays the authority.
- Every bar compared on one page shares one `max`. For a negative amount draw its size and let the text carry the sign.
- Series and colours: `receipts` (chart colour 2), `expenses` (chart colour 4), `profit` (chart colour 5), `loss` (chart colour 5, hatched). They name what is counted, never whether it is good or bad; a loss differs by its hatching and by its label, not by colour alone. A new series gets a chart colour of its own here.
- Below the label in a row header, or below the amount in a cell, full width of the cell; a zero amount shows the empty track.
- Forced colours draw the fill in the text colour with a border around the track; print keeps the colours.

### Month chart

**Partial** · `templates/month_chart.html`, `table.months` in `div.table-scroll.months-region`, `.swatch` · `calculation.html`, `summary.html`

The year's receipts and expenses per month, so a layman sees at a glance when money came in and went out: a [data table](#data-table) with one row per month, January to December, the month as row header and one column per series. Each cell holds the amount (or „keine“) and a [bar](#bar) below it; all bars share one scale, the largest monthly sum of either series. The footer row „Jahr“ repeats the engine's sums.

- The column headings are the legend: a `.swatch` in the series' chart colour before the name. Identity never rests on colour; the heading names the column.
- All twelve months are shown, empty ones too, so gaps in the year are visible.
- The sums are added up per payment date from the payments the engine counted; if they don't add up to the engine's sums, the chart is left out rather than shown with numbers that disagree.
- Below 24 rem of its region the months are abbreviated („Sept.“) and the columns move closer, so both amounts stay in view; the full name stays for screen readers.
- No chart without any payment.

### Value list

**Partial** · `templates/entry_values.html`, `dl.entry-values` · `entry.html`, `entry_cancel.html`, `entry_correct.html`

The fields of one object as label–value pairs, label above the value on narrow screens and beside it from 40 rem. Empty optional values read „keine“. The partial shows an entry; the case facts and the source of each rule on the summary write out `dl.entry-values` with their own pairs (`dl.source-values` adds the spacing inside a trace step). Use it to show one record (before correcting, cancelling or confirming). For several records use a table; for one or two values, a sentence.

### Data table

**Pattern** · `table` with `th scope`, `.numeric`, inside a [scroll region](#table-scroll-region) · `entry.html` (`.history`), `entries_import.html` (`.import-preview`), `summary.html` (`.summary-list`)

A native table for reading and comparing rows.

- A `caption` names it. Where a card heading already names the table on screen, the caption is `.visually-hidden`; otherwise it is visible and starts at the table's edge, so it stays readable when the table scrolls sideways.
- Column headers `th scope="col"`; the first cell of each row is `th scope="row"` where it identifies the row.
- Numeric columns are right-aligned with `.numeric` on header and cells; amounts also get `.amount`.
- The current row is marked with `aria-current="true"` and in text („(aktuell)“).
- No hidden monetary columns. A row that can't be used says so in text (`tr.rejected` with „Nicht übernehmbar:“), not by colour.
- A wide table may keep its row header in view while scrolling sideways (`.import-preview`).
- A remark on where a row's values came from, such as a formula in the source file, goes under the row's state in a muted `span.note` (`.import-preview`), never in place of it.

### Table scroll region

**Pattern** · `div.table-scroll` with `role="region"`, `aria-labelledby`, `tabindex="0"` · around every data table

Lets a table wider than the screen scroll on its own instead of the page. The region is named by the table's caption or the card heading and is focusable so keyboard users can scroll it.

### Calculation table

**Partial** · `templates/result_table.html`, `table.calculation` · `calculation.html`, `summary.html`

A data table of result lines with a `tfoot` total row, set apart by weight and a strong rule, not by colour. Each line's label links to its step in the [calculation trace](#calculation-trace); line details sit in a `span.muted` after the label, and a [bar](#bar) under them pictures the amount. Use it for every engine result; its numbers come only from the server's calculation. Include the partial where a page has `result`, the calculation's breakdown; a page that includes it also lists the trace steps under the same ids, so the links land.

### Editable table

**Page-specific** · `.entry-sheet`, `.sheet-layout`, `.sheet`, `table.entry-table`, `ui/src/entry-table.ts` · `entries.html`

The way to enter and change many like values. Without JavaScript it is a native table with one labelled control per cell and an all-or-nothing save; with JavaScript it becomes a spreadsheet-like grid (one tab stop, selection, copy and paste, fill, insert and remove rows, undo and redo). Below 44 rem of its container each row becomes a card with visible labels.

Parts that belong to it and are not used elsewhere: column headings with [icon links](#icon-link) to the [column help](#column-help) (`.col-head`), row headers with the row number and a history link (`.row-head`), cells (`.cell`, `.cell-invalid`, `.cell-error` bubble, `.cell-label` for the stacked view, `.cell-text` for read-only cells, with the value in `.cell-value`), the Storno checkbox (`.storno`), the [toolbar](#toolbar) „Zeilen“, the keyboard help (`details.sheet-keys`), the column separators (`.col-separator`, script only) and the date button (`.date-field`, `.date-button`, script only).

- Use it for any list of like records the user types or pastes: payments now, later assets or trips. Don't build a second grid; generalise this one when the second list arrives.
- Each control is named by column and row (`aria-label="Betrag in Euro, Zeile 3"`) and described by its column help.
- Errors are marked per cell (outline, corner mark, message bubble on focus or hover) and listed in the error summary.
- Every keyboard shortcut also has a visible control, and all of them are listed under „Tastatur“.
- Saved rows are corrected in place as new versions; cancelled rows stay, struck through and labelled „storniert“.

### Calculation trace

**Pattern** · `ol.trace`, `.trace-source`, `details.payments`, `.payment-meta` · `calculation.html`, `summary.html`

How a result came about, always visible: an ordered list of steps, each with an id the result table links to (the step reached that way is marked), its amount, an explanation and its source line: citation, rule id and version, and a [legal reference](#legal-reference) to the snapshot the rule rests on. A step that adds up payments has a [disclosure](#disclosure) („2 Einnahmen anzeigen“) with a table of exactly those payments, by payment date: the description linking to the entry, date and Beleg-Nr. on a muted line under it, the amount, and the step's sum as the footer. Use it for every calculated result. The steps and sums come from the engine; the page never writes steps of its own.

On the [summary](#print-actions) the same list shows, per step, the citation, rule, the source's full address as link text and the SHA-256 of its snapshot as a `dl.source-values`, without the payments (the summary lists them in tables of their own).

### Legal reference

**Partial** · `sources::legal_reference` in `templates/sources.html` · `question.html` (help panel), `calculation.html` (trace)

A link to an official text, named by its title, followed in muted text by who publishes it, that it is an external link, and which version it is.

```askama
{% import "sources.html" as sources %}
{% call sources::legal_reference(step.source_title, step.source_url, step.source_publisher, "abgerufen am " ~ step.retrieved) %}{% endcall %}
```

renders:

```html
<a href="https://www.gesetze-im-internet.de/estg/__11.html" rel="noopener noreferrer">§ 11 EStG</a> <span class="muted">(Gesetze im Internet, externer Link, abgerufen am 03.12.2026)</span>
```

- Use it for every link to a law, a regulation or an administrative instruction. Never cite a source that isn't recorded with the rule or the question it belongs to.
- The version says which text the link shows: „aktuelle Fassung“ where it leads to the current text, „abgerufen am …“ for the snapshot a rule rests on. The retrieval date is not the date of the law's version; don't write „Fassung vom“.
- The publisher comes from `PUBLISHERS` in `src/web/mod.rs`, by the start of the address; tests fail for a source whose publisher isn't listed there.
- Several references are a list, one per line. Where a link leads to the current text, say once, after the list, that it doesn't apply to every tax year.
- The link sends no referrer, so nothing about the case leaves with it.

### Knowledge link

**Partial** · `sources::knowledge_link(url, text)` in `templates/sources.html`, `p.knowledge-link` · `question.html` (help panel), `calculation.html` (trace), `dashboard.html`

A link to an [article](#article) of SteuerWork's own, behind the help icon: „Mehr dazu im Steuerwissen: *Titel*“ from a question, „Erklärung im Steuerwissen: *Titel*“ from the calculation and the overview.

```askama
{% call sources::knowledge_link(article_url, "Mehr dazu im Steuerwissen: " ~ article_title) %}{% endcall %}
```

- Build the URL with `knowledge::url_from(id, section, back)`: it carries the page's own path, so the article can lead back, and may open a section (`#wann-nicht`).
- Link an article only where it explains the item; one link per article on a page, not one per step.
- It stays on this server, so it needs no „externer Link“. Legal texts are [legal references](#legal-reference) instead.

### Summary link

**Partial** · `links::summary_link(url)` in `templates/links.html`, `p.summary-link` · `dashboard.html`, `calculation.html`

The way to a case's summary for printing, behind the print icon: „Zusammenfassung zum Ausdrucken“.

```askama
{% import "links.html" as links %}
{% call links::summary_link(summary_url) %}{% endcall %}
```

- On pages that show the case's figures: its overview (under the figures) and the calculation (under the lead). Not in the main navigation.
- Hidden in print.

### Download link

**Partial** · `links::download_link(url, label, hint)` in `templates/links.html`, `div.download-link` · `summary.html`

A file to take away, behind the download icon: the link names what is in the file and its format („Zahlungen als Tabelle herunterladen (CSV)“), and a muted sentence under it says what the file is for.

```askama
{% import "links.html" as links %}
{% call links::download_link(payments_csv_url, "Zahlungen als Tabelle herunterladen (CSV)", "Zum Öffnen in Excel oder LibreOffice Calc …") %}{% endcall %}
```

- A link with the `download` attribute, not a button: it fetches a file and changes nothing. The server sends the file as an attachment as well, so it works the same without the attribute.
- Only when the file has content: the summary leaves the CSV of the payments out for a case without payments, but always offers the case file, which holds at least the case and its answers.
- Several downloads stack, the more everyday one first (the summary: payments as CSV, then the whole case as JSON).
- Hidden in print.

### Data code

**Page-specific** · `span.data-code` in a [value list](#value-list) · `summary.html`

A short code („3F9A 07C2“) that tells versions of a case's data apart on paper: it changes with every saved answer, entry, correction or cancellation and with the rules of the year, so two printouts with the same code rest on the same data. Bold monospace, never broken across lines, followed by a muted sentence that says exactly that.

- It is the first 32 bits of a SHA-256 over what the page rests on. It identifies; it is no signature and proves nothing about who made the printout.
- Don't call it a version number: it doesn't count up.

### Reasons list

**Pattern** · `ul.reasons` · `calculation.html`, `entries_import.html`

The reasons something is blocked, inside the status panel that says so: one reason per item, each with a link to where it can be resolved.

### Status list

**Page-specific** · `ol.answer-list`, the value in `span.muted` · `interview.html`

An ordered list of items that each have a link, a value and a [status tag](#status-tag): the interview's questions with their answers. On the summary the items have no link, since it is made for paper. Use it where order matters and each item leads to its own page. For the steps of a whole case use the [task list](#task-list).

### Step navigation

**Page-specific** · `nav.question-nav` · `question.html`

Previous, overview and next links below a step of a sequence, in a labelled `nav` („Steuerinterview“). Steps are links, so the user can move freely and come back; nothing is lost by leaving.

### Next step

**Page-specific** · `section.card.next-step` · `dashboard.html`

The first card of a case's overview: „Nächster Schritt“, one sentence on why, and one [primary button](#primary-button) link to where it is done. The server picks the first thing that holds the case up, in this order: an open or „Weiß nicht“ question, no payments yet, payments outside the tax year, otherwise checking the calculation. A coloured edge on the inline start marks it.

- Exactly one link; it is the page's primary action. The label names the action („Nächste Frage beantworten“), the sentence the reason („Als Nächstes im Steuerinterview: …“).
- No card when nothing in SteuerWork can move the case on (outside the supported scope); a `danger` [status panel](#status-panel) with a [reasons list](#reasons-list) says why instead.
- Never a step the server can't check, such as „Abgeben“; completion is not submission.

### Metric card

**Page-specific** · `dl.metrics` of `div.metric` · `dashboard.html`

The key figures of a case as tiles: label (`dt`), the [amount](#amount) large, a [bar](#bar) to the scale shared by all tiles, and a compact muted note (`.metric-note`) on what the figure is („berechnet, aus 2 Einnahmen“, „erfasst, aus 3 Ausgaben“) or why it is missing („erst nach der Berechnung“).

- A figure that isn't known reads „Nicht ermittelt“ (`.amount-unknown`) and has no bar; never `0,00 €`.
- Say where the figure comes from: the engine's result („berechnet“) or the sum of what was recorded („erfasst“). Don't mix the two in one row of tiles.
- Two to four tiles; more is a table. Never colour a figure as good or bad.

### Progress

**Page-specific** · `progress.progress` with a `label` · `dashboard.html`

A native `progress` styled as a rounded bar in the primary colour, for how many of the steps that can actually be done are done („1 von 3 Schritten erledigt“), or how many questions are answered. The count stands in its label as text.

- Count only real, applicable tasks the server knows to be done. Never a percentage of a declaration or a probability of anything.
- A step this version can't do (transmission) doesn't count towards the total.
- Each engine's fill needs its own rule (`::-webkit-progress-value`, `::-moz-progress-bar`), never grouped in one selector. Forced colours draw the fill in the text colour with a border.

### Task list

**Page-specific** · `ol.task-list` of `li.task.task-{tone}` · `dashboard.html`

The steps of a case in order: a numbered circle, the title as a link to where the step is done, a muted detail („5 von 16 Fragen beantwortet“) and a [status tag](#status-tag) in words („Erledigt“, „Offen“, „Prüfen“, „Nicht möglich“, „Noch nicht verfügbar“). A line joins the circles, so the list reads as one way; a done step's circle is filled in the success colours. From 36 rem of its own width title, detail and state stand in columns.

- A step this version lacks („An das Finanzamt übermitteln“) is listed without a link and marked „Noch nicht verfügbar“, so nobody takes the last done step for a filed return.
- The state comes from stored data only; visiting a page never marks a step done.
- A step may carry its own [progress](#progress) bar under it (the interview while answers are open).

### Case list

**Page-specific** · `ul.case-list` of `li.case-item` · `overview.html`

The tenant's cases on the start page, each with where it stands: the label as a link to its overview and the year muted beside it; a compact [progress](#progress) bar with „1 von 3 Schritten erledigt“ as its label; then one line, the result once calculated („Gewinn: 2.500,00 € (Vorschau)“) or else the next step as a link („Als Nächstes: Nächste Frage beantworten“). A case outside the supported scope shows only a `danger` [status tag](#status-tag) „Nicht unterstützt“.

- Steps, next step and result come from the same rules as the case's overview ([task list](#task-list), [next step](#next-step)), never from a count of its own.
- The result line says „Vorschau“; no amount when the engine hasn't calculated one.

### Step overview

**Page-specific** · `ol.how-steps` in a `.how-it-works` container · `overview.html`

How SteuerWork works, in four numbered steps from a new case to its result, each a bold title and one muted sentence. The numbers are filled circles in the primary colour, joined by a line: down the side when narrow, across from 44 rem of the card's width (container query on `.how-it-works`).

- It explains the way, it doesn't track it: no links, no states. A case's own progress is its [task list](#task-list).
- On the start page above the form while there is no case, below the list and form once there is one.

### Disclosure

**Pattern** · `details` and `summary` · `calculation.html` (`.payments`), `entries.html` (`.sheet-keys`)

Content most users don't need every time: the payments behind a sum, the keyboard reference. The summary is a link-coloured 44 px target that names what opens. Don't hide anything needed to act, and never errors or blocking reasons.

### Article

**Page-specific** · `article.article`, facts by `articles::facts(period, review)` in `templates/articles.html` · `article.html`, facts also in `knowledge.html`

A help article of „Steuerwissen“, read from `knowledge/de-DE/` and compiled into the binary. The page writes the title as its `h1`, the article's summary as the lead, then the facts: the tax year on the yellow of knowledge (`.article-period`) and the review state as a [status tag](#status-tag). The body follows as plain reading text, lines at most 70 characters wide.

- The body is Markdown, written to HTML by `src/web/knowledge.rs`: `##` and `###` headings with German anchors („Wann nicht“ → `#wann-nicht`), paragraphs, lists, emphasis, inline code, tables and https links. Anything else (HTML, images, other links, quotes, code blocks) fails the tests rather than the page.
- Tables sit in a [scroll region](#table-scroll-region) named by their section heading; the first cell of each row is its header, and right-aligned columns are `.numeric.amount`.
- Links name their publisher and „externer Link“ like a [legal reference](#legal-reference) and send no referrer.
- Yellow marks knowledge only; it never signals a state.

### Article list

**Page-specific** · `ul.article-list` of cards · `knowledge.html`

The index of „Steuerwissen“: one [card](#card) per article, marked by a yellow edge, with the title as a link in its `h2`, the summary and the article's facts.

## Utilities

| Class | Use |
|---|---|
| `.visually-hidden` | Text for screen readers only: names of icon-only controls, „Fehler:“ before messages, captions. Never for content sighted users need. |
| `.numeric` | Right-aligns a numeric table column (header and cells). |
| `.lead` | The introduction after the `h1`; see [page header](#page-header). |
| `.muted` | Secondary text in the muted colour and regular weight: a count after a label, a line detail, the answer saved so far, the note under totals. Not for help (`.field-help`) or errors. |
| `.help-review` | The review state under a help text, muted and in the compact size. |
| `.file-name` | Lets a long name without spaces wrap. |

## Icons

### How icons work

Icons are SVG files of their own in `static/icons/`, never inline SVG (a test fails on `<svg` in a template). CSS draws each one through a mask in the current text colour, so it follows the theme, hover, forced colours and print like text does:

```html
<span class="icon icon-history" aria-hidden="true"></span>
```

`.icon` sets the size (`--sw-icon-size`, 20 px) and the mask; `.icon-NAME` sets `--icon` to the file's URL. In forced-colours mode icons take `CanvasText`, `LinkText` or `ButtonText` from what they are in.

### Inventory

| Icon | File | Class | Meaning | Used in |
|---|---|---|---|---|
| calendar | `calendar.svg` | `icon-calendar` | open the calendar for a date | date cells of the editable table (script) |
| download | `download.svg` | `icon-download` | download a file | download link |
| help | `help.svg` | `icon-help` | go to the explanation of this item | column headings of the editable table, knowledge links |
| history | `history.svg` | `icon-history` | go to the versions of a record | row headers of saved payments |
| keyboard | `keyboard.svg` | `icon-keyboard` | keyboard reference | „Tastatur“ summary of the editable table |
| print | `print.svg` | `icon-print` | print or save as PDF | print button, summary link |
| row-insert | `row-insert.svg` | `icon-row-insert` | insert an empty row | toolbar „Zeilen“ |
| row-remove | `row-remove.svg` | `icon-row-remove` | remove an unsaved row | toolbar „Zeilen“ |
| undo | `undo.svg` | `icon-undo` | undo the last change | toolbar „Zeilen“ |
| redo | `redo.svg` | `icon-redo` | redo | toolbar „Zeilen“ |
| status-success | `status-success.svg` | `icon-status-success` | tone `success` | status panels and tags, via `status_icon.html` |
| status-warning | `status-warning.svg` | `icon-status-warning` | tone `warning` | as above |
| status-danger | `status-danger.svg` | `icon-status-danger` | tone `danger` | as above |
| status-neutral | `status-neutral.svg` | `icon-status-neutral` | tone `neutral` | as above |
| theme-system | `theme-system.svg`, `theme-system-chosen.svg` | `icon-theme-system` | follow the system theme | theme switch |
| theme-light | `theme-light.svg`, `theme-light-chosen.svg` | `icon-theme-light` | light theme | theme switch |
| theme-dark | `theme-dark.svg`, `theme-dark-chosen.svg` | `icon-theme-dark` | dark theme | theme switch |

The logo (`logo-light.svg`, `logo-dark.svg`) is in the same folder but is not an icon; see [brand](#brand).

### When to use an icon

- **Next to text**, an icon is decorative: `aria-hidden="true"`, and the text carries the meaning. Use it where it helps recognition: status, repeated tools, the keyboard reference.
- **Alone**, an icon needs an accessible name (`aria-label` or hidden text) and a tooltip (`title`) unless its meaning is beyond doubt. Use icon-only controls only in toolbars, dense tables and the header.
- **One meaning per icon, one icon per meaning.** Don't reuse `help` for „information“, `history` for „time“, or a status icon as decoration. A new meaning gets a new icon.
- **Status icons only with their tone**, through `status_icon.html`, and always next to the status in words.
- **A chosen or pressed state** is a second file with the suffix `-chosen` (filled), swapped by CSS on `[aria-pressed="true"]`, so the state shows by shape as well as colour.
- **No emoji, no icon fonts, no images of text,** no icons from a CDN.
- Don't add an icon just to decorate a heading, card or button. Most actions are clearer as words.

### Drawing an icon

- 24 × 24 `viewBox`, no `width` or `height`, `fill="none"`, `stroke="#000"`, `stroke-width="2"`, round caps and joins. Only the shape counts; the colour comes from CSS. (The theme icons use 1.75; keep new icons at 2.)
- Keep about 2 px clear at the edges; align strokes to whole or half pixels.
- No `<script>`, no `<style>`, no text, no external references, no metadata from editors.
- Draw it new or take it from a set whose licence allows it, and record the source in `docs/upstream.md` if it isn't drawn here. All current icons are drawn for this project.

### Adding an icon

1. Add `static/icons/NAME.svg` (and `NAME-chosen.svg` if it has a chosen state).
2. Add `"NAME"` to `ICONS` in `src/web/assets.rs`, in alphabetical order.
3. Add `.icon-NAME { --icon: url("/static/icons/NAME.svg"); }` to the icon list in `static/css/base.css`.
4. Add a row to the [inventory](#inventory) with its one meaning, and the icon to the table at the end of `templates/components.html`.
5. Run `cargo test every_icon_is_a_served_svg_file` and `cargo test --test web_components`, and check it at `/dev/components#icons` in both themes and in forced-colours mode.

## Planned components

These are part of the design system but have no page yet. Build one only when a page needs it, by these rules, and move its entry into the reference above.

- **Confirmation dialog.** Prefer a confirmation page (like „Eintrag stornieren?“): it works without a script and survives reloads. If a dialog is ever needed, use a native `<dialog>` opened as modal, named by its heading, with the safe action (Abbrechen) focused, no custom focus trap, and the same confirmation page as fallback without JavaScript.
- **Tooltip and toggletip.** Today: `title` on icon-only buttons, plus `aria-label`. A richer tooltip (`popover="hint"` with `interestfor`) only once browsers support it widely, and never for information needed to act; that belongs in the text or a help panel.
- **Empty state.** Today a sentence in the card („Noch kein Steuerfall angelegt …“). A title, the cause and one next step; never sample records.
- **Filing review.** The final review before any transmission. Shows exactly the server's frozen state; disabled by default.

## Consolidation backlog

Found while scanning on 2026-12-04; every item has been dealt with. Add what the next scan or the component guide shows here, each as a small change of its own.

## References

The structure of this catalogue (purpose, when to use, when not to use, markup, accessibility) follows established public design systems. Their rules were compared with SteuerWork's existing decisions; where they agreed, they are stated above.

- [GOV.UK Design System](https://design-system.service.gov.uk/components/): one default button per page, warning (danger) buttons only for serious destructive actions and only on the final confirmation, avoiding disabled buttons; the error summary with links to fields and „Error:“ in the page title; notification banners never on the same page as an error summary; summary lists only for key–value facts, tables for tabular data; a question as the page heading inside the legend.
- [HMRC design patterns](https://design.tax.service.gov.uk/hmrc-design-patterns/): tax-specific patterns from the UK tax administration, among them a dedicated currency input, which matches the money field here.
- [KERN UX-Standard](https://www.kern-ux.de/komponenten/), the German public-sector design system: German component names and per-component „Verwendungsregeln“ and „Dos und Don'ts“, for example to use alerts sparingly and to show a summary in the order the information was entered.
- [U.S. Web Design System](https://designsystem.digital.gov/components/overview/): „When to use“ and „When to consider something else“ for each component; alerts not as the only confirmation for destructive actions; summary boxes only for a few key points.
- [WAI-ARIA Authoring Practices: grid](https://www.w3.org/WAI/ARIA/apg/patterns/grid/) and [toolbar](https://www.w3.org/WAI/ARIA/apg/patterns/toolbar/): keyboard behaviour of the editable table and its toolbar.
- [WCAG 2.2](https://www.w3.org/TR/WCAG22/): the conformance target for every component.
