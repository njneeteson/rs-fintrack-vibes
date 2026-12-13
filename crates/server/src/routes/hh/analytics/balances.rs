//! Account balances over time, and net worth including mortgage equity.

use super::controls::Controls;
use crate::extract::HhCtx;
use crate::routes::hh::data::{Data, today};
use crate::views::charts::{Chart, Color, MAX_SERIES, Series, figure};
use crate::views::components::{Num, Text, card, empty, stat_tile, thead};
use crate::views::format::{money, money_whole};
use fintrack_core::analytics::DateRange;
use fintrack_core::analytics::balances::{balance_on, balance_series};
use fintrack_core::analytics::period::periods_covering;
use fintrack_core::help::tips;
use fintrack_core::model::Money;
use fintrack_core::mortgage::equity::Holding;
use maud::{Markup, html};

const NET_WORTH: &str = "Account balances plus home equity: each property's value less the \
    mortgage balance from its payment schedule. A mortgage without a property value counts as \
    debt only.";

/// Each mortgage's equity, on its own line.
fn mortgages_table(h: &HhCtx, holdings: &[Holding], day: chrono::NaiveDate) -> Markup {
    html! {
        div class="table-wrap" {
            table {
                (thead(&[("Mortgage", Text), ("Property value", Num), ("Balance owed", Num),
                    ("Equity", Num)]))
                tbody {
                    @for m in holdings {
                        @let href = h.at(&format!("/mortgage/{}", m.mortgage.id));
                        tr {
                            td { a href=(href) { (m.mortgage.name) } }
                            td class="num" {
                                @match m.mortgage.property_value {
                                    Some(v) => (money(v)),
                                    None => a href=(href) { "Not set" },
                                }
                            }
                            td class="num" { (money(-m.balance_on(day))) }
                            td class="num" { (money(m.equity_on(day))) }
                        }
                    }
                }
            }
        }
    }
}

pub fn view(
    h: &HhCtx,
    data: &Data,
    holdings: &[Holding],
    c: &Controls,
    range: DateRange,
) -> Markup {
    let accounts: Vec<_> = data.accounts.iter().filter(|a| !a.archived).collect();
    if accounts.is_empty() && holdings.is_empty() {
        return empty("No accounts or mortgages yet.");
    }
    let today = today();
    let periods = periods_covering(range.start, range.end, c.granularity());
    let labels: Vec<String> = periods.iter().map(|p| p.short_label()).collect();
    // Named series: every account balance, then every mortgage's equity.
    let mut series: Vec<(String, Vec<Money>)> = accounts
        .iter()
        .map(|a| (a.name.clone(), balance_series(a, &data.txns, &periods)))
        .collect();
    series.extend(holdings.iter().map(|m| {
        let values = periods
            .iter()
            .map(|p| m.equity_on(p.last_day().min(today)))
            .collect();
        (format!("{} equity", m.mortgage.name), values)
    }));
    let net: Vec<Money> = (0..periods.len())
        .map(|i| series.iter().map(|(_, s)| s[i]).sum())
        .collect();

    let now: Vec<Money> = accounts
        .iter()
        .map(|a| balance_on(a, &data.txns, today))
        .collect();
    let cash: Money = now.iter().copied().sum();
    let equity: Money = holdings.iter().map(|m| m.equity_on(today)).sum();
    let net_chart = Chart {
        labels: labels.clone(),
        lines: vec![Series::from_money("Net worth", &net, Color::nth(0))],
        ..Default::default()
    };
    let by_account = Chart {
        labels,
        lines: series
            .iter()
            .take(MAX_SERIES)
            .enumerate()
            .map(|(i, (name, s))| Series::from_money(name, s, Color::nth(i)))
            .collect(),
        ..Default::default()
    };
    html! {
        div class="tiles" {
            (stat_tile("Net worth", money_whole(cash + equity), "accounts plus home equity, today",
                NET_WORTH))
            (stat_tile("Accounts", money_whole(cash), "sum of account balances",
                tips::OPENING_BALANCE))
            @if !holdings.is_empty() {
                (stat_tile("Home equity", money_whole(equity), "property value less balance owed",
                    tips::PROPERTY_VALUE))
            }
        }
        (card("Net worth", NET_WORTH, figure(&net_chart, "Net worth")))
        (card("Balance by account", "Opening balance plus all imported transactions, and each \
            mortgage's equity.", html! {
            (figure(&by_account, "Balance by account"))
            table {
                @for (a, b) in accounts.iter().zip(&now) {
                    tr { td { (a.name) } td class="num" { (money(*b)) } }
                }
            }
        }))
        @if !holdings.is_empty() {
            (card("Mortgages", tips::PROPERTY_VALUE, mortgages_table(h, holdings, today)))
        }
    }
}
