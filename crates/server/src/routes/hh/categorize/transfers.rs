//! Transfers: check that every transfer has its other half, and link the pairs.

use super::{Tab, header};
use crate::error::AppResult;
use crate::extract::{EditCtx, HhCtx};
use crate::flash;
use crate::routes::hh::data::Data;
use crate::views::components::{Num, Text, card, empty, notice, thead};
use crate::views::format::{date, money, money_plain, plural};
use crate::views::forms::category_select;
use crate::views::{Nav, Page, hh_page};
use axum::Form;
use axum::response::Response;
use fintrack_core::help::tips;
use fintrack_core::model::Transaction;
use fintrack_core::transfers::{CANDIDATE_DAYS, Matcher, Pair};
use maud::{Markup, html};
use serde::Deserialize;

const PAGE: &str = "/categorize/transfers";
/// Linked pairs shown, newest first; the rest are only counted.
const LINKED_SHOWN: usize = 50;

/// Date, account and description of one half, linking to its details.
fn half(h: &HhCtx, data: &Data, t: &Transaction) -> Markup {
    let back = h.at(PAGE);
    let detail = h.at(&format!("/transactions/{}?back={back}", t.id));
    html! {
        span class="date" { (date(t.date)) } " · " (data.account_name(t.account_id))
        br;
        a class="muted" href=(detail) { (t.description) }
    }
}

/// A one-button form posting `fields` to `path`.
fn post_button(h: &HhCtx, path: &str, fields: &[(&str, i64)], label: &str) -> Markup {
    html! {
        form method="post" action=(h.at(path)) class="inline" {
            @for (name, value) in fields { input type="hidden" name=(name) value=(value); }
            button type="submit" class="btn small" { (label) }
        }
    }
}

