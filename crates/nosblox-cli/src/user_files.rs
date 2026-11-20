//! `user-file check`, `user-file status` and `user-file forget`: the
//! bring-your-own-file check (hub-redesign.md D6 and flow 4; backlog HX10).
//!
//! The player's file is hashed on this PC only. Nothing here prints its path
//! unless `status --show-path` asks, and nothing writes anything but the one
//! record `nosblox_core::userfiles` keeps.
use super::*;
use nosblox_core::userfiles::{self, Outcome, State};

#[derive(Subcommand)]
pub(crate) enum UserFileAction {
    /// Checks your own file against the entry's accepted list, on this PC only.
    Check {
        package: String,
        user_file: String,
        path: PathBuf,
        /// A manifest file to read instead of `<catalog>/manifests/<package>.json`.
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Each player-file requirement: matched, not provided or changed. No hashing.
    Status {
        package: String,
        #[arg(long)]
        manifest: Option<PathBuf>,
        /// Also print the recorded path of each file (private to this PC).
        #[arg(long)]
        show_path: bool,
        #[arg(long)]
        json: bool,
    },
    /// Forgets the record of a checked file. Your file itself is never touched.
    Forget {
        package: String,
        user_file: String,
        #[arg(long)]
        json: bool,
    },
}

pub(crate) const FORGOTTEN: &str = "Forgot the checked file. Your file itself was not touched.";
pub(crate) const NOTHING_TO_FORGET: &str = "No checked file was recorded; nothing was changed.";

/// The manifest of `id`: `--manifest`, else `<catalog>/manifests/<id>.json`. Its
/// id must equal the argument.
fn resolve(catalog: &Path, id: &str, manifest: Option<&Path>) -> Result<Package> {
    let package = match manifest {
        Some(path) => Package::load(path)?,
        None => {
            if id.is_empty()
                || id.len() > 80
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            {
                return Err(Error::new(
                    "UNKNOWN_PACKAGE",
                    format!("Unknown package {id:?}"),
                ));
            }
            let path = catalog.join("manifests").join(format!("{id}.json"));
            if !path.is_file() {
                return Err(Error::new(
                    "UNKNOWN_PACKAGE",
                    format!("Unknown package {id:?}"),
                ));
            }
            Package::load(&path)?
        }
    };
    if package.id != id {
        return Err(Error::new(
            "UNKNOWN_PACKAGE",
            format!("The manifest is for {:?}, not {id:?}", package.id),
        ));
    }
    Ok(package)
}

pub(crate) fn run(catalog: &Path, data: &Path, command: &UserFileAction) -> Result<()> {
    match command {
        UserFileAction::Check {
            package,
            user_file,
            path,
            manifest,
            json,
        } => {
            let package = resolve(catalog, package, manifest.as_deref())?;
            let check = userfiles::check(data, &package, user_file, path)?;
            if *json {
                return print_json(&check);
            }
            println!("{}: {}", check.result.as_str(), check.message);
            if check.result == Outcome::NoMatch
                && let (Some(size), Some(sha256)) = (check.size, check.sha256.as_deref())
            {
                println!("Measured: {size} bytes, SHA-256 {sha256} (shown here only)");
            }
            Ok(())
        }
        UserFileAction::Status {
            package,
            manifest,
            show_path,
            json,
        } => {
            let package = resolve(catalog, package, manifest.as_deref())?;
            let statuses = userfiles::status(data, &package, *show_path)?;
            if *json {
                return print_json(json!({"package": package.id, "user_files": statuses}));
            }
            if statuses.is_empty() {
                println!("{} needs no file of your own.", package.id);
            }
            for status in &statuses {
                let state = match status.state {
                    State::Matched => format!(
                        "matched ({})",
                        status.matched_label.as_deref().unwrap_or_default()
                    ),
                    State::NotProvided => "not provided".into(),
                    State::Changed => {
                        format!("changed: {}", status.message.as_deref().unwrap_or_default())
                    }
                };
                println!("{} ({}): {state}", status.label, status.user_file);
                for accepted in &status.accepted {
                    println!("  accepts {} ({} bytes)", accepted.label, accepted.size);
                }
                if let Some(path) = &status.path {
                    println!("  path: {}", path.display());
                }
            }
            Ok(())
        }
        UserFileAction::Forget {
            package,
            user_file,
            json,
        } => {
            let forgotten = userfiles::forget(data, package, user_file)?;
            let message = if forgotten {
                FORGOTTEN
            } else {
                NOTHING_TO_FORGET
            };
            if *json {
                return print_json(json!({
                    "package": package,
                    "user_file": user_file,
                    "forgotten": forgotten,
                    "message": message
                }));
            }
            println!("{message}");
            Ok(())
        }
    }
}
