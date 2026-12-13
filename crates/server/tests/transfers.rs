//! Categorize ▸ Transfers: suggested pairs, linking, unlinking and unmatched transfers.

mod common;

use common::{TestApp, url};
use fintrack_core::db::Database;
use fintrack_core::model::CategoryTree;

/// Run `f` against the household's database.
fn with_db<T>(app: &TestApp, slug: &str, f: impl FnOnce(&Database) -> T) -> T {
    let db = app.st.households.get(slug).unwrap();
    let guard = db.lock().unwrap();
    f(&guard)
}

#[tokio::test]
async fn transfers_are_paired_and_checked() {
    let mut app = TestApp::new();
    let slug = app.with_admin_and_household().await;
    let h = |p: &str| url(&format!("/h/{slug}{p}"));
    let page = h("/categorize/transfers");
    let links = |app: &TestApp| with_db(app, &slug, |db| db.transfer_links().unwrap());

    // The demo leaves its newest card payment for the user to confirm, and its
    // TFSA contributions go to an untracked account.
    let body = app.get(&page).await.body;
    assert!(body.contains("Suggested pairs (1)"), "{body}");
    assert!(body.contains("Transfers without a partner"));
    assert!(app.get(&h("")).await.body.contains("Review transfers"));

    let before = links(&app).len();
    let r = app.post(&h("/categorize/transfers/link-all"), &[]).await;
    assert!(r.redirect().ends_with("/categorize/transfers"));
    assert_eq!(links(&app).len(), before + 1);
    assert!(!app.get(&page).await.body.contains("Suggested pairs"));

    // The details page names the other half.
    let pair = links(&app)[0];
    let detail = app.get(&h(&format!("/transactions/{}", pair.out_id))).await;
    assert!(detail.body.contains("Other half"));

    // Unlinking puts the pair back among the suggestions; linking it by hand settles it.
    let out = pair.out_id.to_string();
    let into = pair.in_id.to_string();
    app.post(&h("/categorize/transfers/unlink"), &[("id", &into)])
        .await;
    assert_eq!(links(&app).len(), before);
    assert!(app.get(&page).await.body.contains("Suggested pairs (1)"));
    app.post(
        &h("/categorize/transfers/link"),
        &[("a", &into), ("b", &out)],
    )
    .await;
    assert_eq!(links(&app).len(), before + 1);

    // A transaction can't be its own other half; nothing changes.
    app.post(
        &h("/categorize/transfers/link"),
        &[("a", &out), ("b", &out)],
    )
    .await;
    assert_eq!(links(&app).len(), before + 1);

    // Money that left for good gets a spending category and stops being a transfer.
    let (tfsa, spending) = with_db(&app, &slug, |db| {
        let cats = CategoryTree::new(db.categories().unwrap());
        let tfsa: Vec<i64> = db
            .transactions()
            .unwrap()
            .iter()
            .filter(|t| t.description.contains("TFSA"))
            .map(|t| t.id)
            .collect();
        (tfsa, cats.find("Shopping", None).unwrap())
    });
    for id in &tfsa {
        let back = page.clone();
        let r = app
            .post(
                &h(&format!("/transactions/{id}/category")),
                &[("category", &spending.to_string()), ("back", &back)],
            )
            .await;
        assert_eq!(r.redirect(), page);
    }
    // At most the demo's first card payment remains: its chequing half predates
    // the chequing history.
    let unmatched = with_db(&app, &slug, |db| {
        let txns = db.transactions().unwrap();
        let cats = CategoryTree::new(db.categories().unwrap());
        let links = db.transfer_links().unwrap();
        let review = fintrack_core::transfers::review(&txns, &cats, &links);
        review.unmatched.iter().map(|t| t.id).collect::<Vec<_>>()
    });
    assert!(unmatched.len() <= 1, "{unmatched:?}");
    assert!(unmatched.iter().all(|id| !tfsa.contains(id)));
}