/// A table of pairs, each with one action button.
fn pairs_table(h: &HhCtx, data: &Data, pairs: &[Pair], link: bool) -> Markup {
    html! {
        div class="table-wrap" {
            table {
                (thead(&[("Out of", Text), ("Into", Text), ("Amount", Num), ("", Text)]))
                tbody {
                    @for p in pairs {
                        tr {
                            td { (half(h, data, p.out)) }
                            td { (half(h, data, p.into)) }
                            td class="num" { (money(p.into.amount)) }
                            td {
                                @if !h.hh.can_edit() {
                                } @else if link {
                                    (post_button(h, &format!("{PAGE}/link"),
                                        &[("a", p.out.id), ("b", p.into.id)], "Link"))
                                } @else {
                                    (post_button(h, &format!("{PAGE}/unlink"),
                                        &[("id", p.out.id)], "Unlink"))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Ways to settle a transfer that has no partner: link one from further away,
/// or give it a non-transfer category.
fn fixes(h: &HhCtx, data: &Data, matcher: &Matcher, t: &Transaction) -> Markup {
    let partners = matcher.partners(t, CANDIDATE_DAYS);
    let recategorize = h.at(&format!("/transactions/{}/category", t.id));
    html! {
        @if partners.is_empty() {
            span class="muted" {
                "No " (money_plain(-t.amount)) " in another account within "
                (CANDIDATE_DAYS) " days."
            }
        } @else {
            form method="post" action=(h.at(&format!("{PAGE}/link"))) class="inline" {
                input type="hidden" name="a" value=(t.id);
                select name="b" aria-label="Other half" {
                    @for u in &partners {
                        option value=(u.id) {
                            (date(u.date)) " · " (data.account_name(u.account_id)) " · "
                            (u.description)
                            @if let Some(c) = u.category_id() { " · " (data.cats.full_name(c)) }
                        }
                    }
                }
                " "
                button type="submit" class="btn small" { "Link" }
            }
        }
        br;
        form method="post" action=(recategorize) class="inline" {
            input type="hidden" name="back" value=(h.at(PAGE));
            (category_select("category", &data.cats, t.category_id(), None, false))
            " "
            button type="submit" class="btn small" { "Recategorize" }
        }
    }
}

fn unmatched_table(h: &HhCtx, data: &Data, txns: &[&Transaction]) -> Markup {
    let matcher = Matcher::new(&data.txns, &data.cats, &data.links);
    html! {
        div class="table-wrap" {
            table {
                (thead(&[("Transfer", Text), ("Amount", Num), ("Fix", Text)]))
                tbody {
                    @for t in txns {
                        tr {
                            td { (half(h, data, t)) }
                            td class="num" { (money(t.amount)) }
                            td { @if h.hh.can_edit() { (fixes(h, data, &matcher, t)) } }
                        }
                    }
                }
            }
        }
    }
}

pub async fn show(h: HhCtx) -> AppResult<Page> {
    let data = h.hh.run(Data::load).await?;
    let r = data.transfers();
    let total = r.linked.len() + r.to_check();
    let link_all = html! {
        @if h.hh.can_edit() && r.suggested.len() > 1 {
            form method="post" action=(h.at(&format!("{PAGE}/link-all"))) class="toolbar" {
                button type="submit" class="primary" {
                    "Link all " (r.suggested.len()) " suggested pairs"
                }
            }
        }
    };
    let body = html! {
        (header(&h, &data, Tab::Transfers))
        p class="muted" { (tips::TRANSFERS) }
        @if total == 0 {
            (empty("No transactions have a Transfer category yet."))
        } @else if r.to_check() == 0 {
            (notice("info", html! { "Every transfer is linked to its other half." }))
        }
        @if !r.broken.is_empty() {
            (card(&format!("Pairs that no longer cancel out ({})", r.broken.len()),
                tips::TRANSFER_BROKEN, pairs_table(&h, &data, &r.broken, false)))
        }
        @if !r.suggested.is_empty() {
            (card(&format!("Suggested pairs ({})", r.suggested.len()), tips::TRANSFER_SUGGESTED,
                html! { (link_all) (pairs_table(&h, &data, &r.suggested, true)) }))
        }
        @if !r.unmatched.is_empty() {
            (card(&format!("Transfers without a partner ({})", r.unmatched.len()),
                tips::TRANSFER_UNMATCHED, unmatched_table(&h, &data, &r.unmatched)))
        }
        @if !r.linked.is_empty() {
            (card(&format!("Linked pairs ({})", r.linked.len()), "", html! {
                @if r.linked.len() > LINKED_SHOWN {
                    p class="muted" { "Showing the " (LINKED_SHOWN) " most recent." }
                }
                (pairs_table(&h, &data, &r.linked[..r.linked.len().min(LINKED_SHOWN)], false))
            }))
        }
    };
    Ok(hh_page(&h, Nav::Categorize, "Transfers", body))
}

#[derive(Deserialize)]
pub struct LinkForm {
    a: i64,
    b: i64,
}

pub async fn link(h: EditCtx, Form(f): Form<LinkForm>) -> AppResult<Response> {
    let result =
        h.hh.run(move |db| Ok(db.link_transfers(&[(f.a, f.b)])))
            .await?;
    let result = result.map(|_| "Transfer linked.");
    Ok(flash::report(&h.st, &h.at(PAGE), result))
}

/// Link every currently suggested pair.
pub async fn link_all(h: EditCtx) -> AppResult<Response> {
    let result =
        h.hh.run(|db| {
            let data = Data::load(db)?;
            let pairs: Vec<(i64, i64)> = data
                .transfers()
                .suggested
                .iter()
                .map(|p| (p.out.id, p.into.id))
                .collect();
            Ok(db.link_transfers(&pairs))
        })
        .await?;
    let result = result.map(|n| format!("Linked {}.", plural(n, "transfer", "transfers")));
    Ok(flash::report(&h.st, &h.at(PAGE), result))
}

#[derive(Deserialize)]
pub struct UnlinkForm {
    id: i64,
}

pub async fn unlink(h: EditCtx, Form(f): Form<UnlinkForm>) -> AppResult<Response> {
    h.hh.run(move |db| db.unlink_transfer(f.id)).await?;
    Ok(flash::info(&h.st, &h.at(PAGE), "Transfer unlinked."))
}
