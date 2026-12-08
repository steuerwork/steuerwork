# Hilfetexte (Deutsch)

Dieses Verzeichnis enthält eigene, kurze Erklärtexte in Markdown, jeweils zu einer implementierten Regel. Jeder Text hat eine stabile `article_id` und enthält:

- eine verständliche Erklärung
- wann die Regel gilt und wann nicht
- ein erfundenes (synthetisches) Beispiel
- die Rechtsgrundlage mit genauer Fundstelle
- den Zeitraum, für den der Text gilt
- den Prüfstatus

Alle Texte sind eigene Formulierungen, keine Kopien aus Kommentaren, Lehrbüchern oder Hilfeseiten anderer Anbieter. Die Texte dienen der Erklärung und ersetzen weder den Gesetzestext noch eine steuerliche Beratung.

Für Sprache und Ton gelten die Regeln in [`CONTRIBUTING.md`](../../CONTRIBUTING.md#language): möglichst ohne Personalpronomen, sonst mit „du“.

Die Lizenz der Hilfetexte steht noch nicht fest; vorgeschlagen ist CC BY 4.0. Bis dahin gilt die Lizenz des Repositorys.

Jeder Text beginnt mit einem kurzen Kopf (`article_id`, `title`, `summary` mit einem Satz für die Übersicht, `period`, die erklärten Regeln unter `rules` und `review`). Die Regeln und ihre Quellen stehen in [`rules/`](../../rules/).

## Anzeige in SteuerWork

Die Texte sind in das Programm eingebaut und unter „Steuerwissen“ (`/knowledge/<article_id>`) zu lesen, auch ohne Internetzugang. Ein neuer Text muss dazu in `SOURCES` in [`src/web/knowledge.rs`](../../src/web/knowledge.rs) eingetragen werden.

Erlaubt ist nur einfaches Markdown:

- als erste Überschrift der Titel (`#`, gleich `title`), danach Abschnitte mit `##` und `###`; jeder Abschnitt bekommt einen Anker aus seiner Überschrift („Wann nicht“ → `#wann-nicht`), auf den Fragen und Berechnung verlinken können, also Überschriften nicht ohne Grund ändern
- Absätze, Aufzählungen, nummerierte Listen ab 1, *kursiv*, **fett**, `Code`
- Tabellen; rechtsbündige Spalten (`---:`) gelten als Beträge
- Links nur mit `https://`, mit der Fundstelle als Linktext: `[§ 11 Abs. 1 Satz 1 EStG](https://www.gesetze-im-internet.de/estg/__11.html)`

HTML, Bilder, Zitate, Codeblöcke und andere Links lassen die Tests scheitern.

## Texte

- [`eur-gewinn.md`](eur-gewinn.md): Gewinn in der Einnahmenüberschussrechnung (2026, ungeprüft)
