//! „Steuerwissen“: the German help articles of `knowledge/de-DE/`,
//! compiled into the binary and served as pages.
//!
//! An article is Markdown with a short front matter. Only a small subset
//! of Markdown is allowed, enough for plain explanations: sections,
//! paragraphs, lists, emphasis, tables and links to official texts. The
//! HTML is written here rather than by the parser's own writer, because
//! that one aligns table columns with inline styles, which the content
//! security policy blocks, and knows nothing of the component catalogue.
//! Anything outside the subset is an error, and a test renders every
//! article, so a mistake fails the build's tests instead of a page.

use std::sync::LazyLock;

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::Uri;
use axum::response::Response;
use pulldown_cmark::{Alignment, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::Deserialize;

use super::interview_text;
use super::{AppState, Nav, Shell, database_error, internal_error, not_found, render};
use crate::domain::eligibility::Question;
use crate::persistence::{self, cases::CaseId};
use crate::web::theme::Theme;

/// The articles' Markdown, in the order the index lists them.
const SOURCES: [&str; 1] = [include_str!("../../knowledge/de-DE/eur-gewinn.md")];

/// Where the index of all articles is.
pub(super) const INDEX_PATH: &str = "/knowledge";

/// The page of the article `id`.
pub(super) fn url(id: &str) -> String {
    format!("{INDEX_PATH}/{id}")
}

/// A link to an article from another page, which its back link returns
/// to: `back` is that page's own path.
pub(super) fn url_from(id: &str, section: Option<&str>, back: &str) -> String {
    let mut url = format!("{}?back={}", url(id), encode_path(back));
    if let Some(section) = section {
        url.push('#');
        url.push_str(section);
    }
    url
}

/// Percent-encodes the characters of a path that a query value can't
/// hold as they are. Paths of this site only have the others.
fn encode_path(path: &str) -> String {
    path.replace('%', "%25")
        .replace('/', "%2F")
        .replace('&', "%26")
        .replace('#', "%23")
        .replace('?', "%3F")
}

/// How far a professional has checked an article.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Review {
    /// Not yet checked by anyone qualified in tax.
    Unreviewed,
}

impl Review {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "ungeprüft" => Some(Self::Unreviewed),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Unreviewed => "Noch nicht fachlich geprüft",
        }
    }
}

/// One article, ready to show.
#[derive(Debug)]
pub(super) struct Article {
    pub(super) id: &'static str,
    title: &'static str,
    /// One sentence on what the article explains, for the index.
    summary: &'static str,
    /// The tax year it is written for.
    period: &'static str,
    review: Review,
    /// The body as HTML, without the title.
    body: String,
}

impl Article {
    pub(super) fn title(&self) -> &'static str {
        self.title
    }
}

static ARTICLES: LazyLock<Result<Vec<Article>, String>> =
    LazyLock::new(|| SOURCES.iter().map(|source| parse(source)).collect());

/// Every article, or why one of them can't be shown.
fn articles() -> Result<&'static [Article], &'static str> {
    ARTICLES.as_deref().map_err(String::as_str)
}

/// The article `id`, if there is one that can be shown.
pub(super) fn article(id: &str) -> Option<&'static Article> {
    articles().ok()?.iter().find(|article| article.id == id)
}

/// Reads an article: front matter, then the Markdown body.
fn parse(source: &'static str) -> Result<Article, String> {
    let rest = source
        .strip_prefix("---\n")
        .ok_or("Der Kopf fehlt.".to_owned())?;
    let (head, body) = rest
        .split_once("\n---\n")
        .ok_or("Der Kopf ist nicht abgeschlossen.".to_owned())?;
    let field = |key: &str| {
        head.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix(": "))
            .ok_or(format!("„{key}“ fehlt im Kopf."))
    };
    let id = field("article_id")?;
    let title = field("title")?;
    let review = field("review")?;
    let article = Article {
        id,
        title,
        summary: field("summary")?,
        period: field("period")?,
        review: Review::parse(review).ok_or(format!("Unbekannter Prüfstatus „{review}“."))?,
        body: to_html(body, title).map_err(|err| format!("{id}: {err}"))?,
    };
    Ok(article)
}

