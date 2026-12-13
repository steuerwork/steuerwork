//! Pasting a table through the web interface: the preview stores nothing.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use http_body_util::BodyExt;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::{self, cases, entries};
use tower::ServiceExt;

struct Reply {
    status: StatusCode,
    location: Option<String>,
    body: String,
}

async fn send(pool: &PgPool, request: Request<Body>) -> Reply {
    let response = common::app(pool.clone(), 8080)
        .await
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let location = response
        .headers()
        .get(header::LOCATION)
        .map(|value| value.to_str().unwrap().to_owned());
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    Reply {
        status,
        location,
        body: String::from_utf8(bytes.to_vec()).unwrap(),
    }
}

async fn get(pool: &PgPool, path: &str) -> Reply {
    let request = Request::get(path)
        .header(header::HOST, "localhost:8080")
        .body(Body::empty())
        .unwrap();
    send(pool, request).await
}

const BOUNDARY: &str = "----steuerwork-test-boundary";
const MULTIPART: &str = "multipart/form-data; boundary=----steuerwork-test-boundary";

/// The fields as a browser sends them in a `multipart/form-data` body.
fn multipart(fields: &[(&str, &str)]) -> Vec<u8> {
    multipart_with_file(fields, None)
}

/// A file chosen in the file input: its name and bytes.
type File<'a> = (&'a str, &'a [u8]);

/// The fields and, as a browser sends it, the file input: with the
/// chosen file or, if none, an empty part without a file name.
fn multipart_with_file(fields: &[(&str, &str)], file: Option<File>) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    let (file_name, bytes) = file.unwrap_or(("", b""));
    body.extend_from_slice(
        format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    body
}

async fn post(pool: &PgPool, path: &str, fields: &[(&str, &str)]) -> Reply {
    post_with_file(pool, path, fields, None).await
}

async fn post_with_file(
    pool: &PgPool,
    path: &str,
    fields: &[(&str, &str)],
    file: Option<File<'_>>,
) -> Reply {
    let request = Request::post(path)
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, MULTIPART)
        .body(Body::from(multipart_with_file(fields, file)))
        .unwrap();
    send(pool, request).await
}

/// Creates a case for 2026 and returns the path of its import page.
async fn new_case(pool: &PgPool) -> String {
    let tenant = persistence::single_tenant(pool).await.unwrap();
    let label = CaseLabel::parse("Beispielfall").unwrap();
    let id = cases::create(pool, tenant, &label, TaxYear::new(2026).unwrap())
        .await
        .unwrap();
    format!("/cases/{id}/entries/import")
}

async fn stored_entries(pool: &PgPool) -> usize {
    let tenant = persistence::single_tenant(pool).await.unwrap();
    let mut count = 0;
    for case in cases::list(pool, tenant).await.unwrap() {
        count += entries::list(pool, tenant, case.id).await.unwrap().len();
    }
    count
}

/// What a spreadsheet puts on the clipboard: tabs between cells.
const SHEET: &str = "Datum\tBeschreibung\tBetrag\n\
                     15.01.2026\tHonorar Projekt A\t1.200,00\n\
                     20.01.2026\tSoftware-Abonnement\t-49,90\n\
                     03.02.2026\tHonorar Projekt B\t800,00\n";

