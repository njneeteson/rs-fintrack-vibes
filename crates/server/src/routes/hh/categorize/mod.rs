//! Categorize: uncategorized transactions grouped by payee, mapping rules,
//! the rule editor, re-applying rules, and pairing up transfers.

mod editor;
mod rule_form;
mod rules;
mod transfers;
mod unmapped;

use super::data::Data;
use crate::error::AppResult;
use crate::extract::{EditCtx, HhCtx};
use crate::flash;
use crate::state::Shared;
use crate::views::components::{heading, tabs};
use axum::Router;
use axum::response::Response;
use axum::routing::{get, post};
use fintrack_core::help::tips;
use maud::{Markup, html};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/categorize", get(unmapped::show))
        .route("/categorize/assign", post(unmapped::assign))
        .route("/categorize/apply", post(apply))
        .route("/categorize/rules", get(rules::show).post(editor::create))
        .route("/categorize/rules/new", get(editor::new))
        .route(
            "/categorize/rules/{id}",
            get(editor::edit).post(editor::update),
        )
        .route("/categorize/rules/{id}/toggle", post(rules::toggle))
        .route("/categorize/rules/{id}/delete", post(rules::delete))
        .route("/categorize/transfers", get(transfers::show))
        .route("/categorize/transfers/link", post(transfers::link))
        .route("/categorize/transfers/link-all", post(transfers::link_all))
        .route("/categorize/transfers/unlink", post(transfers::unlink))
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Unmapped,
    Rules,
    Transfers,
}

/// Heading, tabs and the shared actions of the Categorize tabs.
fn header(h: &HhCtx, data: &Data, active: Tab) -> Markup {
    let items = [
        (
            Tab::Unmapped,
            format!("Unmapped ({})", data.uncategorized()),
            "/categorize",
        ),
        (
            Tab::Rules,
            format!("Rules ({})", data.rules.len()),
            "/categorize/rules",
        ),
        (
            Tab::Transfers,
            format!("Transfers ({} to check)", data.transfers().to_check()),
            "/categorize/transfers",
        ),
    ];
    let links: Vec<(&str, String)> = items
        .iter()
        .map(|(_, label, path)| (label.as_str(), h.at(path)))
        .collect();
    let current = items
        .iter()
        .find(|(tab, ..)| *tab == active)
        .map_or("", |(_, label, _)| label.as_str());
    html! {
        (heading("Categorize", tips::RULES, html! {
            @if h.hh.can_edit() {
                a class="btn primary" href=(h.at("/categorize/rules/new")) { "New rule" }
                form method="post" action=(h.at("/categorize/apply")) class="inline" {
                    button type="submit" title=(tips::REAPPLY) { "Re-apply all rules" }
                }
            }
        }))
        (tabs(&links, current))
    }
}

async fn apply(h: EditCtx) -> AppResult<Response> {
    let changed = h.hh.run(|db| db.apply_rules()).await?;
    Ok(flash::info(
        &h.st,
        &h.at("/categorize/rules"),
        format!("Rules re-applied: {changed} transactions changed."),
    ))
}
