//! Pasting a table through the web interface: the preview stores nothing.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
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
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend_from_slice(
            format!(
                "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .as_bytes(),
        );
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

async fn post(pool: &PgPool, path: &str, fields: &[(&str, &str)]) -> Reply {
    let request = Request::post(path)
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, MULTIPART)
        .body(Body::from(multipart(fields)))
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

    // Beyond what the request may carry: the text is gone, the reason not.
    let text = "ä".repeat(1024 * 1024);
    let reply = post(&pool, &import, &[("text", &text)]).await;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(reply.body.contains("Der Text ist größer als 1 MiB."));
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
    post(pool, path, &pairs).await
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
        kind: steuerwork::domain::entry::EntryKind::Expense,
        paid_on: jiff::civil::date(2026, 1, 20),
        amount: steuerwork::domain::entry::PaymentAmount::new(
            steuerwork::domain::money::Eur::from_cents(4_990),
        )
        .unwrap(),
        description: steuerwork::domain::entry::Description::parse("Lizenz").unwrap(),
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
        kind: steuerwork::domain::entry::EntryKind::Receipt,
        paid_on: jiff::civil::date(2026, 2, 3),
        amount: steuerwork::domain::entry::PaymentAmount::new(
            steuerwork::domain::money::Eur::from_cents(80_000),
        )
        .unwrap(),
        description: steuerwork::domain::entry::Description::parse("Honorar Projekt B").unwrap(),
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
