//! A mortgage's place in net worth: the property's value less what is still owed.

use super::{Schedule, build_schedule, progress_at, scenario_for};
use crate::db::Database;
use crate::model::{Money, Mortgage, Prepayment, RateChange};
use chrono::NaiveDate;

/// A mortgage with its schedule (rate changes and enabled prepayments applied).
pub struct Holding {
    pub mortgage: Mortgage,
    schedule: Schedule,
}

impl Holding {
    pub fn new(mortgage: Mortgage, prepayments: &[Prepayment], rates: &[RateChange]) -> Self {
        let schedule = build_schedule(&mortgage, &scenario_for(rates, prepayments, Money::ZERO));
        Self { mortgage, schedule }
    }

    /// Balance owed after the payments due by `date`; zero before the funds
    /// were advanced. Planned prepayments count only once their date has passed.
    pub fn balance_on(&self, date: NaiveDate) -> Money {
        if date < self.mortgage.start_date {
            Money::ZERO
        } else {
            progress_at(&self.mortgage, &self.schedule, date).balance
        }
    }

    /// What the mortgage adds to net worth on `date`: the property value less
    /// the balance, or just the (negative) debt when no value is set. Zero
    /// before the mortgage began.
    pub fn equity_on(&self, date: NaiveDate) -> Money {
        if date < self.mortgage.start_date {
            return Money::ZERO;
        }
        self.mortgage.property_value.unwrap_or(Money::ZERO) - self.balance_on(date)
    }
}

/// Every mortgage in `db`, ready for net worth.
pub fn holdings(db: &Database) -> anyhow::Result<Vec<Holding>> {
    db.mortgages()?
        .into_iter()
        .map(|m| {
            let prepayments = db.prepayments(m.id)?;
            let rates = db.rate_changes(m.id)?;
            Ok(Holding::new(m, &prepayments, &rates))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn holding(value: Option<f64>) -> Holding {
        let m = Mortgage {
            principal: Money::from_dollars(400_000.0),
            start_date: date(2024, 1, 1),
            property_value: value.map(Money::from_dollars),
            ..Default::default()
        };
        Holding::new(m, &[], &[])
    }

    #[test]
    fn equity_is_value_less_balance_from_the_start_date() {
        let h = holding(Some(600_000.0));
        assert_eq!(h.equity_on(date(2023, 12, 31)), Money::ZERO);
        assert_eq!(
            h.balance_on(date(2024, 1, 1)),
            Money::from_dollars(400_000.0)
        );
        assert_eq!(
            h.equity_on(date(2024, 1, 1)),
            Money::from_dollars(200_000.0)
        );
        let later = date(2026, 1, 1);
        assert!(h.balance_on(later) < Money::from_dollars(400_000.0));
        assert_eq!(
            h.equity_on(later),
            Money::from_dollars(600_000.0) - h.balance_on(later)
        );
    }

    #[test]
    fn without_a_value_only_the_debt_counts() {
        let h = holding(None);
        let d = date(2025, 6, 1);
        assert_eq!(h.equity_on(d), -h.balance_on(d));
    }

    #[test]
    fn prepayments_lower_the_balance_only_after_their_date() {
        let m = holding(None).mortgage;
        let pre = Prepayment {
            id: 0,
            mortgage_id: 0,
            date: date(2025, 3, 15),
            amount: Money::from_dollars(10_000.0),
            note: String::new(),
            enabled: true,
        };
        let with = Holding::new(m.clone(), &[pre], &[]);
        let without = Holding::new(m, &[], &[]);
        let before = date(2025, 3, 1);
        assert_eq!(with.balance_on(before), without.balance_on(before));
        let after = date(2025, 4, 1);
        assert!(with.balance_on(after) + Money::from_dollars(9_000.0) < without.balance_on(after));
    }
}
