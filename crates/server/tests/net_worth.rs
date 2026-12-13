//! Net worth counts mortgage equity: property value less the balance owed.

mod common;

use chrono::Local;
use common::{TestApp, url};
use fintrack_core::model::Money;
use fintrack_core::mortgage::equity::holdings;

#[tokio::test]
async fn net_worth_includes_home_equity() {
    let mut app = TestApp::new();
    let slug = app.with_admin_and_household().await;
    let h = |p: &str| url(&format!("/h/{slug}{p}"));
    let (id, equity) = {
        let db = app.st.households.get(&slug).unwrap();
        let db = db.lock().unwrap();
        let held = holdings(&db).unwrap();
        let today = Local::now().date_naive();
        (held[0].mortgage.id, held[0].equity_on(today))
    };
    // The demo mortgage has a property value worth more than its balance.
    assert!(equity > Money::ZERO);

    let page = app.get(&h("/analytics/balances")).await.body;
    assert!(page.contains("Home equity"), "{page}");
    assert!(page.contains("$780,000.00"));
    assert!(
        page.contains("Home mortgage equity"),
        "equity series in the chart"
    );

    // Clearing the value leaves only the debt, and the page asks for a value.
    let form = [
        ("name", "Home mortgage"),
        ("principal", "540000"),
        ("rate", "4.89"),
        ("years", "25"),
        ("months", "0"),
        ("start", "2023-06-01"),
        ("frequency", "monthly"),
        ("term", "60"),
        ("property_value", ""),
    ];
    let r = app.post(&h(&format!("/mortgage/{id}")), &form).await;
    assert!(r.redirect().contains("/mortgage/"));
    let page = app.get(&h("/analytics/balances")).await.body;
    assert!(page.contains("Not set"));

    let form: Vec<(&str, &str)> = form
        .iter()
        .map(|&(k, v)| {
            if k == "property_value" {
                (k, "650,000")
            } else {
                (k, v)
            }
        })
        .collect();
    app.post(&h(&format!("/mortgage/{id}")), &form).await;
    let db = app.st.households.get(&slug).unwrap();
    let saved = db.lock().unwrap().mortgages().unwrap().remove(0);
    assert_eq!(saved.property_value, Some(Money::from_dollars(650_000.0)));
}
