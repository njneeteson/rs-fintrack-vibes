//! Internal transfers: the two halves of money moved between your own accounts.
//!
//! Money that leaves one account and arrives in another shows up twice: once
//! negative, once positive, in different accounts. Both halves carry a
//! Transfer-kind category, which keeps them out of income and spending, and a
//! [`TransferLink`] records that they belong together, so the pair sums to zero.
//! Every transfer is expected to have its other half: [`review`] sorts them
//! into linked pairs, suggested pairs and those still missing a partner.

use crate::model::{CategoryKind, CategoryTree, Transaction};
use std::collections::{HashMap, HashSet};

/// Suggest a pair only when its halves are at most this many days apart.
pub const SUGGEST_DAYS: i64 = 5;
/// Offer a transaction as a possible partner when it is at most this many days away.
pub const CANDIDATE_DAYS: i64 = 31;

/// Two transactions recorded as the halves of one transfer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TransferLink {
    /// The negative half: money leaving an account.
    pub out_id: i64,
    /// The positive half: money arriving in another.
    pub in_id: i64,
}

impl TransferLink {
    /// The id of `id`'s partner, if `id` is one of this link's halves.
    pub fn other_half(&self, id: i64) -> Option<i64> {
        if id == self.out_id {
            Some(self.in_id)
        } else if id == self.in_id {
            Some(self.out_id)
        } else {
            None
        }
    }
}

/// A transfer's two halves.
#[derive(Clone, Copy, Debug)]
pub struct Pair<'a> {
    pub out: &'a Transaction,
    pub into: &'a Transaction,
}

impl<'a> Pair<'a> {
    /// The pair of two halves in either order.
    pub fn new(a: &'a Transaction, b: &'a Transaction) -> Self {
        if a.amount.is_negative() {
            Self { out: a, into: b }
        } else {
            Self { out: b, into: a }
        }
    }

    pub fn link(&self) -> TransferLink {
        TransferLink {
            out_id: self.out.id,
            in_id: self.into.id,
        }
    }

    /// Days between the two halves.
    pub fn days_apart(&self) -> i64 {
        days_apart(self.out, self.into)
    }

    fn latest(&self) -> chrono::NaiveDate {
        self.out.date.max(self.into.date)
    }
}

/// Every transfer, sorted by what still needs doing. Lists are newest first.
#[derive(Debug, Default)]
pub struct TransferReview<'a> {
    pub linked: Vec<Pair<'a>>,
    /// Linked pairs where a half no longer has a Transfer category, so the pair
    /// no longer cancels out in the reports.
    pub broken: Vec<Pair<'a>>,
    /// Unlinked transfers with exactly-opposite partners close by.
    pub suggested: Vec<Pair<'a>>,
    /// Transfers with no link and no suggested partner.
    pub unmatched: Vec<&'a Transaction>,
}

impl TransferReview<'_> {
    /// How many items need the user's attention.
    pub fn to_check(&self) -> usize {
        self.broken.len() + self.suggested.len() + self.unmatched.len()
    }
}

pub fn is_transfer(t: &Transaction, cats: &CategoryTree) -> bool {
    t.category_id().and_then(|c| cats.kind(c)) == Some(CategoryKind::Transfer)
}

/// Whether `a` and `b` could be the two halves of one transfer: equal and
/// opposite, non-zero amounts in different accounts.
pub fn are_halves(a: &Transaction, b: &Transaction) -> bool {
    a.account_id != b.account_id && a.amount.cents() != 0 && a.amount == -b.amount
}

fn days_apart(a: &Transaction, b: &Transaction) -> i64 {
    (a.date - b.date).num_days().abs()
}

/// Finds partners for transfers that aren't linked yet.
pub struct Matcher<'a> {
    cats: &'a CategoryTree,
    linked: HashSet<i64>,
    by_cents: HashMap<i64, Vec<&'a Transaction>>,
}

impl<'a> Matcher<'a> {
    pub fn new(txns: &'a [Transaction], cats: &'a CategoryTree, links: &[TransferLink]) -> Self {
        let linked: HashSet<i64> = links.iter().flat_map(|l| [l.out_id, l.in_id]).collect();
        let mut by_cents: HashMap<i64, Vec<&Transaction>> = HashMap::new();
        for t in txns.iter().filter(|t| !linked.contains(&t.id)) {
            by_cents.entry(t.amount.cents()).or_default().push(t);
        }
        Self {
            cats,
            linked,
            by_cents,
        }
    }

