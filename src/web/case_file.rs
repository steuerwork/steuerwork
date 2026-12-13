//! The whole case as one JSON file: to keep, to hand to a tax adviser's
//! software or to read with another program.
//!
//! The format is documented in `docs/case-file.md`; a change to it that
//! older readers would misread counts up [`FORMAT_VERSION`]. The file holds
//! every version of every entry, so nothing that was ever recorded is lost
//! in it, and the engine's result with its rules and sources, or the
//! reasons there is none. Amounts are decimal strings, never JSON numbers,
//! so no reader takes them for floating point.

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use super::interview_text::text;
use super::{AppState, database_error, internal_error};
use crate::domain::eligibility::{self, Issue, Question};
use crate::domain::entry::EntryKind;
use crate::domain::fact::Fact;
use crate::domain::money::Eur;
use crate::domain::period::TaxYear;
use crate::persistence::cases::{Case, CaseId};
use crate::persistence::entries::{self, Current, History};
use crate::tax::eur::{Assumption, Blocker, Calculation, Outcome, Quantity, Sum};
use crate::tax::{Rule, Source};

pub(super) const FORMAT: &str = "steuerwork-case";
pub(super) const FORMAT_VERSION: u32 = 1;

pub(super) fn url(case: CaseId) -> String {
    format!("/cases/{case}/case.json")
}

pub(super) async fn download(State(state): State<AppState>, Path(case): Path<String>) -> Response {
    let (case, answers) = match super::interview::load(&state, &case).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let histories = match entries::histories(&state.pool, state.tenant, case.id).await {
        Ok(histories) => histories,
        Err(err) => return database_error(&err),
    };
    let current: Vec<Current> = histories.iter().filter_map(History::current).collect();
    let counted = super::entries::counted(&current);
    let eligibility = eligibility::check(case.tax_year, |q| answers.get(q));
    let outcome = super::calculation::outcome(case.tax_year, &eligibility, &counted);
    let code = super::summary::data_code(case.tax_year, &answers, &current);
    let Ok(mut body) = serde_json::to_string_pretty(&document(
        &case,
        |q| answers.get(q),
        &histories,
        &outcome,
        &code,
    )) else {
        return internal_error();
    };
    body.push('\n');
    let name = match case.tax_year {
        Some(year) => format!("steuerfall-{year}-{code}.json"),
        None => format!("steuerfall-{code}.json"),
    };
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "application/json".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        body,
    )
        .into_response()
}

#[derive(Serialize)]
struct Document<'a> {
    format: &'static str,
    format_version: u32,
    created_with: String,
    data_code: &'a str,
    case: CaseInfo<'a>,
    interview: Vec<AnswerInfo>,
    entries: Vec<EntryInfo>,
    result: ResultInfo,
}

#[derive(Serialize)]
struct CaseInfo<'a> {
    id: String,
    label: &'a str,
    tax_year: Option<u16>,
}

#[derive(Serialize)]
struct AnswerInfo {
    question: &'static str,
    title: &'static str,
    /// `yes`, `no`, `unknown` or `unanswered`.
    answer: &'static str,
}

#[derive(Serialize)]
struct EntryInfo {
    id: String,
    versions: Vec<VersionInfo>,
}