/// Turns a German heading into an anchor: „Wann nicht“ → `wann-nicht`.
fn slug(text: &str) -> String {
    let mut slug = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' => slug.push_str("ae"),
            'ö' => slug.push_str("oe"),
            'ü' => slug.push_str("ue"),
            'ß' => slug.push_str("ss"),
            c if c.is_ascii_alphanumeric() => slug.push(c),
            _ if !slug.is_empty() && !slug.ends_with('-') => slug.push('-'),
            _ => {}
        }
    }
    slug.trim_end_matches('-').to_owned()
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

/// Where the writer is inside a table.
struct Table {
    alignments: Vec<Alignment>,
    in_head: bool,
    /// The cell being written, counted from 0 in its row.
    cell: usize,
}

impl Table {
    /// The tag of the current cell and its attributes: column headers
    /// in the head, the first cell of a body row as its row header.
    fn cell(&self) -> (&'static str, &'static str, bool) {
        let numeric = self.alignments.get(self.cell) == Some(&Alignment::Right);
        if self.in_head {
            ("th", r#" scope="col""#, numeric)
        } else if self.cell == 0 {
            ("th", r#" scope="row""#, numeric)
        } else {
            ("td", "", numeric)
        }
    }
}

/// A heading being collected: its text gives its anchor.
struct Heading {
    level: HeadingLevel,
    html: String,
    text: String,
}

/// Writes the HTML of an article body, event by event.
struct Writer<'a> {
    title: &'a str,
    out: String,
    heading: Option<Heading>,
    seen_title: bool,
    /// Anchors given so far, to keep them unique.
    anchors: Vec<String>,
    /// The anchor of the current section, which names its tables.
    section: String,
    table: Option<Table>,
    /// The publisher of the link being written.
    link: Option<&'static str>,
}

impl Writer<'_> {
    /// Where output goes now: into the heading being collected, if any.
    fn buffer(&mut self) -> &mut String {
        match &mut self.heading {
            Some(heading) => &mut heading.html,
            None => &mut self.out,
        }
    }

    fn push(&mut self, html: &str) {
        self.buffer().push_str(html);
    }

    fn text(&mut self, text: &str) {
        if let Some(heading) = &mut self.heading {
            heading.text.push_str(text);
        }
        escape(text, self.buffer());
    }

    fn event(&mut self, event: Event<'_>) -> Result<(), String> {
        match event {
            Event::Text(text) => self.text(&text),
            Event::Code(code) => {
                self.push("<code>");
                self.text(&code);
                self.push("</code>");
            }
            Event::SoftBreak => self.push("\n"),
            Event::HardBreak => self.push("<br>\n"),
            Event::Start(tag) => self.start(tag)?,
            Event::End(tag) => self.end(tag)?,
            Event::Html(html) | Event::InlineHtml(html) => {
                return Err(format!("HTML ist nicht erlaubt: {html}"));
            }
            other => return Err(format!("Nicht unterstütztes Markdown: {other:?}")),
        }
        Ok(())
    }

