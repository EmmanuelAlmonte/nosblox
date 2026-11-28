//! `nosblox catalog list|show` and `nosblox updates` (hub-redesign.md 3.2-3.4,
//! flow 7; backlog HX9 and HX14), and the catalog gate every run binds first.
use super::{Action, print_json, release::ReleaseAction, user_files::UserFileAction};
use clap::Subcommand;
use nosblox_core::{Result, deploy::Engine, hub, trust};
use serde_json::Value;
use std::path::Path;

#[derive(Subcommand)]
pub(crate) enum CatalogView {
    /// The curated catalog: every entry with its state, current pin and records.
    List {
        #[arg(long)]
        json: bool,
    },
    /// One catalog entry: listing data, pins, review and revocation records.
    Show {
        id: String,
        #[arg(long)]
        json: bool,
    },
}

/// Binds the process to the catalog shipped beside it, so its bundled revocations
/// join the local blocklist, then refuses install, fetch, prepare and launch of an
/// entry that is not listed, and likewise `release setup`, `release approve`,
/// `release play` and `user-file check`. For those four a missing catalog folder
/// refuses too (fail closed). Reads nothing for other commands: uninstall,
/// restore, repair, status, `release plan|status|stop|remove` and `user-file
/// status|forget` never depend on the catalog being readable.
pub(crate) fn bind(catalog: &Path, action: &Action) -> Result<()> {
    trust::use_bundled_catalog(catalog);
    let gated = match action {
        Action::Install { package, .. }
        | Action::Fetch { package, .. }
        | Action::Launch { package, .. }
        | Action::Prepare { package, .. } => Some(package),
        _ => None,
    };
    // The commands added after the catalog existed.
    let strict = match action {
        Action::Release {
            command:
                ReleaseAction::Setup { package, .. }
                | ReleaseAction::Approve { package, .. }
                | ReleaseAction::Play { package, .. },
        }
        | Action::UserFile {
            command: UserFileAction::Check { package, .. },
        } => Some(package),
        _ => None,
    };
    match (gated, strict) {
        (Some(package), _) => hub::require_listed(catalog, package),
        (None, Some(package)) => hub::require_listed_strict(catalog, package),
        (None, None) => Ok(()),
    }
}

fn line(entry: &Value) -> String {
    let text = |key: &str| entry[key].as_str().unwrap_or("-").to_owned();
    let pin = entry["current_pin"]["version"]
        .as_str()
        .unwrap_or("no listed pin");
    format!(
        "{}  {}  {}  {}  {}",
        text("id"),
        text("state"),
        text("entry_kind"),
        pin,
        text("title")
    )
}

pub(crate) fn view(catalog: &Path, view: &CatalogView) -> Result<()> {
    match view {
        CatalogView::List { json } => {
            let value = hub::list_view(catalog)?;
            if *json {
                return print_json(value);
            }
            for entry in value["entries"].as_array().into_iter().flatten() {
                println!("{}", line(entry));
            }
            Ok(())
        }
        CatalogView::Show { id, json } => {
            let value = hub::show_view(catalog, id)?;
            if *json {
                return print_json(value);
            }
            println!("{}", line(&value));
            if let Some(summary) = value["summary"].as_str() {
                println!("{summary}");
            }
            for artifact in value["current_pin"]["artifacts"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let review = match &artifact["review"] {
                    Value::Null => "Not reviewed".to_owned(),
                    review => format!(
                        "Reviewed by {}, {}",
                        review["reviewer"].as_str().unwrap_or("-"),
                        review["on"].as_str().unwrap_or("-")
                    ),
                };
                let revoked = match &artifact["revocation"] {
                    Value::Null => String::new(),
                    revocation => format!(
                        "  Revoked: {}",
                        revocation["reason"].as_str().unwrap_or("-")
                    ),
                };
                println!(
                    "  {}  {}  {}{revoked}",
                    artifact["filename"].as_str().unwrap_or("-"),
                    artifact["sha256"].as_str().unwrap_or("-"),
                    review
                );
            }
            Ok(())
        }
    }
}

pub(crate) fn updates(catalog: &Path, engine: &Engine, json: bool) -> Result<()> {
    let value = hub::updates(catalog, engine)?;
    if json {
        return print_json(value);
    }
    let items = value["items"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        println!("Nothing from the catalog is installed on this PC.");
    }
    for item in items {
        println!(
            "{}  {}  {}",
            item["entry"].as_str().unwrap_or("-"),
            item["status"].as_str().unwrap_or("-"),
            item["message"].as_str().unwrap_or("-")
        );
    }
    Ok(())
}