#[derive(Serialize)]
struct VersionInfo {
    version: i32,
    recorded_at: String,
    kind: &'static str,
    paid_on: String,
    amount: String,
    description: Option<String>,
    reference: Option<String>,
    cancelled: bool,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum ResultInfo {
    Calculated {
        tax_year: u16,
        receipts: SumInfo,
        expenses: SumInfo,
        profit: String,
        steps: Vec<StepInfo>,
        assumptions: Vec<&'static str>,
    },
    Blocked {
        reasons: Vec<ReasonInfo>,
    },
}

#[derive(Serialize)]
struct SumInfo {
    amount: String,
    count: usize,
}

#[derive(Serialize)]
struct StepInfo {
    quantity: &'static str,
    amount: String,
    rule: RuleInfo,
}

#[derive(Serialize)]
struct RuleInfo {
    id: &'static str,
    version: u32,
    citation: &'static str,
    source: SourceInfo,
}

#[derive(Serialize)]
struct SourceInfo {
    id: &'static str,
    title: &'static str,
    url: &'static str,
    retrieved: String,
    snapshot_sha256: &'static str,
}

#[derive(Serialize)]
struct ReasonInfo {
    reason: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    question: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tax_year: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<usize>,
}

fn document<'a>(
    case: &'a Case,
    answer: impl Fn(Question) -> Fact<bool>,
    histories: &[History],
    outcome: &Outcome,
    code: &'a str,
) -> Document<'a> {
    Document {
        format: FORMAT,
        format_version: FORMAT_VERSION,
        created_with: format!("SteuerWork {}", crate::VERSION),
        data_code: code,
        case: CaseInfo {
            id: case.id.to_string(),
            label: case.label.as_str(),
            tax_year: case.tax_year.map(TaxYear::get),
        },
        interview: Question::ALL
            .into_iter()
            .map(|question| AnswerInfo {
                question: question.key(),
                title: text(question).title,
                answer: match answer(question) {
                    Fact::Known(true) => "yes",
                    Fact::Known(false) => "no",
                    Fact::Unknown => "unknown",
                    // The interview has no „trifft nicht zu“.
                    Fact::Missing | Fact::NotApplicable => "unanswered",
                },
            })
            .collect(),
        entries: histories.iter().map(entry).collect(),
        result: result(outcome),
    }
}

fn entry(history: &History) -> EntryInfo {
    EntryInfo {
        id: history.id.to_string(),
        versions: history
            .versions
            .iter()
            .map(|recorded| {
                let entry = &recorded.version.entry;
                VersionInfo {
                    version: recorded.version.number,
                    recorded_at: recorded.recorded_at.to_string(),
                    kind: match entry.kind {
                        EntryKind::Receipt => "receipt",
                        EntryKind::Expense => "expense",
                    },
                    paid_on: entry.paid_on.to_string(),
                    amount: decimal(entry.amount.get()),
                    description: entry.description.as_ref().map(|d| d.as_str().to_owned()),
                    reference: entry.reference.as_ref().map(|r| r.as_str().to_owned()),
                    cancelled: recorded.version.cancelled,
                }
            })
            .collect(),
    }
}

fn result(outcome: &Outcome) -> ResultInfo {
    match outcome {
        Outcome::Calculated(calculation) => calculated(calculation),
        Outcome::Blocked(blockers) => ResultInfo::Blocked {
            reasons: blockers.iter().map(reason).collect(),
        },
    }
}

fn calculated(calculation: &Calculation) -> ResultInfo {
    let sum = |sum: Sum| SumInfo {
        amount: decimal(sum.amount),
        count: sum.count,
    };
    ResultInfo::Calculated {
        tax_year: calculation.year.get(),
        receipts: sum(calculation.receipts),
        expenses: sum(calculation.expenses),
        profit: decimal(calculation.profit),
        steps: calculation
            .trace
            .iter()
            .map(|step| StepInfo {
                quantity: match step.quantity {
                    Quantity::Receipts => "receipts",
                    Quantity::Expenses => "expenses",
                    Quantity::Profit => "profit",
                },
                amount: decimal(step.value),
                rule: rule(step.rule),
            })
            .collect(),
        assumptions: calculation
            .assumptions
            .iter()
            .map(|assumption| match assumption {
                Assumption::AllPaymentsEntered => "all_payments_entered",
                Assumption::OnlyBusinessPayments => "only_business_payments",
            })
            .collect(),
    }
}

fn rule(rule: &'static Rule) -> RuleInfo {
    let source: &'static Source = rule.source;
    RuleInfo {
        id: rule.id,
        version: rule.version,
        citation: rule.citation,
        source: SourceInfo {
            id: source.id,
            title: source.title,
            url: source.url,
            retrieved: source.retrieved.to_string(),
            snapshot_sha256: source.snapshot_sha256,
        },
    }
}

