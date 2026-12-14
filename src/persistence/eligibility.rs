//! Answers to the eligibility interview.

use std::collections::BTreeMap;

use sqlx::PgPool;

use super::TenantId;
use super::cases::CaseId;
use crate::domain::eligibility::Question;
use crate::domain::fact::Fact;

/// The stored answers of one case. A question without an entry is missing.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Answers(BTreeMap<Question, Fact<bool>>);

impl Answers {
    pub fn get(&self, question: Question) -> Fact<bool> {
        self.0.get(&question).copied().unwrap_or(Fact::Missing)
    }
}

/// Whether an answer was saved.
#[derive(Debug, PartialEq, Eq)]
pub enum Saved {
    Yes,
    /// The stored answer is no longer the one the change was based on:
    /// someone changed it in the meantime, for example in another tab.
    /// Nothing was written.
    Conflict,
}

/// An answer that can be stored. Missing is the absence of an answer and
/// "not applicable" does not occur in this interview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    Unknown,
}

impl Answer {
    fn code(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Unknown => "unknown",
        }
    }

    fn fact(self) -> Fact<bool> {
        match self {
            Self::Yes => Fact::Known(true),
            Self::No => Fact::Known(false),
            Self::Unknown => Fact::Unknown,
        }
    }

    fn from_fact(fact: Fact<bool>) -> Option<Self> {
        match fact {
            Fact::Known(true) => Some(Self::Yes),
            Fact::Known(false) => Some(Self::No),
            Fact::Unknown => Some(Self::Unknown),
            Fact::Missing | Fact::NotApplicable => None,
        }
    }
}

/// All answers of a case. A case of another tenant has none.
pub async fn answers(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
) -> Result<Answers, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT question, answer FROM eligibility_answer WHERE tenant_id = $1 AND case_id = $2",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut answers = BTreeMap::new();
    for (question, answer) in rows {
        let question = Question::from_key(&question)
            .ok_or_else(|| invalid(format!("unknown question {question:?}")))?;
        let answer = match answer.as_str() {
            "yes" => Answer::Yes,
            "no" => Answer::No,
            "unknown" => Answer::Unknown,
            other => return Err(invalid(format!("unknown answer {other:?}"))),
        };
        answers.insert(question, answer.fact());
    }
    Ok(Answers(answers))
}

/// Stores `answer`, but only if the stored answer is still `based_on`, the
/// one the user saw when answering. The case must belong to the tenant.
pub async fn save(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    question: Question,
    based_on: Fact<bool>,
    answer: Answer,
) -> Result<Saved, sqlx::Error> {
    let previous = Answer::from_fact(based_on);
    let sql = if previous.is_none() {
        "INSERT INTO eligibility_answer (tenant_id, case_id, question, answer) \
         VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING"
    } else {
        "UPDATE eligibility_answer SET answer = $4 \
         WHERE tenant_id = $1 AND case_id = $2 AND question = $3 AND answer = $5"
    };
    let mut query = sqlx::query(sql)
        .bind(tenant.0)
        .bind(case.uuid())
        .bind(question.key())
        .bind(answer.code());
    if let Some(previous) = previous {
        query = query.bind(previous.code());
    }
    let mut tx = super::scoped(pool, tenant).await?;
    let written = query.execute(&mut *tx).await?.rows_affected();
    tx.commit().await?;
    Ok(if written == 1 {
        Saved::Yes
    } else {
        Saved::Conflict
    })
}

fn invalid(message: String) -> sqlx::Error {
    sqlx::Error::Decode(message.into())
}