    fn start(&mut self, tag: Tag<'_>) -> Result<(), String> {
        match tag {
            Tag::Paragraph => self.push("<p>"),
            Tag::Heading { level, .. } if self.heading.is_none() => {
                self.heading = Some(Heading {
                    level,
                    html: String::new(),
                    text: String::new(),
                });
            }
            Tag::List(None) => self.push("<ul>\n"),
            Tag::List(Some(1)) => self.push("<ol>\n"),
            Tag::Item => self.push("<li>"),
            Tag::Emphasis => self.push("<em>"),
            Tag::Strong => self.push("<strong>"),
            Tag::Link { dest_url, .. } if self.link.is_none() && self.heading.is_none() => {
                if !dest_url.starts_with("https://") {
                    return Err(format!("Nur https-Links sind erlaubt: {dest_url}"));
                }
                self.link = Some(super::publisher(&dest_url).unwrap_or("externe Seite"));
                self.push(r#"<a href=""#);
                escape(&dest_url, self.buffer());
                self.push(r#"" rel="noopener noreferrer">"#);
            }
            Tag::Table(alignments) if self.table.is_none() => {
                let html = format!(
                    r#"<div class="table-scroll" role="region" aria-labelledby="{}" tabindex="0">
<table>
"#,
                    self.section
                );
                self.push(&html);
                self.table = Some(Table {
                    alignments,
                    in_head: false,
                    cell: 0,
                });
            }
            Tag::TableHead => {
                self.push("<thead>\n<tr>");
                self.set_row(true)?;
            }
            Tag::TableRow => {
                self.push("<tr>");
                self.set_row(false)?;
            }
            Tag::TableCell => {
                let (tag, scope, numeric) =
                    self.table.as_ref().ok_or("Zelle ohne Tabelle.")?.cell();
                let class = if numeric {
                    r#" class="numeric amount""#
                } else {
                    ""
                };
                self.push(&format!("<{tag}{scope}{class}>"));
            }
            other => return Err(format!("Nicht unterstütztes Markdown: {other:?}")),
        }
        Ok(())
    }

    fn set_row(&mut self, in_head: bool) -> Result<(), String> {
        let table = self.table.as_mut().ok_or("Zeile ohne Tabelle.")?;
        table.in_head = in_head;
        table.cell = 0;
        Ok(())
    }

    fn end(&mut self, tag: TagEnd) -> Result<(), String> {
        match tag {
            TagEnd::Paragraph => self.push("</p>\n"),
            TagEnd::Heading(_) => self.end_heading()?,
            TagEnd::List(false) => self.push("</ul>\n"),
            TagEnd::List(true) => self.push("</ol>\n"),
            TagEnd::Item => self.push("</li>\n"),
            TagEnd::Emphasis => self.push("</em>"),
            TagEnd::Strong => self.push("</strong>"),
            TagEnd::Link => {
                let publisher = self.link.take().ok_or("Linkende ohne Link.")?;
                self.push(&format!(
                    r#"</a> <span class="muted">({publisher}, externer Link)</span>"#
                ));
            }
            TagEnd::Table => {
                self.table = None;
                self.push("</tbody>\n</table>\n</div>\n");
            }
            TagEnd::TableHead => self.push("</tr>\n</thead>\n<tbody>\n"),
            TagEnd::TableRow => self.push("</tr>\n"),
            TagEnd::TableCell => {
                let table = self.table.as_mut().ok_or("Zelle ohne Tabelle.")?;
                let (tag, _, _) = table.cell();
                table.cell += 1;
                self.push(&format!("</{tag}>"));
            }
            other => return Err(format!("Nicht unterstütztes Markdown: {other:?}")),
        }
        Ok(())
    }

    fn end_heading(&mut self) -> Result<(), String> {
        let heading = self
            .heading
            .take()
            .ok_or("Überschriftende ohne Überschrift.")?;
        let tag = match heading.level {
            // The page shows the title itself, as its h1.
            HeadingLevel::H1 if !self.seen_title && heading.text == self.title => {
                self.seen_title = true;
                return Ok(());
            }
            HeadingLevel::H2 => "h2",
            HeadingLevel::H3 => "h3",
            _ => {
                return Err(format!(
                    "Überschrift „{}“: nur der Titel als erste Überschrift, sonst ## und ###.",
                    heading.text
                ));
            }
        };
        let anchor = slug(&heading.text);
        if anchor.is_empty() || self.anchors.contains(&anchor) {
            return Err(format!(
                "Überschrift „{}“ gibt keinen eindeutigen Anker.",
                heading.text
            ));
        }
        self.out.push_str(&format!(
            "<h{level} id=\"{anchor}\">{html}</h{level}>\n",
            level = &tag[1..],
            html = heading.html
        ));
        self.section.clone_from(&anchor);
        self.anchors.push(anchor);
        Ok(())
    }
}

/// Writes the Markdown `body` of an article titled `title` as HTML.
fn to_html(body: &str, title: &str) -> Result<String, String> {
    let mut writer = Writer {
        title,
        out: String::new(),
        heading: None,
        seen_title: false,
        anchors: Vec::new(),
        section: "article-title".to_owned(),
        table: None,
        link: None,
    };
    for event in Parser::new_ext(body, Options::ENABLE_TABLES) {
        writer.event(event)?;
    }
    if !writer.seen_title {
        return Err("Der Text beginnt nicht mit dem Titel als Überschrift.".to_owned());
    }
    Ok(writer.out)
}

/// The link at the top of an article, back to where the reader came from.
struct Back {
    url: String,
    label: &'static str,
}

impl Back {
    fn to_index() -> Self {
        Self {
            url: INDEX_PATH.to_owned(),
            label: "Zurück zu Steuerwissen",
        }
    }
}

/// The case and back link for an article opened from `path`. Only the
/// overview of a case, a question of its interview and its calculation
/// are returned to, named by what they are.
fn back(path: &str) -> Option<(CaseId, Back)> {
    let rest = path.strip_prefix("/cases/")?;
    let (case, page) = match rest.split_once('/') {
        None => (rest, None),
        Some((_, "")) => return None,
        Some((case, page)) => (case, Some(page)),
    };
    let case = CaseId::parse(case)?;
    let label = match page {
        None => "Zurück zur Übersicht",
        Some("calculation") => "Zurück zur Berechnung",
        Some(page) => {
            let slug = page.strip_prefix("interview/")?;
            Question::ALL
                .into_iter()
                .any(|question| interview_text::text(question).slug == slug)
                .then_some("Zurück zur Frage")?
        }
    };
    let back = Back {
        url: path.to_owned(),
        label,
    };
    Some((case, back))
}

#[derive(Template)]
#[template(path = "knowledge.html")]
struct IndexPage {
    shell: Shell,
    articles: &'static [Article],
}

#[derive(Template)]
#[template(path = "article.html")]
struct ArticlePage {
    shell: Shell,
    article: &'static Article,
    back: Back,
}

#[derive(Deserialize)]
pub(super) struct ArticleQuery {
    back: Option<String>,
}

pub(super) async fn index(theme: Theme, uri: Uri) -> Response {
    let Ok(articles) = articles() else {
        return internal_error();
    };
    render(&IndexPage {
        shell: Shell::new(Nav::Knowledge, theme, &uri),
        articles,
    })
}

pub(super) async fn show(
    State(state): State<AppState>,
    theme: Theme,
    uri: Uri,
    Path(id): Path<String>,
    Query(query): Query<ArticleQuery>,
) -> Response {
    let Some(article) = article(&id) else {
        return not_found().await;
    };
    let mut shell = Shell::new(Nav::Knowledge, theme, &uri);
    let mut back_link = Back::to_index();
    // Opened from a page of a case: keep the case's context and return
    // there, if the case is one of the tenant's.
    if let Some((case, back)) = query.back.as_deref().and_then(back) {
        match persistence::cases::get(&state.pool, state.tenant, case).await {
            Ok(Some(case)) => {
                shell = shell.with_case(&case);
                // Changing the theme returns here with the way back.
                if let Some(path) = uri.path_and_query() {
                    path.as_str().clone_into(&mut shell.path);
                }
                back_link = back;
            }
            Ok(None) => {}
            Err(err) => return database_error(&err),
        }
    }
    render(&ArticlePage {
        shell,
        article,
        back: back_link,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASE: &str = "0193f1c2-7a4b-7c3d-8e5f-0123456789ab";

    #[test]
    fn every_article_can_be_shown() {
        let articles = articles().unwrap();
        assert_eq!(articles.len(), SOURCES.len());
        for article in articles {
            assert!(!article.body.is_empty(), "{}", article.id);
            assert!(!article.body.contains("<h1"), "{}", article.id);
        }
        let mut ids: Vec<_> = articles.iter().map(|a| a.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), articles.len(), "article ids repeat");
    }

    #[test]
    fn every_rule_names_an_article_that_exists() {
        for rules in crate::tax::eur::Rules::all() {
            for rule in [
                &rules.receipts_in_year,
                &rules.expenses_in_year,
                &rules.profit,
            ] {
                assert!(article(rule.article).is_some(), "{}", rule.article);
            }
        }
    }

    #[test]
    fn reads_the_front_matter() {
        let article = article("eur-gewinn").unwrap();
        assert_eq!(article.title, "Gewinn in der Einnahmenüberschussrechnung");
        assert_eq!(article.period, "2026");
        assert_eq!(article.review, Review::Unreviewed);
        assert!(article.summary.starts_with("Wie aus Einnahmen"));
    }

    #[test]
    fn sections_get_german_anchors() {
        assert_eq!(slug("Wann nicht"), "wann-nicht");
        assert_eq!(slug("Kurz erklärt"), "kurz-erklaert");
        assert_eq!(slug("Wann das so einfach gilt"), "wann-das-so-einfach-gilt");
        assert_eq!(slug("Größe & Maß?"), "groesse-mass");
        let body = &article("eur-gewinn").unwrap().body;
        assert!(body.contains(r#"<h2 id="wann-nicht">Wann nicht</h2>"#));
    }

    fn html(markdown: &str) -> Result<String, String> {
        to_html(&format!("# Titel\n\n{markdown}"), "Titel")
    }

    #[test]
    fn writes_the_allowed_subset() {
        let out = html("Ein *kurzer* **Text** mit `Code` & 1 < 2 > 0 \"so\".\n\n- eins\n- zwei\n\n1. erst\n2. dann\n").unwrap();
        assert_eq!(
            out,
            "<p>Ein <em>kurzer</em> <strong>Text</strong> mit <code>Code</code> &amp; 1 &lt; 2 &gt; 0 &quot;so&quot;.</p>\n\
             <ul>\n<li>eins</li>\n<li>zwei</li>\n</ul>\n\
             <ol>\n<li>erst</li>\n<li>dann</li>\n</ol>\n"
        );
    }

    #[test]
    fn tables_have_headers_and_aligned_amounts_without_styles() {
        let out = html("## Beispiel\n\n| Posten | Betrag |\n|---|---:|\n| Einnahmen | 10,00 € |\n")
            .unwrap();
        assert!(out.contains(
            r#"<div class="table-scroll" role="region" aria-labelledby="beispiel" tabindex="0">"#
        ));
        assert!(out.contains(
            r#"<th scope="col">Posten</th><th scope="col" class="numeric amount">Betrag</th>"#
        ));
        assert!(out.contains(
            r#"<tr><th scope="row">Einnahmen</th><td class="numeric amount">10,00 €</td></tr>"#
        ));
        assert!(!out.contains("style"));
    }

    #[test]
    fn links_leave_marked_and_without_referrer() {
        let out =
            html("[§ 4 EStG](https://www.gesetze-im-internet.de/estg/__4.html) gilt.").unwrap();
        assert_eq!(
            out,
            "<p><a href=\"https://www.gesetze-im-internet.de/estg/__4.html\" rel=\"noopener noreferrer\">§ 4 EStG</a> \
             <span class=\"muted\">(Gesetze im Internet, externer Link)</span> gilt.</p>\n"
        );
        let other = html("[Seite](https://example.org/a?b=\"c\")").unwrap();
        assert!(other.contains(r#"href="https://example.org/a?b=&quot;c&quot;""#));
        assert!(other.contains("(externe Seite, externer Link)"));
    }

    #[test]
    fn refuses_what_the_subset_lacks() {
        for markdown in [
            "<b>fett</b>",
            "Text <span>mit</span> HTML",
            "![Bild](https://example.org/a.png)",
            "[unsicher](http://example.org/)",
            "[relativ](andere.md)",
            "[Skript](javascript:alert(1))",
            "> Zitat",
            "```\ncode\n```",
            "---",
            "# Zweiter Titel",
            "#### Zu tief",
            "## Eins\n\n## Eins",
            "## [Link](https://example.org/) im Titel",
            "3. ab drei",
        ] {
            assert!(html(markdown).is_err(), "{markdown}");
        }
        assert!(to_html("Ohne Titel", "Titel").is_err());
    }

    #[test]
    fn returns_only_to_known_pages_of_a_case() {
        let question = format!("/cases/{CASE}/interview/mixed-use");
        let (case, back_link) = back(&question).unwrap();
        assert_eq!(case.to_string(), CASE);
        assert_eq!(back_link.url, question);
        assert_eq!(back_link.label, "Zurück zur Frage");
        let calculation = format!("/cases/{CASE}/calculation");
        assert_eq!(back(&calculation).unwrap().1.label, "Zurück zur Berechnung");
        let overview = format!("/cases/{CASE}");
        assert_eq!(back(&overview).unwrap().1.label, "Zurück zur Übersicht");
        for other in [
            "https://example.org/".to_owned(),
            "//example.org/cases/x/calculation".to_owned(),
            "/cases/kein-fall/calculation".to_owned(),
            format!("/cases/{CASE}/interview/unbekannt"),
            format!("/cases/{CASE}/entries"),
            format!("/cases/{CASE}/"),
            format!("/cases/{CASE}/calculation?x=1"),
        ] {
            assert!(back(&other).is_none(), "{other}");
        }
    }

    #[test]
    fn links_carry_the_way_back() {
        assert_eq!(
            url_from(
                "eur-gewinn",
                Some("wann-nicht"),
                &format!("/cases/{CASE}/interview/mixed-use")
            ),
            format!(
                "/knowledge/eur-gewinn?back=%2Fcases%2F{CASE}%2Finterview%2Fmixed-use#wann-nicht"
            )
        );
    }
}