fn reason(blocker: &Blocker) -> ReasonInfo {
    let info = |reason| ReasonInfo {
        reason,
        question: None,
        tax_year: None,
        count: None,
    };
    match *blocker {
        Blocker::Interview(Issue::YearMissing) => info("year_missing"),
        Blocker::Interview(Issue::YearUnsupported(year)) => ReasonInfo {
            tax_year: Some(year.get()),
            ..info("year_unsupported")
        },
        Blocker::Interview(Issue::Unanswered(question)) => ReasonInfo {
            question: Some(question.key()),
            ..info("unanswered")
        },
        Blocker::Interview(Issue::Unresolved(question)) => ReasonInfo {
            question: Some(question.key()),
            ..info("unknown_answer")
        },
        Blocker::Interview(Issue::OutOfScope(question)) => ReasonInfo {
            question: Some(question.key()),
            ..info("out_of_scope")
        },
        Blocker::PaidInOtherYear { count } => ReasonInfo {
            count: Some(count),
            ..info("paid_in_other_year")
        },
        Blocker::TooLarge => info("too_large"),
    }
}

/// An amount as a decimal string with a point and two decimal places,
/// such as `-1234.50`.
fn decimal(amount: Eur) -> String {
    let sign = if amount.is_negative() { "-" } else { "" };
    let cents = amount.cents().unsigned_abs();
    format!("{sign}{}.{:02}", cents / 100, cents % 100)
}

#[cfg(test)]
mod tests {
    use jiff::civil::Date;
    use serde_json::json;

    use super::*;
    use crate::domain::case::CaseLabel;
    use crate::domain::eligibility::Eligibility;
    use crate::domain::entry::{Description, Entry, PaymentAmount, Reference};
    use crate::persistence::entries::{EntryId, Recorded, Version};
    use crate::tax::eur::{self, Rules};

    fn case() -> Case {
        Case {
            id: CaseId::parse("01900000-0000-7000-8000-00000000000c").unwrap(),
            label: CaseLabel::parse("Beispielfall").unwrap(),
            tax_year: Some(TaxYear::new(2026).unwrap()),
        }
    }

    fn version(
        number: i32,
        at: &str,
        kind: EntryKind,
        paid_on: Date,
        cents: i64,
        description: Option<&str>,
        cancelled: bool,
    ) -> Recorded {
        Recorded {
            version: Version {
                number,
                entry: Entry {
                    reference: None,
                    kind,
                    paid_on,
                    amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
                    description: description.map(|text| Description::parse(text).unwrap()),
                },
                cancelled,
            },
            recorded_at: at.parse().unwrap(),
        }
    }

    fn history(id: &str, versions: Vec<Recorded>) -> History {
        History {
            id: EntryId::parse(id).unwrap(),
            versions,
        }
    }

    fn value(document: &Document<'_>) -> serde_json::Value {
        serde_json::to_value(document).unwrap()
    }

