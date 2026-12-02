//! The state of a fact.
//!
//! A fact the user has not given yet, one they do not know, one that does
//! not apply to them and one whose value is zero are four different
//! answers. Tax functions must never turn the first three into a value,
//! least of all into zero: a missing amount blocks a result instead of
//! shrinking it.

/// One fact about a case, together with how far it is established.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fact<T> {
    /// Not answered yet.
    Missing,
    /// Answered with "weiß nicht".
    Unknown,
    /// Answered with "trifft nicht zu".
    NotApplicable,
    /// Answered with a value, which may well be zero or "no".
    Known(T),
}

/// Why a fact that a rule needs has no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FactGap {
    Missing,
    Unknown,
    NotApplicable,
}

impl<T> Fact<T> {
    /// The value, if one is known.
    pub fn known(&self) -> Option<&T> {
        match self {
            Self::Known(value) => Some(value),
            _ => None,
        }
    }

    /// The value, or the reason there is none. A rule that cannot proceed
    /// without the fact turns the gap into an issue for the user.
    pub fn require(self) -> Result<T, FactGap> {
        match self {
            Self::Missing => Err(FactGap::Missing),
            Self::Unknown => Err(FactGap::Unknown),
            Self::NotApplicable => Err(FactGap::NotApplicable),
            Self::Known(value) => Ok(value),
        }
    }

    /// Whether the user has given any answer, including "weiß nicht".
    pub fn is_answered(&self) -> bool {
        !matches!(self, Self::Missing)
    }
}

/// A fact nobody has answered yet is missing, whatever its type's own
/// default would be.
impl<T> Default for Fact<T> {
    fn default() -> Self {
        Self::Missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::money::Eur;

    #[test]
    fn zero_is_known_and_differs_from_every_gap() {
        let zero = Fact::Known(Eur::ZERO);
        assert_eq!(zero.require(), Ok(Eur::ZERO));
        assert_eq!(zero.known(), Some(&Eur::ZERO));
        for gap in [Fact::Missing, Fact::Unknown, Fact::NotApplicable] {
            assert_ne!(gap, zero);
            assert_eq!(gap.known(), None);
        }
    }

    #[test]
    fn gaps_are_reported_distinctly() {
        assert_eq!(Fact::<Eur>::Missing.require(), Err(FactGap::Missing));
        assert_eq!(Fact::<Eur>::Unknown.require(), Err(FactGap::Unknown));
        assert_eq!(
            Fact::<Eur>::NotApplicable.require(),
            Err(FactGap::NotApplicable)
        );
    }

    #[test]
    fn a_false_flag_is_known() {
        assert_eq!(Fact::Known(false).require(), Ok(false));
        assert_eq!(Fact::<bool>::Unknown.require(), Err(FactGap::Unknown));
    }

    #[test]
    fn defaults_to_missing_not_to_the_value_default() {
        assert_eq!(Fact::<Eur>::default(), Fact::Missing);
        assert_eq!(Fact::<bool>::default(), Fact::Missing);
    }

    #[test]
    fn only_missing_counts_as_unanswered() {
        assert!(!Fact::<bool>::Missing.is_answered());
        assert!(Fact::<bool>::Unknown.is_answered());
        assert!(Fact::<bool>::NotApplicable.is_answered());
        assert!(Fact::Known(false).is_answered());
    }
}