    pub fn is_linked(&self, id: i64) -> bool {
        self.linked.contains(&id)
    }

    /// Unlinked transactions that could be `t`'s other half within `max_days`,
    /// closest first. Any category is allowed: linking makes both halves transfers.
    pub fn partners(&self, t: &Transaction, max_days: i64) -> Vec<&'a Transaction> {
        let mut v: Vec<&Transaction> = self
            .by_cents
            .get(&-t.amount.cents())
            .into_iter()
            .flatten()
            .copied()
            .filter(|u| are_halves(t, u) && days_apart(t, u) <= max_days)
            .collect();
        v.sort_by_key(|u| (days_apart(t, u), u.id));
        v
    }

    /// Close partners worth suggesting: transfers, or not categorized yet.
    fn suggestable(&self, t: &Transaction) -> impl Iterator<Item = &'a Transaction> {
        self.partners(t, SUGGEST_DAYS)
            .into_iter()
            .filter(|u| u.is_uncategorized() || is_transfer(u, self.cats))
    }
}

/// Sort every transfer in `txns` into linked, broken, suggested and unmatched.
pub fn review<'a>(
    txns: &'a [Transaction],
    cats: &'a CategoryTree,
    links: &[TransferLink],
) -> TransferReview<'a> {
    let by_id: HashMap<i64, &Transaction> = txns.iter().map(|t| (t.id, t)).collect();
    let mut r = TransferReview::default();
    for l in links {
        let (Some(out), Some(into)) = (by_id.get(&l.out_id), by_id.get(&l.in_id)) else {
            continue;
        };
        let pair = Pair { out, into };
        if is_transfer(out, cats) && is_transfer(into, cats) {
            r.linked.push(pair);
        } else {
            r.broken.push(pair);
        }
    }

    let matcher = Matcher::new(txns, cats, links);
    let open: Vec<&Transaction> = txns
        .iter()
        .filter(|t| t.amount.cents() != 0 && is_transfer(t, cats) && !matcher.is_linked(t.id))
        .collect();
    // Every possible close pair, best first; each transaction joins at most one.
    let mut options: Vec<Pair> = open
        .iter()
        .flat_map(|t| matcher.suggestable(t).map(|u| Pair::new(t, u)))
        .collect();
    options.sort_by_key(|p| (p.days_apart(), p.out.id, p.into.id));
    let mut taken: HashSet<i64> = HashSet::new();
    for p in options {
        if !taken.contains(&p.out.id) && !taken.contains(&p.into.id) {
            taken.extend([p.out.id, p.into.id]);
            r.suggested.push(p);
        }
    }
    r.unmatched = open
        .into_iter()
        .filter(|t| !taken.contains(&t.id))
        .collect();

    for list in [&mut r.linked, &mut r.broken, &mut r.suggested] {
        list.sort_by_key(|p| std::cmp::Reverse(p.latest()));
    }
    r.unmatched.sort_by_key(|t| std::cmp::Reverse(t.date));
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analytics::aggregate::tests::txn;
    use crate::model::category::tests::sample_tree;

    const CHQ: i64 = 1;
    const CARD: i64 = 2;

    fn cats() -> (CategoryTree, i64, i64) {
        let cats = sample_tree();
        let transfer = cats
            .ordered()
            .into_iter()
            .find(|c| c.kind == CategoryKind::Transfer)
            .unwrap()
            .id;
        let expense = cats
            .ordered()
            .into_iter()
            .find(|c| c.kind == CategoryKind::Expense)
            .unwrap()
            .id;
        (cats, transfer, expense)
    }

    fn t(id: i64, account: i64, day: u32, dollars: f64, cat: Option<i64>) -> Transaction {
        let cents = (dollars * 100.0).round() as i64;
        Transaction {
            account_id: account,
            ..txn(id, (2026, 3, day), cents, cat)
        }
    }

    #[test]
    fn suggests_the_closest_opposite_amount_in_another_account() {
        let (cats, xfer, _) = cats();
        let txns = vec![
            t(1, CHQ, 20, -500.0, Some(xfer)),
            t(2, CARD, 21, 500.0, Some(xfer)),
            t(3, CARD, 24, 500.0, None),
            t(4, CHQ, 21, 500.0, Some(xfer)), // same account as 1: never a partner
        ];
        let r = review(&txns, &cats, &[]);
        assert_eq!(r.suggested.len(), 1);
        assert_eq!(
            r.suggested[0].link(),
            TransferLink {
                out_id: 1,
                in_id: 2
            }
        );
        assert_eq!(r.unmatched.iter().map(|t| t.id).collect::<Vec<_>>(), [4]);
        assert_eq!(r.to_check(), 2);
    }

    #[test]
    fn suggests_an_uncategorized_partner_but_not_a_distant_or_spending_one() {
        let (cats, xfer, spend) = cats();
        let txns = vec![
            t(1, CHQ, 1, -80.0, Some(xfer)),
            t(2, CARD, 3, 80.0, None),
            t(3, CHQ, 1, -60.0, Some(xfer)),
            t(4, CARD, 2, 60.0, Some(spend)),
            t(5, CHQ, 1, -40.0, Some(xfer)),
            t(6, CARD, 20, 40.0, None),
        ];
        let r = review(&txns, &cats, &[]);
        let suggested: Vec<TransferLink> = r.suggested.iter().map(Pair::link).collect();
        assert_eq!(
            suggested,
            [TransferLink {
                out_id: 1,
                in_id: 2
            }]
        );
        let mut unmatched: Vec<i64> = r.unmatched.iter().map(|t| t.id).collect();
        unmatched.sort_unstable();
        assert_eq!(unmatched, [3, 5]);
        // Linking by hand may still pick the spending one or the distant one.
        let m = Matcher::new(&txns, &cats, &[]);
        assert_eq!(m.partners(&txns[2], CANDIDATE_DAYS)[0].id, 4);
        assert_eq!(m.partners(&txns[4], CANDIDATE_DAYS)[0].id, 6);
        assert!(m.partners(&txns[4], SUGGEST_DAYS).is_empty());
    }

    #[test]
    fn each_transaction_joins_one_pair() {
        let (cats, xfer, _) = cats();
        // Two equal payments a day apart: each gets its own partner.
        let txns = vec![
            t(1, CHQ, 10, -100.0, Some(xfer)),
            t(2, CHQ, 11, -100.0, Some(xfer)),
            t(3, CARD, 10, 100.0, Some(xfer)),
            t(4, CARD, 11, 100.0, Some(xfer)),
        ];
        let r = review(&txns, &cats, &[]);
        let mut got: Vec<(i64, i64)> = r.suggested.iter().map(|p| (p.out.id, p.into.id)).collect();
        got.sort_unstable();
        assert_eq!(got, [(1, 3), (2, 4)]);
        assert!(r.unmatched.is_empty());
    }

    #[test]
    fn linked_pairs_are_settled_unless_a_half_lost_its_transfer_category() {
        let (cats, xfer, spend) = cats();
        let txns = vec![
            t(1, CHQ, 5, -250.0, Some(xfer)),
            t(2, CARD, 6, 250.0, Some(xfer)),
            t(3, CHQ, 7, -75.0, Some(xfer)),
            t(4, CARD, 7, 75.0, Some(spend)),
        ];
        let links = [
            TransferLink {
                out_id: 1,
                in_id: 2,
            },
            TransferLink {
                out_id: 3,
                in_id: 4,
            },
        ];
        let r = review(&txns, &cats, &links);
        assert_eq!(r.linked.len(), 1);
        assert_eq!(r.broken.len(), 1);
        assert_eq!(r.broken[0].link(), links[1]);
        assert!(r.suggested.is_empty() && r.unmatched.is_empty());
        assert_eq!(r.to_check(), 1);
    }

    #[test]
    fn zero_amounts_and_non_transfers_are_ignored() {
        let (cats, xfer, spend) = cats();
        let txns = vec![
            t(1, CHQ, 5, 0.0, Some(xfer)),
            t(2, CHQ, 5, -20.0, Some(spend)),
        ];
        let r = review(&txns, &cats, &[]);
        assert_eq!(r.to_check(), 0);
        assert!(r.linked.is_empty());
    }
}