    /// A supported case with a corrected receipt, an expense with a
    /// document number and a cancelled expense. The sums below are
    /// worked out by hand: 1,200.50 − 300.25 = 900.25.
    #[test]
    fn a_calculated_case_holds_every_version_and_the_result() {
        let mut expense = version(
            1,
            "2026-03-02T08:00:00Z",
            EntryKind::Expense,
            Date::new(2026, 3, 1).unwrap(),
            30_025,
            Some("Bürobedarf"),
            false,
        );
        expense.version.entry.reference = Reference::parse_optional("RE-7").unwrap();
        let histories = [
            history(
                "01900000-0000-7000-8000-000000000001",
                vec![
                    version(
                        1,
                        "2026-02-01T10:00:00Z",
                        EntryKind::Receipt,
                        Date::new(2026, 1, 31).unwrap(),
                        100_000,
                        Some("Honorar"),
                        false,
                    ),
                    version(
                        2,
                        "2026-02-03T11:30:00.5Z",
                        EntryKind::Receipt,
                        Date::new(2026, 1, 31).unwrap(),
                        120_050,
                        Some("Honorar"),
                        false,
                    ),
                ],
            ),
            history("01900000-0000-7000-8000-000000000002", vec![expense]),
            history(
                "01900000-0000-7000-8000-000000000003",
                vec![
                    version(
                        1,
                        "2026-04-01T09:00:00Z",
                        EntryKind::Expense,
                        Date::new(2026, 4, 1).unwrap(),
                        5_000,
                        None,
                        false,
                    ),
                    version(
                        2,
                        "2026-04-02T09:00:00Z",
                        EntryKind::Expense,
                        Date::new(2026, 4, 1).unwrap(),
                        5_000,
                        None,
                        true,
                    ),
                ],
            ),
        ];
        let current: Vec<Current> = histories.iter().filter_map(History::current).collect();
        let counted = super::super::entries::counted(&current);
        let rules = Rules::for_year(TaxYear::new(2026).unwrap()).unwrap();
        let outcome = eur::calculate(rules, &Eligibility { issues: Vec::new() }, &counted);
        let case = case();
        let supported = |q: Question| Fact::Known(q.supported_answer());
        let document = document(&case, supported, &histories, &outcome, "0A1B2C3D");
        let source_11 = json!({
            "id": "de.estg.11",
            "title": "§ 11 EStG",
            "url": "https://www.gesetze-im-internet.de/estg/__11.html",
            "retrieved": "2026-12-03",
            "snapshot_sha256": "2a8f902ba7576cebfd15f6a6c60231a3281e3482cc7bf062e4486bb0041a7f6c",
        });
        assert_eq!(
            value(&document),
            json!({
                "format": "steuerwork-case",
                "format_version": 1,
                "created_with": format!("SteuerWork {}", crate::VERSION),
                "data_code": "0A1B2C3D",
                "case": {
                    "id": "01900000-0000-7000-8000-00000000000c",
                    "label": "Beispielfall",
                    "tax_year": 2026,
                },
                "interview": [
                    {"question": "sole_proprietor", "title": "Tätigkeit einer einzelnen Person", "answer": "yes"},
                    {"question": "resident_all_year", "title": "Wohnsitz in Deutschland", "answer": "yes"},
                    {"question": "freelance", "title": "Freiberufliche Tätigkeit", "answer": "yes"},
                    {"question": "single_activity", "title": "Einzige selbständige Tätigkeit", "answer": "yes"},
                    {"question": "established_all_year", "title": "Tätigkeit im ganzen Jahr", "answer": "yes"},
                    {"question": "cash_basis_accounting", "title": "Einnahmenüberschussrechnung", "answer": "yes"},
                    {"question": "small_business_all_year", "title": "Kleinunternehmerregelung", "answer": "yes"},
                    {"question": "vat_despite_small_business", "title": "Umsatzsteuer trotz Kleinunternehmerregelung", "answer": "no"},
                    {"question": "foreign_transactions", "title": "Ausland und fremde Währungen", "answer": "no"},
                    {"question": "non_cash_receipts", "title": "Einnahmen ohne Geld", "answer": "no"},
                    {"question": "pass_through_items", "title": "Geld für andere", "answer": "no"},
                    {"question": "long_lived_assets", "title": "Gegenstände für mehrere Jahre", "answer": "no"},
                    {"question": "mixed_use", "title": "Private Mitnutzung", "answer": "no"},
                    {"question": "special_expenses", "title": "Ausgaben mit besonderen Regeln", "answer": "no"},
                    {"question": "loans", "title": "Darlehen und Kredite", "answer": "no"},
                    {"question": "year_boundary_payments", "title": "Zahlungen um den Jahreswechsel", "answer": "no"},
                ],
                "entries": [
                    {
                        "id": "01900000-0000-7000-8000-000000000001",
                        "versions": [
                            {"version": 1, "recorded_at": "2026-02-01T10:00:00Z", "kind": "receipt", "paid_on": "2026-01-31", "amount": "1000.00", "description": "Honorar", "reference": null, "cancelled": false},
                            {"version": 2, "recorded_at": "2026-02-03T11:30:00.5Z", "kind": "receipt", "paid_on": "2026-01-31", "amount": "1200.50", "description": "Honorar", "reference": null, "cancelled": false},
                        ],
                    },
                    {
                        "id": "01900000-0000-7000-8000-000000000002",
                        "versions": [
                            {"version": 1, "recorded_at": "2026-03-02T08:00:00Z", "kind": "expense", "paid_on": "2026-03-01", "amount": "300.25", "description": "Bürobedarf", "reference": "RE-7", "cancelled": false},
                        ],
                    },
                    {
                        "id": "01900000-0000-7000-8000-000000000003",
                        "versions": [
                            {"version": 1, "recorded_at": "2026-04-01T09:00:00Z", "kind": "expense", "paid_on": "2026-04-01", "amount": "50.00", "description": null, "reference": null, "cancelled": false},
                            {"version": 2, "recorded_at": "2026-04-02T09:00:00Z", "kind": "expense", "paid_on": "2026-04-01", "amount": "50.00", "description": null, "reference": null, "cancelled": true},
                        ],
                    },
                ],
                "result": {
                    "status": "calculated",
                    "tax_year": 2026,
                    "receipts": {"amount": "1200.50", "count": 1},
                    "expenses": {"amount": "300.25", "count": 1},
                    "profit": "900.25",
                    "steps": [
                        {"quantity": "receipts", "amount": "1200.50", "rule": {"id": "eur.receipts-in-year", "version": 1, "citation": "§ 11 Abs. 1 Satz 1 EStG", "source": source_11}},
                        {"quantity": "expenses", "amount": "300.25", "rule": {"id": "eur.expenses-in-year", "version": 1, "citation": "§ 11 Abs. 2 Satz 1 EStG", "source": source_11}},
                        {"quantity": "profit", "amount": "900.25", "rule": {"id": "eur.profit", "version": 1, "citation": "§ 4 Abs. 3 Satz 1 EStG", "source": {
                            "id": "de.estg.4",
                            "title": "§ 4 EStG",
                            "url": "https://www.gesetze-im-internet.de/estg/__4.html",
                            "retrieved": "2026-12-03",
                            "snapshot_sha256": "ded1ea200fc1729d1c7ab915339526e8e503c8c8fe1d3c1c8c2baf343e2e732a",
                        }}},
                    ],
                    "assumptions": ["all_payments_entered", "only_business_payments"],
                },
            })
        );
    }

