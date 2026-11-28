//! `nosblox catalog list|show` and `nosblox updates` (hub-redesign.md 3.2-3.4,
//! flow 7; backlog HX9 and HX14), and the catalog gate every run binds first.
use super::{
    Action, confirm_output, print_json, release::ReleaseAction, user_files::UserFileAction,
};
use clap::Subcommand;
use nosblox_core::curator;
use nosblox_core::{Result, deploy::Engine, hub, trust};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Subcommand)]
pub(crate) enum CatalogView {
    /// Check signed curator records without writing anything.
    CheckRecords {
        file: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Import records after consent. Revocations block the exact hash.
    ImportRecords {
        file: PathBuf,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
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

pub(crate) fn view(catalog: &Path, data: &Path, view: &CatalogView) -> Result<()> {
    match view {
        CatalogView::CheckRecords { file, json }
        | CatalogView::ImportRecords { file, json, .. } => {
            let bound = hub::Catalog::load(catalog)?
                .ok_or_else(|| nosblox_core::Error::new("NO_CATALOG", "No catalog is bound"))?;
            let (stored, store_state) = match curator::read(&data.join(curator::STORE)) {
                Ok(Some(stored)) => (stored, "read"),
                Ok(None) => (curator::Records::default(), "none"),
                Err(error) if matches!(view, CatalogView::ImportRecords { .. }) => {
                    return Err(error);
                }
                Err(_) => (curator::Records::default(), "unreadable"),
            };
            let (input, outcomes) = curator::inspect_input(file, &stored, &bound, curator::now())?;
            let report = |events: &[curator::Outcome]| serde_json::json!({"schema":curator::SCHEMA,"store":store_state,"file_state":if events.iter().any(|o|o.outcome=="invalid"){"invalid"}else{"read"},"events":events});
            if let CatalogView::ImportRecords { yes, .. } = view {
                if let Some(o) = outcomes.iter().find(|o| o.outcome == "invalid") {
                    return Err(nosblox_core::Error::new(
                        "INVALID_CURATOR_RECORDS",
                        format!(
                            "{} Event {}: {}",
                            curator::REFUSED,
                            o.index,
                            o.reason.as_deref().unwrap_or("integrity")
                        ),
                    ));
                }
                if !*json {
                    print_outcomes(&outcomes);
                }
                confirm_output(*yes, curator::QUESTION, !*json)?;
                let engine = Engine::with_steam_roots(data, Vec::new())?;
                let imported = curator::import(&engine, &bound, &input, curator::now())?;
                if *json {
                    print_json(report(&imported))
                } else {
                    print_outcomes(&imported);
                    Ok(())
                }
            } else if *json {
                print_json(report(&outcomes))
            } else {
                println!("store: {store_state}");
                print_outcomes(&outcomes);
                Ok(())
            }
        }
        CatalogView::List { json } => {
            let value = hub::list_view_with_records(catalog, Some(data), curator::now())?;
            if *json {
                return print_json(value);
            }
            for entry in value["entries"].as_array().into_iter().flatten() {
                println!("{}", line(entry));
            }
            Ok(())
        }
        CatalogView::Show { id, json } => {
            let value = hub::show_view_with_records(catalog, id, Some(data), curator::now())?;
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
            for pin in value["pins"].as_array().into_iter().flatten() {
                for artifact in pin["artifacts"].as_array().into_iter().flatten() {
                    for kind in [
                        "reviews",
                        "revocations",
                        "reports",
                        "provenance",
                        "rebuilds",
                    ] {
                        for record in artifact["records"][kind].as_array().into_iter().flatten() {
                            println!(
                                "  {kind}: {} {} {}",
                                record["curator"].as_str().unwrap_or("-"),
                                record["on"].as_str().unwrap_or("-"),
                                record["event_id"].as_str().unwrap_or("-")
                            );
                        }
                    }
                }
            }
            if value["records_state"]["imported"] == "unreadable" {
                println!("Curator records on this PC could not be read: INVALID_CURATOR_RECORDS");
            }
            Ok(())
        }
    }
}
fn print_outcomes(outcomes: &[curator::Outcome]) {
    for o in outcomes {
        println!("{}", outcome_line(o));
    }
    for code in ["accepted", "duplicate", "skipped", "invalid"] {
        println!(
            "{code}: {}",
            outcomes.iter().filter(|o| o.outcome == code).count()
        );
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

fn outcome_line(o: &curator::Outcome) -> String {
    let escaped = |s: &str| s.chars().flat_map(char::escape_debug).collect::<String>();
    format!(
        "{} {} {} {} {}",
        o.index,
        escaped(&o.id),
        escaped(&o.record),
        escaped(&o.outcome),
        escaped(o.reason.as_deref().unwrap_or(""))
    )
}
#[cfg(test)]
mod record_output_tests {
    #[test]
    fn fix7_outcome_lines_escape_every_untrusted_control() {
        let o = nosblox_core::curator::Outcome {
            index: 0,
            id: "a\n".into(),
            kind: 1,
            record: "unknown".into(),
            outcome: "invalid".into(),
            reason: Some("bad\r\n\u{001b}[31m\t".into()),
            warnings: vec![],
            sha256: None,
            curator: None,
            on: String::new(),
            already_imported: false,
        };
        let line = super::outcome_line(&o);
        assert!(!line.chars().any(char::is_control));
        assert!(line.contains("\\n"));
        assert!(line.contains("\\r"));
        assert!(line.contains("\\u{1b}"));
    }
}
