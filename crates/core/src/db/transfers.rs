use super::Database;
use crate::model::{CategoryTree, Transaction};
use crate::transfers::{Pair, TransferLink, are_halves, is_transfer};
use anyhow::{bail, ensure};
use rusqlite::params;
use std::collections::HashSet;

impl Database {
    pub fn transfer_links(&self) -> anyhow::Result<Vec<TransferLink>> {
        self.query_all("SELECT out_id, in_id FROM transfer_links", [], |r| {
            Ok(TransferLink {
                out_id: r.get(0)?,
                in_id: r.get(1)?,
            })
        })
    }

    /// Record each `(a, b)` as the two halves of one transfer, in either order.
    ///
    /// The halves must be equal and opposite amounts in different accounts,
    /// neither already linked, and at least one categorized as a transfer. The
    /// other half gets the same category, so the pair stays out of the reports.
    /// Nothing is saved unless every pair is valid. Returns the number linked.
    pub fn link_transfers(&self, pairs: &[(i64, i64)]) -> anyhow::Result<usize> {
        let txns = self.transactions()?;
        let cats = CategoryTree::new(self.categories()?);
        let find = |id: i64| -> anyhow::Result<&Transaction> {
            match txns.iter().find(|t| t.id == id) {
                Some(t) => Ok(t),
                None => bail!("Transaction {id} no longer exists."),
            }
        };
        let mut taken: HashSet<i64> = self
            .transfer_links()?
            .iter()
            .flat_map(|l| [l.out_id, l.in_id])
            .collect();
        let tx = self.conn.unchecked_transaction()?;
        for &(a, b) in pairs {
            let pair = Pair::new(find(a)?, find(b)?);
            ensure!(
                are_halves(pair.out, pair.into),
                "A transfer's halves must be equal and opposite amounts in different accounts."
            );
            ensure!(
                taken.insert(pair.out.id) && taken.insert(pair.into.id),
                "One of these transactions is already part of a transfer."
            );
            let category = [pair.out, pair.into]
                .into_iter()
                .find(|t| is_transfer(t, &cats))
                .and_then(Transaction::category_id);
            let Some(category) = category else {
                bail!("Neither transaction is categorized as a transfer.");
            };
            for half in [pair.out, pair.into] {
                if !is_transfer(half, &cats) {
                    tx.execute(
                        "UPDATE transactions SET manual_category_id=?1 WHERE id=?2",
                        params![category, half.id],
                    )?;
                }
            }
            tx.execute(
                "INSERT INTO transfer_links (out_id, in_id) VALUES (?1, ?2)",
                params![pair.out.id, pair.into.id],
            )?;
        }
        tx.commit()?;
        Ok(pairs.len())
    }

    /// Remove the link holding transaction `id`, if any. Both halves keep their categories.
    pub fn unlink_transfer(&self, id: i64) -> anyhow::Result<()> {
        self.conn.execute(
            "DELETE FROM transfer_links WHERE out_id=?1 OR in_id=?1",
            [id],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::db::tests::temp_db;
    use crate::model::{Account, CategoryTree, Money, Transaction};
    use crate::transfers::{TransferLink, is_transfer};
    use rusqlite::params;

    /// A chequing account paying a card: `(db, out_id, in_id, transfer category)`.
    fn card_payment() -> (tempfile::TempDir, crate::db::Database, i64, i64, i64) {
        let (dir, db) = temp_db();
        let chq = db.save_account(&Account {
            name: "Chequing".into(),
            ..Default::default()
        });
        let card = db.save_account(&Account {
            name: "Card".into(),
            ..Default::default()
        });
        let (chq, card) = (chq.unwrap(), card.unwrap());
        let cats = CategoryTree::new(db.categories().unwrap());
        let xfer = cats.find("Transfers", Some("Credit Card Payment")).unwrap();
        let insert = |account: i64, cents: i64, seq: i64, cat: Option<i64>| -> i64 {
            db.conn
                .execute(
                    "INSERT INTO transactions (account_id, date, amount, description, \
                     fingerprint, seq, manual_category_id) VALUES (?1, '2026-03-20', ?2, \
                     'PAYMENT', 'fp', ?3, ?4)",
                    params![account, cents, seq, cat],
                )
                .unwrap();
            db.conn.last_insert_rowid()
        };
        let out = insert(chq, -50_000, 1, Some(xfer));
        let into = insert(card, 50_000, 2, None);
        (dir, db, out, into, xfer)
    }

    fn txn(db: &crate::db::Database, id: i64) -> Transaction {
        db.transactions()
            .unwrap()
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    }

    #[test]
    fn linking_categorizes_the_other_half_and_cascades_on_delete() {
        let (_dir, db, out, into, xfer) = card_payment();
        assert_eq!(db.link_transfers(&[(into, out)]).unwrap(), 1);
        assert_eq!(
            db.transfer_links().unwrap(),
            [TransferLink {
                out_id: out,
                in_id: into
            }]
        );
        let cats = CategoryTree::new(db.categories().unwrap());
        assert!(is_transfer(&txn(&db, into), &cats));
        assert_eq!(txn(&db, into).category_id(), Some(xfer));

        assert!(db.link_transfers(&[(out, into)]).is_err(), "already linked");
        db.delete_transactions(&[into]).unwrap();
        assert!(db.transfer_links().unwrap().is_empty());
    }

    #[test]
    fn rejects_unbalanced_pairs_and_saves_nothing_on_error() {
        let (_dir, db, out, into, _) = card_payment();
        assert!(db.link_transfers(&[(out, out)]).is_err());
        db.conn
            .execute("UPDATE transactions SET amount=40000 WHERE id=?1", [into])
            .unwrap();
        assert!(db.link_transfers(&[(out, into)]).is_err());
        assert!(db.transfer_links().unwrap().is_empty());
        assert_eq!(txn(&db, into).amount, Money(40_000));
        assert!(txn(&db, into).is_uncategorized());
    }

    #[test]
    fn unlinking_keeps_categories() {
        let (_dir, db, out, into, xfer) = card_payment();
        db.link_transfers(&[(out, into)]).unwrap();
        db.unlink_transfer(into).unwrap();
        assert!(db.transfer_links().unwrap().is_empty());
        assert_eq!(txn(&db, into).category_id(), Some(xfer));
    }
}