    /// Each reason names its question, year or count; answers keep
    /// „weiß nicht“ and „not answered“ apart.
    #[test]
    fn a_blocked_case_names_each_reason() {
        let case = case();
        let answer = |q: Question| match q {
            Question::SoleProprietor => Fact::Unknown,
            Question::Loans => Fact::Known(true),
            _ => Fact::Missing,
        };
        let outcome = Outcome::Blocked(vec![
            Blocker::Interview(Issue::Unresolved(Question::SoleProprietor)),
            Blocker::Interview(Issue::Unanswered(Question::Freelance)),
            Blocker::Interview(Issue::OutOfScope(Question::Loans)),
            Blocker::Interview(Issue::YearUnsupported(TaxYear::new(2025).unwrap())),
            Blocker::Interview(Issue::YearMissing),
            Blocker::PaidInOtherYear { count: 2 },
            Blocker::TooLarge,
        ]);
        let value = value(&document(&case, answer, &[], &outcome, "0A1B2C3D"));
        assert_eq!(value["interview"][0]["answer"], "unknown");
        assert_eq!(value["interview"][1]["answer"], "unanswered");
        assert_eq!(value["interview"][14]["answer"], "yes");
        assert_eq!(value["entries"], json!([]));
        assert_eq!(
            value["result"],
            json!({
                "status": "blocked",
                "reasons": [
                    {"reason": "unknown_answer", "question": "sole_proprietor"},
                    {"reason": "unanswered", "question": "freelance"},
                    {"reason": "out_of_scope", "question": "loans"},
                    {"reason": "year_unsupported", "tax_year": 2025},
                    {"reason": "year_missing"},
                    {"reason": "paid_in_other_year", "count": 2},
                    {"reason": "too_large"},
                ],
            })
        );
    }

    #[test]
    fn amounts_are_exact_decimal_strings() {
        for (cents, text) in [
            (0, "0.00"),
            (5, "0.05"),
            (-5, "-0.05"),
            (123_456_789, "1234567.89"),
            (-100, "-1.00"),
            (i64::MIN, "-92233720368547758.08"),
        ] {
            assert_eq!(decimal(Eur::from_cents(cents)), text, "{cents}");
        }
    }
}