/// The `value` of the selected option of a select.
fn selected<'a>(body: &'a str, id: &str) -> Option<&'a str> {
    let start = body.find(&format!(r#"<select id="{id}""#))?;
    let end = start + body[start..].find("</select>")?;
    let select = &body[start..end];
    let option = select.find(" selected>")?;
    let value = select[..option].rfind("value=\"")? + "value=\"".len();
    let close = value + select[value..].find('"')?;
    Some(&select[value..close])
}

#[sqlx::test]
async fn the_entries_page_leads_to_an_empty_paste_form(pool: PgPool) {
    let import = new_case(&pool).await;
    let list = import.trim_end_matches("/import");
    let reply = get(&pool, list).await;
    assert!(
        reply
            .body
            .contains(&format!(r#"href="{import}">Aus Tabelle einfügen</a>"#))
    );

    let reply = get(&pool, &import).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.body.contains("<h1>Aus Tabelle einfügen</h1>"));
    assert!(reply.body.contains(&format!(
        r#"<a class="back-link" href="{list}">Zurück zu Einnahmen und Ausgaben</a>"#
    )));
    assert!(
        reply
            .body
            .contains(r#"<label for="text">Eingefügte Tabelle</label>"#)
    );
    assert!(reply.body.contains("Vorschau anzeigen"));
    assert!(reply.body.contains("Noch nichts gespeichert"));
    assert!(!reply.body.contains("<select"));
    assert!(reply.body.contains(&format!(
        r#"<a href="{list}" aria-current="page">Einnahmen und Ausgaben</a>"#
    )));
}

#[sqlx::test]
async fn a_spreadsheet_paste_is_previewed_and_nothing_stored(pool: PgPool) {
    let import = new_case(&pool).await;
    let reply = post(&pool, &import, &[("text", SHEET)]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let body = &reply.body;
    assert!(body.contains("Automatisch, erkannt: Tabulator"));
    assert_eq!(selected(body, "delimiter"), Some("detect"));
    assert_eq!(selected(body, "format"), Some("german"));
    assert_eq!(selected(body, "header"), Some("0"));
    assert_eq!(selected(body, "date"), Some("0"));
    assert_eq!(selected(body, "amount"), Some("2"));
    assert_eq!(selected(body, "kind"), Some("sign"));
    assert_eq!(selected(body, "description1"), Some("1"));
    assert_eq!(selected(body, "description2"), Some(""));
    assert!(body.contains(r#"name="mapped" value="tab:3""#));
    assert!(body.contains("Spalte 3 – Betrag"));
    assert!(body.contains("Alle 3 Zeilen lesbar"));
    assert!(body.contains("Gelesen ab Zeile 2"));
    assert!(body.contains("2.000,00\u{a0}€</span> aus 2 Zeilen"));
    assert!(body.contains("49,90\u{a0}€</span> aus 1 Zeile<"));
    assert!(body.contains(r#"<tr id="line-3">"#));
    assert!(body.contains("<td>Ausgabe</td>"));
    assert!(body.contains("Vorschau aktualisieren"));
    // The text comes back as sent, and nothing was stored.
    assert!(body.contains(">\nDatum\tBeschreibung\tBetrag\n15.01.2026"));
    assert_eq!(stored_entries(&pool).await, 0);
}

#[sqlx::test]
async fn a_bank_export_skips_its_preamble_and_reads_soll_and_haben(pool: PgPool) {
    let import = new_case(&pool).await;
    let export = "Kontoinhaber;Erika Mustermann\n\
                  Zeitraum;01.01.2026 - 31.01.2026\n\
                  \n\
                  Buchungstag;Valuta;Empfänger;Verwendungszweck;Umsatz;Währung;S/H\n\
                  02.01.2026;02.01.2026;Beispiel GmbH;RE 2026-001;1.500,00;EUR;H\n\
                  05.01.2026;05.01.2026;Hosting AG;Server Januar;19,99;EUR;S\n\
                  07.01.2026;07.01.2026;Shop;Kabel;5,00;USD;S\n";
    let reply = post(&pool, &import, &[("text", export)]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let body = &reply.body;
    assert!(body.contains("Automatisch, erkannt: Semikolon"));
    assert_eq!(selected(body, "header"), Some("2"));
    assert_eq!(selected(body, "kind"), Some("column-6"));
    assert_eq!(selected(body, "reading"), Some("bank"));
    assert_eq!(selected(body, "currency"), Some("5"));
    assert!(body.contains("Gelesen ab Zeile 5"));
    assert!(body.contains("Beispiel GmbH – RE 2026-001"));
    assert!(body.contains("2 von 3 Zeilen lesbar"));
    assert!(
        body.contains(r##"<a href="#line-7">Zeile 7</a>: In einer anderen Währung als Euro."##)
    );
    assert!(body.contains("1.500,00\u{a0}€</span> aus 1 Zeile<"));
    assert!(body.contains("19,99\u{a0}€</span> aus 1 Zeile<"));
}

#[sqlx::test]
async fn chosen_settings_are_kept_and_applied(pool: PgPool) {
    let import = new_case(&pool).await;
    // Every row as an expense, the description from two columns.
    let reply = post(
        &pool,
        &import,
        &[
            ("text", SHEET),
            ("delimiter", "detect"),
            ("mapped", "tab:3"),
            ("format", "german"),
            ("header", "0"),
            ("date", "0"),
            ("layout", "single"),
            ("amount", "2"),
            ("kind", "expense"),
            ("reading", "bank"),
            ("description1", "1"),
            ("description2", "2"),
            ("description3", ""),
            ("currency", ""),
        ],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let body = &reply.body;
    assert_eq!(selected(body, "kind"), Some("expense"));
    assert_eq!(selected(body, "description2"), Some("2"));
    assert!(body.contains("Honorar Projekt A – 1.200,00"));
    // A positive amount in a column that writes expenses as negative
    // can't be an expense.
    assert!(body.contains("1 von 3 Zeilen lesbar"));
    assert!(body.contains("Das Vorzeichen widerspricht Einnahme oder Ausgabe."));
    assert!(!body.contains("neu vorgeschlagen"));
}

#[sqlx::test]
async fn other_columns_bring_a_new_suggestion(pool: PgPool) {
    let import = new_case(&pool).await;
    let reply = post(
        &pool,
        &import,
        &[
            ("text", SHEET),
            ("delimiter", "comma"),
            ("mapped", "tab:3"),
            ("date", "0"),
        ],
    )
    .await;
    let body = &reply.body;
    assert_eq!(selected(body, "delimiter"), Some("comma"));
    assert!(body.contains("Die Spalten haben sich geändert"));
    assert!(body.contains(r#"name="mapped" value="comma:"#));
}

#[sqlx::test]
async fn missing_choices_are_named_and_linked(pool: PgPool) {
    let import = new_case(&pool).await;
    let reply = post(
        &pool,
        &import,
        &[
            ("text", SHEET),
            ("mapped", "tab:3"),
            ("header", "0"),
            ("date", ""),
            ("layout", "debit-credit"),
            ("debit", "2"),
            ("credit", ""),
            ("description1", ""),
        ],
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = &reply.body;
    assert!(body.contains("<title>Fehler: Aus Tabelle einfügen"));
    assert!(body.contains(r##"<a href="#date">Spalte mit dem Zahlungsdatum auswählen.</a>"##));
    assert!(body.contains(r##"<a href="#credit">Spalte für Haben (Einnahmen) auswählen.</a>"##));
    assert!(body.contains(r##"<a href="#description1">Mindestens eine Spalte"##));
    assert!(body.contains(r#"<select id="date" name="date" aria-describedby="date-help date-error" aria-invalid="true">"#));
    assert!(body.contains(r#"value="debit-credit" checked"#));
    assert!(!body.contains("Zur Vorschau"));
    assert!(!body.contains(r#"id="preview-title""#));
}

#[sqlx::test]
async fn an_unreadable_text_is_explained_and_kept(pool: PgPool) {
    let import = new_case(&pool).await;
    let text = "Datum;Betrag;Text\n15.01.2026;12,00;\"offen\n";
    let reply = post(&pool, &import, &[("text", text)]).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = &reply.body;
    assert!(body.contains("Tabelle nicht lesbar"));
    assert!(body.contains("Das Anführungszeichen in Zeile 2 wird nirgends geschlossen."));
    assert!(body.contains(r#"aria-describedby="text-help text-error" aria-invalid="true""#));
    assert!(body.contains(">\nDatum;Betrag;Text\n"));
    // The delimiter can be changed; the columns can't be chosen yet.
    assert!(body.contains(r#"<select id="delimiter""#));
    assert!(!body.contains(r#"<select id="date""#));

    let reply = post(&pool, &import, &[("text", " \n\t\n")]).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains("Keine Tabelle eingefügt."));
}

#[sqlx::test]
async fn a_leading_line_break_survives_the_round_trip(pool: PgPool) {
    let import = new_case(&pool).await;
    let text = format!("\n{SHEET}");
    let reply = post(&pool, &import, &[("text", &text)]).await;
    // The browser drops the first line break after the tag, not the text's.
    assert!(reply.body.contains(">\n\nDatum\t"));
}

#[sqlx::test]
async fn amounts_in_the_other_format_refuse_the_whole_preview(pool: PgPool) {
    let import = new_case(&pool).await;
    let english = "Date\tDescription\tAmount\n\
                   2026-01-15\tInvoice 1\t1,200.50\n\
                   2026-01-20\tHosting\t-19.99\n";
    let reply = post(&pool, &import, &[("text", english)]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(selected(&reply.body, "format"), Some("english"));

    let reply = post(
        &pool,
        &import,
        &[
            ("text", english),
            ("mapped", "tab:3"),
            ("format", "german"),
            ("header", "0"),
            ("date", "0"),
            ("layout", "single"),
            ("amount", "2"),
            ("kind", "sign"),
            ("description1", "1"),
        ],
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains(
        r##"<a href="#format">In Zeile 2, Spalte 3 steht ein Betrag, der nur im anderen Zahlenformat lesbar ist."##
    ));
    assert!(!reply.body.contains(r#"id="preview-title""#));
}

#[sqlx::test]
async fn payments_of_another_year_are_shown_but_not_counted(pool: PgPool) {
    let import = new_case(&pool).await;
    let text = "Datum\tBeschreibung\tBetrag\n\
                31.12.2025\tHonorar Dezember\t500,00\n\
                02.01.2026\tHonorar Januar\t700,00\n\
                05.01.2026\tHosting\t-19,99\n";
    let reply = post(&pool, &import, &[("text", text)]).await;
    let body = &reply.body;
    assert!(body.contains("2 von 3 Zeilen lesbar"));
    assert!(body.contains("Zahlung aus 2025, gehört nicht in das Steuerjahr 2026."));
    assert!(body.contains("700,00\u{a0}€</span> aus 1 Zeile<"));
}

#[sqlx::test]
async fn a_text_over_the_limit_is_refused_in_german(pool: PgPool) {
    let import = new_case(&pool).await;
    // Over the text limit, but within what the request may carry.
    let text = "x".repeat(1024 * 1024 + 1);
    let reply = post(&pool, &import, &[("text", &text)]).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains("Der Text ist größer als 1 MiB."));

    // Beyond what the request may carry, room for a file and its copy
    // included: the text is gone, the reason not.
    let text = "x".repeat(26 * 1024 * 1024);
    let reply = post(&pool, &import, &[("text", &text)]).await;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(reply.body.contains(
        "Zu viel auf einmal gesendet. Möglich sind höchstens 1 MiB Text oder eine Datei bis 10 MiB."
    ));
}

#[sqlx::test]
async fn only_a_multipart_form_is_read(pool: PgPool) {
    let import = new_case(&pool).await;
    let urlencoded = Request::post(&import)
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("text=a%09b"))
        .unwrap();
    assert_eq!(
        send(&pool, urlencoded).await.status,
        StatusCode::BAD_REQUEST
    );

    let broken = Request::post(&import)
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, MULTIPART)
        .body(Body::from(format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\nno closing boundary"
        )))
        .unwrap();
    assert_eq!(send(&pool, broken).await.status, StatusCode::BAD_REQUEST);

    let not_utf8 = [
        format!("--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\n")
            .into_bytes(),
        b"B\xFCro\r\n".to_vec(),
        format!("--{BOUNDARY}--\r\n").into_bytes(),
    ]
    .concat();
    let request = Request::post(&import)
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, MULTIPART)
        .body(Body::from(not_utf8))
        .unwrap();
    assert_eq!(send(&pool, request).await.status, StatusCode::BAD_REQUEST);
}

#[sqlx::test]
async fn a_case_without_year_gets_no_import(pool: PgPool) {
    let id: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO tax_case (tenant_id, label) SELECT id, 'Ohne Jahr' FROM tenant RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let import = format!("/cases/{id}/entries/import");
    let list = format!("/cases/{id}/entries");
    for reply in [
        get(&pool, &import).await,
        post(&pool, &import, &[("text", SHEET)]).await,
    ] {
        assert_eq!(reply.status, StatusCode::SEE_OTHER);
        assert_eq!(reply.location.as_deref(), Some(list.as_str()));
    }
}

#[sqlx::test]
async fn unknown_and_foreign_cases_are_not_found(pool: PgPool) {
    // The app serves the only tenant there is when it starts.
    let app = common::app(pool.clone(), 8080).await;
    let other = persistence::create_tenant(&pool, "Anderer Haushalt")
        .await
        .unwrap();
    let label = CaseLabel::parse("Fremder Fall").unwrap();
    let foreign = cases::create(&pool, other, &label, TaxYear::new(2026).unwrap())
        .await
        .unwrap();
    for import in [
        format!("/cases/{foreign}/entries/import"),
        "/cases/0195f0a0-0000-7000-8000-000000000000/entries/import".to_owned(),
        "/cases/unknown-case/entries/import".to_owned(),
    ] {
        for request in [
            Request::get(&import).body(Body::empty()),
            Request::post(&import)
                .header(header::CONTENT_TYPE, MULTIPART)
                .header("sec-fetch-site", "same-origin")
                .body(Body::from(multipart(&[("text", SHEET)]))),
        ] {
            let mut request = request.unwrap();
            request
                .headers_mut()
                .insert(header::HOST, "localhost:8080".parse().unwrap());
            let reply = app.clone().oneshot(request).await.unwrap();
            assert_eq!(reply.status(), StatusCode::NOT_FOUND, "{import}");
        }
    }
}

#[sqlx::test]
async fn a_post_from_another_site_is_refused(pool: PgPool) {
    let import = new_case(&pool).await;
    let request = Request::post(&import)
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "cross-site")
        .header(header::CONTENT_TYPE, MULTIPART)
        .body(Body::from(multipart(&[("text", SHEET)])))
        .unwrap();
    let reply = send(&pool, request).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
}

#[sqlx::test]
async fn without_a_sign_the_kind_is_left_to_choose(pool: PgPool) {
    let import = new_case(&pool).await;
    let text = "Datum\tBeschreibung\tBetrag\n\
                15.01.2026\tBüromaterial\t12,50\n\
                20.01.2026\tFachbuch\t39,00\n";
    let reply = post(&pool, &import, &[("text", text)]).await;
    // Not an error yet: nothing has been chosen so far.
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(selected(&reply.body, "kind"), Some(""));
    assert!(reply.body.contains("Nicht jede Spalte ließ sich erkennen."));
    assert!(!reply.body.contains("error-summary"));
}

/// The value of attribute `name` in one tag.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let start = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    let end = start + tag[start..].find('"')?;
    Some(&tag[start..end])
}

/// What a browser sends for the import form on `body` besides the text:
/// hidden fields, the selected option of every select, and checked radio
/// buttons and boxes. Values in these tests need no unescaping.
fn fields_of(body: &str) -> Vec<(String, String)> {
    let mut fields = Vec::new();
    for piece in body.split("<input").skip(1) {
        let tag = &piece[..piece.find('>').unwrap()];
        let kind = attribute(tag, "type").unwrap_or("text");
        let sent = kind == "hidden" || (tag.contains(" checked") && kind != "text");
        if let (true, Some(name), Some(value)) =
            (sent, attribute(tag, "name"), attribute(tag, "value"))
        {
            fields.push((name.to_owned(), value.to_owned()));
        }
    }
    for piece in body.split("<select").skip(1) {
        let select = &piece[..piece.find("</select>").unwrap()];
        let name = attribute(select, "name").unwrap();
        if let Some(value) = selected(body, attribute(select, "id").unwrap()) {
            fields.push((name.to_owned(), value.to_owned()));
        }
    }
    fields
}

/// Sends the form on `body` again with `text`, as "Vorschau aktualisieren"
/// or, with `commit`, as "Zahlungen übernehmen". `change` replaces or adds
/// fields.
async fn resend(
    pool: &PgPool,
    path: &str,
    body: &str,
    text: &str,
    commit: bool,
    change: &[(&str, &str)],
) -> Reply {
    resend_with_file(pool, path, body, text, None, commit, change).await
}

/// Like [`resend`], with `file` chosen in the file input.
async fn resend_with_file(
    pool: &PgPool,
    path: &str,
    body: &str,
    text: &str,
    file: Option<File<'_>>,
    commit: bool,
    change: &[(&str, &str)],
) -> Reply {
    let mut fields = fields_of(body);
    fields.retain(|(name, _)| !change.iter().any(|(changed, _)| changed == name));
    fields.extend(
        change
            .iter()
            .map(|&(name, value)| (name.to_owned(), value.to_owned())),
    );
    fields.push(("text".to_owned(), text.to_owned()));
    if commit {
        fields.push(("action".to_owned(), "commit".to_owned()));
    }
    let pairs: Vec<(&str, &str)> = fields
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    post_with_file(pool, path, &pairs, file).await
}

/// Opens the empty form, previews `text` and returns the preview.
async fn previewed(pool: &PgPool, import: &str, text: &str) -> Reply {
    let empty = get(pool, import).await;
    assert!(attribute_value(&empty.body, "batch").is_some());
    let reply = resend(pool, import, &empty.body, text, false, &[]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply
}

fn attribute_value<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    let start = body.find(&format!(r#"name="{name}" value=""#))? + name.len() + 15;
    let end = start + body[start..].find('"')?;
    Some(&body[start..end])
}

#[sqlx::test]
async fn previewed_payments_are_taken_over_as_one_batch(pool: PgPool) {
    let import = new_case(&pool).await;
    let preview = previewed(&pool, &import, SHEET).await;
    assert!(preview.body.contains("3 Zahlungen übernehmen"));
    assert!(preview.body.contains("Wird übernommen"));
    let batch = attribute_value(&preview.body, "batch").unwrap().to_owned();
    assert_eq!(stored_entries(&pool).await, 0);

    let reply = resend(&pool, &import, &preview.body, SHEET, true, &[]).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    let batch_page = format!("{import}/{batch}");
    assert_eq!(reply.location.as_deref(), Some(batch_page.as_str()));
    assert_eq!(stored_entries(&pool).await, 3);

    let page = get(&pool, &batch_page).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("3 Zahlungen übernommen"));
    assert!(page.body.contains("2.000,00\u{a0}€</span> aus 2 Zahlungen"));
    assert!(page.body.contains("49,90\u{a0}€</span> aus 1 Zahlung<"));
    assert!(!page.body.contains("schon gespeichert"));
    // A successful submit is announced, and focus stays where it lands.
    assert!(
        page.body
            .contains(r#"<section class="status-panel status-success" role="status""#)
    );
    assert!(!page.body.contains("autofocus"));

    let list = get(&pool, import.trim_end_matches("/import")).await;
    assert!(list.body.contains("Honorar Projekt B"));
    assert!(list.body.contains("Software-Abonnement"));
}

#[sqlx::test]
async fn the_same_form_sent_twice_stores_once(pool: PgPool) {
    let import = new_case(&pool).await;
    let preview = previewed(&pool, &import, SHEET).await;
    let first = resend(&pool, &import, &preview.body, SHEET, true, &[]).await;
    assert_eq!(first.status, StatusCode::SEE_OTHER);
    let again = resend(&pool, &import, &preview.body, SHEET, true, &[]).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert!(again.body.contains("3 Zahlungen übernommen"));
    assert!(again.body.contains("Diese Übernahme war schon gespeichert"));
    // Sent twice is still a success: announced, not focused.
    assert!(
        again
            .body
            .contains(r#"<section class="status-panel status-success" role="status""#)
    );
    assert!(!again.body.contains("autofocus"));
    assert_eq!(stored_entries(&pool).await, 3);
}

#[sqlx::test]
async fn pasting_the_same_table_again_takes_nothing_over_unless_ticked(pool: PgPool) {
    let import = new_case(&pool).await;
    let preview = previewed(&pool, &import, SHEET).await;
    let stored = resend(&pool, &import, &preview.body, SHEET, true, &[]).await;
    let batch_page = stored.location.unwrap();

    let again = previewed(&pool, &import, SHEET).await;
    let body = &again.body;
    assert_ne!(
        attribute_value(body, "batch"),
        attribute_value(&preview.body, "batch"),
        "a new form gets a new batch"
    );
    assert!(body.contains(&format!(r#"<a href="{batch_page}">übernommen worden</a>"#)));
    assert!(body.contains("Schon erfasst als <a href=\"/cases/"));
    assert!(body.contains("„Honorar Projekt A“</a>, mit gleichem Tag"));
    assert!(body.contains("3 Zeilen sind\n    vielleicht schon erfasst"));
    assert!(body.contains("Keine Zeile zum Übernehmen."));
    assert!(body.contains("0,00\u{a0}€</span> aus 0 Zeilen"));
    assert!(
        body.contains(r#"<input type="checkbox" name="include" value="3" form="import-form">"#)
    );

    // Nothing to take over: refused with an error, nothing stored.
    let refused = resend(&pool, &import, body, SHEET, true, &[]).await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(refused.body.contains("Keine Zahlung zum Übernehmen."));
    assert_eq!(stored_entries(&pool).await, 3);

    // Ticked, previewed, then taken over: only that row.
    let ticked = resend(&pool, &import, body, SHEET, false, &[("include", "3")]).await;
    assert_eq!(ticked.status, StatusCode::OK, "{}", ticked.body);
    assert!(ticked.body.contains("Wird trotzdem übernommen."));
    assert!(
        ticked
            .body
            .contains(r#"value="3" form="import-form" checked>"#)
    );
    assert!(ticked.body.contains("1 Zahlung übernehmen"));
    let reply = resend(&pool, &import, &ticked.body, SHEET, true, &[]).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(stored_entries(&pool).await, 4);
}

#[sqlx::test]
async fn likely_duplicates_and_repeated_rows_are_named(pool: PgPool) {
    let import = new_case(&pool).await;
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = cases::list(&pool, tenant).await.unwrap()[0].id;
    let id = entries::new_id(&pool).await.unwrap();
    let typed = steuerwork::domain::entry::Entry {
        reference: None,
        kind: steuerwork::domain::entry::EntryKind::Expense,
        paid_on: jiff::civil::date(2026, 1, 20),
        amount: steuerwork::domain::entry::PaymentAmount::new(
            steuerwork::domain::money::Eur::from_cents(4_990),
        )
        .unwrap(),
        description: Some(steuerwork::domain::entry::Description::parse("Lizenz").unwrap()),
    };
    entries::create(&pool, tenant, case, id, &typed)
        .await
        .unwrap();

    let text = "Datum\tBeschreibung\tBetrag\n\
                20.01.2026\tSoftware-Abonnement\t-49,90\n\
                21.01.2026\tKaffee\t-3,50\n\
                21.01.2026\tkaffee\t-3,50\n";
    let reply = previewed(&pool, &import, text).await;
    let body = &reply.body;
    assert!(body.contains(&format!(
        r#"Vielleicht schon erfasst: <a href="/cases/{case}/entries/{id}">„Lizenz“</a> hat denselben Tag und Betrag."#
    )));
    assert!(body.contains(r##"Gleiche Zahlung wie in <a href="#line-3">Zeile 3</a>."##));
    assert!(body.contains("Zeile 4 trotzdem übernehmen"));
    assert!(body.contains("1 Zahlung übernehmen"));
    assert!(body.contains("3,50\u{a0}€</span> aus 1 Zeile<"));
}

#[sqlx::test]
async fn a_changed_preview_is_shown_again_instead_of_stored(pool: PgPool) {
    let import = new_case(&pool).await;
    let preview = previewed(&pool, &import, SHEET).await;

    // A setting changed without updating the preview.
    let reply = resend(
        &pool,
        &import,
        &preview.body,
        SHEET,
        true,
        &[("kind", "expense")],
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.body);
    assert!(
        reply
            .body
            .contains("Nichts übernommen: die Vorschau hat sich geändert")
    );
    // Nothing was stored, so the warning takes focus, as an error summary does.
    assert!(reply.body.contains(
        r#"<section class="status-panel status-warning" aria-labelledby="stale-title" tabindex="-1" autofocus>"#
    ));
    // Every row as an expense: the positive ones contradict their sign.
    assert!(reply.body.contains("1 Zahlung übernehmen"));
    assert_eq!(stored_entries(&pool).await, 0);

    // The text changed.
    let longer = format!("{SHEET}04.02.2026\tPorto\t-1,00\n");
    let reply = resend(&pool, &import, &preview.body, &longer, true, &[]).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.body.contains("4 Zahlungen übernehmen"));
    assert_eq!(stored_entries(&pool).await, 0);

    // An entry was stored in between that matches a row.
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = cases::list(&pool, tenant).await.unwrap()[0].id;
    let typed = steuerwork::domain::entry::Entry {
        reference: None,
        kind: steuerwork::domain::entry::EntryKind::Receipt,
        paid_on: jiff::civil::date(2026, 2, 3),
        amount: steuerwork::domain::entry::PaymentAmount::new(
            steuerwork::domain::money::Eur::from_cents(80_000),
        )
        .unwrap(),
        description: Some(
            steuerwork::domain::entry::Description::parse("Honorar Projekt B").unwrap(),
        ),
    };
    let id = entries::new_id(&pool).await.unwrap();
    entries::create(&pool, tenant, case, id, &typed)
        .await
        .unwrap();
    let reply = resend(&pool, &import, &preview.body, SHEET, true, &[]).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.body.contains("Schon erfasst als"));
    assert!(reply.body.contains("2 Zahlungen übernehmen"));
    assert_eq!(stored_entries(&pool).await, 1);

    // Taken over from the new preview.
    let reply = resend(&pool, &import, &reply.body, SHEET, true, &[]).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(stored_entries(&pool).await, 3);
}

#[sqlx::test]
async fn taking_over_needs_the_batch_of_this_case(pool: PgPool) {
    let import = new_case(&pool).await;
    let other = new_case(&pool).await;
    let preview = previewed(&pool, &import, SHEET).await;

    let without = resend(&pool, &import, &preview.body, SHEET, true, &[("batch", "")]).await;
    assert_eq!(without.status, StatusCode::BAD_REQUEST);

    let stored = resend(&pool, &import, &preview.body, SHEET, true, &[]).await;
    assert_eq!(stored.status, StatusCode::SEE_OTHER);
    let elsewhere = previewed(&pool, &other, SHEET).await;
    let batch = attribute_value(&preview.body, "batch").unwrap();
    let reused = resend(
        &pool,
        &other,
        &elsewhere.body,
        SHEET,
        true,
        &[("batch", batch)],
    )
    .await;
    assert_eq!(reused.status, StatusCode::BAD_REQUEST);
    assert_eq!(stored_entries(&pool).await, 3);
}

#[sqlx::test]
async fn unknown_and_foreign_batches_are_not_found(pool: PgPool) {
    let import = new_case(&pool).await;
    let other = new_case(&pool).await;
    let preview = previewed(&pool, &import, SHEET).await;
    let stored = resend(&pool, &import, &preview.body, SHEET, true, &[]).await;
    let batch_page = stored.location.unwrap();
    let batch = batch_page.rsplit('/').next().unwrap();
    assert_eq!(get(&pool, &batch_page).await.status, StatusCode::OK);

    // The app serves the only tenant there is when it starts.
    let app = common::app(pool.clone(), 8080).await;
    let stranger = persistence::create_tenant(&pool, "Anderer Haushalt")
        .await
        .unwrap();
    let label = CaseLabel::parse("Fremder Fall").unwrap();
    let foreign = cases::create(&pool, stranger, &label, TaxYear::new(2026).unwrap())
        .await
        .unwrap();
    for path in [
        format!("{other}/{batch}"),
        format!("/cases/{foreign}/entries/import/{batch}"),
        format!("{import}/0195f0a0-0000-7000-8000-000000000000"),
        format!("{import}/not-a-batch"),
        format!("{}/{}", import, batch.to_uppercase()),
    ] {
        let request = Request::get(&path)
            .header(header::HOST, "localhost:8080")
            .body(Body::empty())
            .unwrap();
        let reply = app.clone().oneshot(request).await.unwrap();
        assert_eq!(reply.status(), StatusCode::NOT_FOUND, "{path}");
    }
}

/// A German bank export: semicolons, a preamble, Windows-1252 umlauts.
const BANK_1252: &[u8] = b"Kontoinhaber;Muster\r\n\
\r\n\
Buchungstag;Verwendungszweck;Betrag\r\n\
15.01.2026;Honorar M\xFCller;1.200,00\r\n\
20.01.2026;B\xFCrobedarf;-49,90\r\n";

/// The same export saved as UTF-8.
const BANK_UTF8: &str = "Kontoinhaber;Muster\r\n\
\r\n\
Buchungstag;Verwendungszweck;Betrag\r\n\
15.01.2026;Honorar Müller;1.200,00\r\n\
20.01.2026;Bürobedarf;-49,90\r\n";

/// Opens the empty form and sends it with `file` chosen.
async fn uploaded(pool: &PgPool, import: &str, file: File<'_>, change: &[(&str, &str)]) -> Reply {
    let empty = get(pool, import).await;
    resend_with_file(pool, import, &empty.body, "", Some(file), false, change).await
}

#[sqlx::test]
async fn a_csv_file_is_previewed_and_carried_back(pool: PgPool) {
    let import = new_case(&pool).await;
    let empty = get(&pool, &import).await;
    assert!(empty.body.contains(r#"enctype="multipart/form-data""#));
    assert!(
        empty
            .body
            .contains(r#"<input type="file" id="file" name="file""#)
    );
    assert!(!empty.body.contains(r#"id="encoding""#));

    let reply = uploaded(&pool, &import, ("Umsätze.csv", BANK_UTF8.as_bytes()), &[]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let body = &reply.body;
    assert!(
        body.contains(
            r#"Gewählte Datei: <strong class="file-name">Umsätze.csv</strong>, 128 Bytes"#
        )
    );
    assert!(body.contains("Wie die Datei gelesen wird"));
    assert_eq!(selected(body, "encoding"), Some("utf-8"));
    assert!(body.contains("Automatisch, erkannt: Semikolon"));
    assert!(body.contains("Alle 2 Zeilen lesbar"));
    assert!(body.contains("Honorar Müller"));
    assert!(
        !body.contains(r#"id="text""#),
        "no text field next to a file"
    );
    let copy = attribute_value(body, "file-copy").unwrap();
    assert_eq!(BASE64.decode(copy).unwrap(), BANK_UTF8.as_bytes());
    assert_eq!(attribute_value(body, "file-name"), Some("Umsätze.csv"));
    assert_eq!(stored_entries(&pool).await, 0);

    // Sent again without choosing anew: the copy is read.
    let again = resend(&pool, &import, body, "", false, &[]).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert!(again.body.contains("Honorar Müller"));
}

#[sqlx::test]
async fn the_character_set_is_chosen_never_guessed(pool: PgPool) {
    let import = new_case(&pool).await;
    let reply = uploaded(&pool, &import, ("bank.csv", BANK_1252), &[]).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let message = "Zeile 4 ist nicht in UTF-8 geschrieben. Viele Banken und ältere Programme speichern Windows-1252: diesen Zeichensatz wählen.";
    assert!(
        reply
            .body
            .contains(&format!(r##"<a href="#encoding">{message}</a>"##))
    );
    assert!(
        reply
            .body
            .contains(r#"<p class="field-error" id="encoding-error">"#)
    );
    assert!(!reply.body.contains(r#"id="preview-title""#));
    // The file stays, so only the character set needs choosing.
    assert!(attribute_value(&reply.body, "file-copy").is_some());

    let read = resend(
        &pool,
        &import,
        &reply.body,
        "",
        false,
        &[("encoding", "windows-1252")],
    )
    .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert_eq!(selected(&read.body, "encoding"), Some("windows-1252"));
    assert!(read.body.contains("Honorar Müller"));
    assert!(read.body.contains("Bürobedarf"));

    // UTF-8 read as Windows-1252 is refused rather than garbled.
    let garbled = uploaded(
        &pool,
        &import,
        ("bank.csv", BANK_UTF8.as_bytes()),
        &[("encoding", "windows-1252")],
    )
    .await;
    assert_eq!(garbled.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        garbled
            .body
            .contains("als Windows-1252 gelesen wären Umlaute verfälscht")
    );
}

#[sqlx::test]
async fn excel_damaged_and_oversized_files_are_refused_and_dropped(pool: PgPool) {
    let import = new_case(&pool).await;
    let xls = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1\0\0\0\0";
    let reply = uploaded(&pool, &import, ("tabelle.xls", xls), &[]).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        reply
            .body
            .contains(r##"<a href="#file">Das ist eine Excel-Datei im alten Format (XLS)."##)
    );
    assert!(
        reply
            .body
            .contains(r#"aria-describedby="file-help file-error" aria-invalid="true""#)
    );
    assert!(attribute_value(&reply.body, "file-copy").is_none());
    assert!(reply.body.contains(r#"id="text""#));

    let reply = uploaded(&pool, &import, ("tabelle.xlsx", XLSX), &[]).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains(r##"<a href="#file">Das ist eine Excel-Datei (XLSX). In Excel oder LibreOffice „Speichern unter“ wählen und das Format ODS oder CSV.</a>"##));
    assert!(attribute_value(&reply.body, "file-copy").is_none());

    let damaged = &ODS[..ODS.len() / 2];
    let reply = uploaded(&pool, &import, ("tabelle.ods", damaged), &[]).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        reply
            .body
            .contains("Die Datei lässt sich nicht als ODS-Tabelle lesen")
    );
    assert!(attribute_value(&reply.body, "file-copy").is_none());

    let large = vec![b'a'; 10 * 1024 * 1024 + 1];
    let reply = uploaded(&pool, &import, ("gross.csv", &large), &[]).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        reply.body.contains(
            "Die Datei ist größer als 10 MiB. Die Tabelle auf mehrere Dateien aufteilen."
        )
    );
    assert!(attribute_value(&reply.body, "file-copy").is_none());
}

#[sqlx::test]
async fn text_and_a_file_together_are_refused(pool: PgPool) {
    let import = new_case(&pool).await;
    let empty = get(&pool, &import).await;
    let reply = resend_with_file(
        &pool,
        &import,
        &empty.body,
        SHEET,
        Some(("bank.csv", BANK_UTF8.as_bytes())),
        false,
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains(
        r##"<a href="#file">Entweder Text einfügen oder eine Datei wählen, nicht beides."##
    ));
    assert!(reply.body.contains("Honorar Projekt A"), "the text stays");
    assert!(!reply.body.contains(r#"id="preview-title""#));
}

#[sqlx::test]
async fn a_newly_chosen_file_replaces_the_carried_copy(pool: PgPool) {
    let import = new_case(&pool).await;
    let first = uploaded(&pool, &import, ("januar.csv", BANK_UTF8.as_bytes()), &[]).await;
    let other = "Datum;Beschreibung;Betrag\n10.03.2026;Fachbuch;-39,00\n";
    let reply = resend_with_file(
        &pool,
        &import,
        &first.body,
        "",
        Some(("maerz.csv", other.as_bytes())),
        false,
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(reply.body.contains("maerz.csv"));
    assert!(reply.body.contains("Fachbuch"));
    assert!(!reply.body.contains("Honorar Müller"));
    // Suggested anew for the new file, without the preamble of the old one.
    assert_eq!(selected(&reply.body, "header"), Some("0"));
    assert!(reply.body.contains("Die Zeile ist lesbar</h2>"));
    assert!(!reply.body.contains("Die Spalten haben sich geändert"));
}

#[sqlx::test]
async fn a_copy_this_page_cannot_have_sent_is_refused(pool: PgPool) {
    let import = new_case(&pool).await;
    let reply = post(
        &pool,
        &import,
        &[("file-copy", "not base64!"), ("file-name", "a.csv")],
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    let too_long = "A".repeat(4 * (10 * 1024 * 1024 / 3 + 1) + 4);
    let reply = post(&pool, &import, &[("file-copy", &too_long)]).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
}

#[sqlx::test]
async fn payments_from_a_file_are_stored_with_its_name_and_hash(pool: PgPool) {
    let import = new_case(&pool).await;
    let preview = uploaded(
        &pool,
        &import,
        ("../Umsätze\u{202E}.csv", BANK_1252),
        &[("encoding", "windows-1252")],
    )
    .await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.body);
    assert!(preview.body.contains("2 Zahlungen übernehmen"));

    let reply = resend(&pool, &import, &preview.body, "", true, &[]).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(stored_entries(&pool).await, 2);
    let page = get(&pool, &reply.location.unwrap()).await;
    assert!(page.body.contains("Aus der Datei „Umsätze.csv“."));

    let (source, name, hash): (String, String, Vec<u8>) =
        sqlx::query_as("SELECT source, file_name, file_sha256 FROM import_batch")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((source.as_str(), name.as_str()), ("csv", "Umsätze.csv"));
    assert_eq!(hash, Sha256::digest(BANK_1252).to_vec());

    // The same rows pasted are recognised by their cells.
    let pasted = previewed(&pool, &import, BANK_UTF8).await;
    assert!(
        pasted
            .body
            .contains("Eine Tabelle mit demselben Inhalt ist in diesem Steuerfall schon")
    );
}

/// A LibreOffice Calc file with two sheets: payments with formulas, a
/// hidden row and a rounded amount, and notes (see `fixtures/import`).
const ODS: &[u8] = include_bytes!("../fixtures/import/zahlungen.ods");
/// The same table saved by LibreOffice as an Excel workbook.
const XLSX: &[u8] = include_bytes!("../fixtures/import/zahlungen.xlsx");

#[sqlx::test]
async fn an_ods_file_is_previewed_from_its_stored_values(pool: PgPool) {
    let import = new_case(&pool).await;
    let empty = get(&pool, &import).await;
    assert!(empty.body.contains(r#"accept=".csv,.txt,.ods,"#));

    let reply = uploaded(&pool, &import, ("Kasse 2026.ods", ODS), &[]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let body = &reply.body;
    assert!(body.contains(r#"Gewählte Datei: <strong class="file-name">Kasse 2026.ods</strong>"#));
    assert_eq!(selected(body, "sheet"), Some("1"));
    assert!(body.contains(r#"<option value="2">Notizen</option>"#));
    assert!(
        !body.contains(r#"id="encoding""#),
        "no character set to choose"
    );
    assert!(
        !body.contains(r#"id="delimiter""#),
        "no delimiter to choose"
    );
    assert!(body.contains("Alle 5 Zeilen lesbar"));
    assert!(body.contains("Eine Zeile ist\n    in der Tabelle ausgeblendet oder weggefiltert"));
    assert!(body.contains("Betrag aus einer Formel."));
    assert!(body.contains(r#"<span class="muted note">In der Tabelle ausgeblendet.</span>"#));
    assert!(body.contains("Betrag auf Cent gerundet, in der Datei steht −23,7524\u{a0}€."));
    assert!(body.contains("23,75\u{a0}€"));
    assert!(body.contains("Café &#38; Co – Bewirtung Kunde A"));
    assert_eq!(
        BASE64
            .decode(attribute_value(body, "file-copy").unwrap())
            .unwrap(),
        ODS
    );
    assert_eq!(stored_entries(&pool).await, 0);

    // The other sheet is another table, with columns suggested anew.
    let notes = resend(&pool, &import, body, "", false, &[("sheet", "2")]).await;
    assert_eq!(selected(&notes.body, "sheet"), Some("2"));
    assert!(notes.body.contains("Nur zur Erinnerung"));
    assert!(!notes.body.contains(r#"id="preview-title""#));
    assert!(!notes.body.contains("ausgeblendet oder weggefiltert"));
}

#[sqlx::test]
async fn payments_from_an_ods_file_are_stored_with_their_sheet(pool: PgPool) {
    let import = new_case(&pool).await;
    let preview = uploaded(&pool, &import, ("Kasse 2026.ods", ODS), &[]).await;
    assert!(preview.body.contains("5 Zahlungen übernehmen"));
    let reply = resend(&pool, &import, &preview.body, "", true, &[]).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(stored_entries(&pool).await, 5);
    let page = get(&pool, &reply.location.unwrap()).await;
    assert!(page.body.contains("Aus der Datei „Kasse 2026.ods“."));

    let (source, hash, sheet): (String, Vec<u8>, String) =
        sqlx::query_as("SELECT source, file_sha256, mapping->>'sheet' FROM import_batch")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(source, "ods");
    assert_eq!(hash, Sha256::digest(ODS).to_vec());
    assert_eq!(sheet, "Zahlungen 2026");
    let amounts: Vec<i64> =
        sqlx::query_scalar("SELECT amount_cents FROM entry_version ORDER BY paid_on")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(amounts, [119_000, 2_375, 8_990, 123_450, 4_200]);
}

#[sqlx::test]
async fn a_sheet_that_does_not_exist_counts_as_not_chosen(pool: PgPool) {
    let import = new_case(&pool).await;
    let reply = uploaded(&pool, &import, ("Kasse.ods", ODS), &[]).await;
    // The file has two sheets; a third, chosen by an old form, doesn't
    // exist and counts as not chosen.
    let reply = resend(&pool, &import, &reply.body, "", false, &[("sheet", "3")]).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(selected(&reply.body, "sheet"), Some("1"));
}

#[sqlx::test]
async fn a_document_number_column_is_suggested_shown_and_stored(pool: PgPool) {
    let import = new_case(&pool).await;
    let text = "Datum\tBeleg-Nr.\tBeschreibung\tBetrag\n\
                15.01.2026\tRE-2026-01\tHonorar Projekt A\t1.200,00\n\
                20.01.2026\t\tSoftware-Abonnement\t-49,90\n";
    let preview = previewed(&pool, &import, text).await;
    assert_eq!(selected(&preview.body, "reference"), Some("1"));
    assert!(
        preview
            .body
            .contains(r#"Honorar Projekt A <span class="muted">· Beleg-Nr. RE-2026-01</span>"#)
    );
    assert!(preview.body.contains("2 Zahlungen übernehmen"));

    let reply = resend(&pool, &import, &preview.body, text, true, &[]).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = cases::list(&pool, tenant).await.unwrap()[0].id;
    let references: Vec<Option<String>> = entries::list(&pool, tenant, case)
        .await
        .unwrap()
        .into_iter()
        .map(|current| {
            current
                .version
                .entry
                .reference
                .map(|r| r.as_str().to_owned())
        })
        .collect();
    assert_eq!(references, [Some("RE-2026-01".to_owned()), None]);
}
