//! The prepared folder (docs/design/ports-m4.md, slice 2, JF1).
//!
//! BO2Rust's `t6-prepare` makes a folder with a marker (`t6-prepared-root.json`)
//! and a receipt (`prepared.json`, `t6-prepared-assets/v1`). nosblox:
//! - imports such a folder by copy into `D/ports/<package>/assets/` ([`import`]),
//!   never runs `t6-prepare prepare` or `recipe` and never passes `--seed` (SD3, SD4);
//! - runs `t6-prepare verify` on the copy before it replaces the old folder, and
//!   before every launch (the session host's first step);
//! - reads only the receipt members listed in [`Receipt`];
//! - takes only the world arguments from the receipt ([`expand_world`]); role
//!   arguments are the manifest's, and the receipt's `launch.roles` is a
//!   cross-check ([`check_drift`], SD2);
//! - identifies a folder by [`prepared_digest`], which ignores its location.
//!
//! Import swap (crash-safe): the copy is written to `.import-<id>`, verified, and
//! renamed to `.ready-<id>`; then `assets` moves to `.trash-<id>` and
//! `.ready-<id>` to `assets`. A crash leaves the old folder or the new one at
//! `assets`, or neither with exactly one of them recoverable; [`recover`] (run at
//! the start of every import) finishes or undoes that swap and removes leftovers.

use crate::{
    Error, Result,
    catalog::{self, Package, Port, Role},
    ports::{
        runtime,
        session::{self, Layout},
    },
    util,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

/// `t6_asset_source::PREPARED_ROOT_MARKER_BYTES` (BO2Rust `storage.rs`).
pub const MARKER_BYTES: &[u8] = b"{\"schema\":\"t6-prepared-root/v1\"}\n";
/// BO2Rust's own bound for `prepared.json` (`receipt.rs`); the spec's 1 MiB was
/// raised to match it (coordinator, 2026-10-25).
pub const MAX_RECEIPT_BYTES: u64 = 4 * 1024 * 1024;
/// Import bounds (JF1): files, and separately folders, and total bytes.
pub const MAX_IMPORT_FILES: u64 = 50_000;
pub const MAX_IMPORT_BYTES: u64 = 4 << 30;
/// Bounds on what nosblox reads from a receipt.
const MAX_RECEIPT_FILES: usize = 50_000;
const MAX_INSTALL_REFS: usize = 10_000;
const MAX_DROPPED: usize = 1_000;
const MAX_ROLE_ARGS: usize = 1_024;
pub const MAX_WORLD_ARGS: usize = 256;
pub const MAX_WORLD_ARG_BYTES: usize = 4096;
/// Flags a manifest role sets itself; the receipt's world may not (JF1).
pub const RESERVED_WORLD_FLAGS: [&str; 10] = [
    "--bind",
    "--max-players",
    "--ready",
    "--shutdown",
    "--shutdown-token",
    "--lobby",
    "--lobby-host-token-file",
    "--join-token-file",
    "--identity-only",
    "--wait-clients",
];
/// `t6-prepare verify` stdout (BO2Rust `lib.rs` `VerifyReport`).
pub const VERIFY_SCHEMA: &str = "t6-prepare-verify/v1";
pub const MAX_VERIFY_STDOUT: u64 = 64 * 1024;
pub const DEFAULT_VERIFY_TIMEOUT: Duration = Duration::from_secs(300);
/// The manifest role that runs `t6-prepare verify`.
pub const VERIFY_ROLE: &str = "prepare-verify";
/// Names nosblox itself keeps in a session folder; the receipt's world may not
/// name them (the manifest roles' session files are added by [`reserved_session_names`]).
const NOSBLOX_SESSION_NAMES: [&str; 6] = [
    "plan.json",
    "state.json",
    "session.log",
    "job-ended",
    "logs",
    super::secret::INVITE_FILE,
];
/// How many mismatch paths an error lists before "and N more".
const LISTED_PATHS: usize = 20;

fn invalid(message: impl Into<String>) -> Error {
    Error::new("PREPARED_INVALID", message)
}
fn contract(message: impl Into<String>) -> Error {
    Error::new("PORT_CONTRACT", message)
}

// ---------------------------------------------------------------------------
// Receipt (`t6-prepared-assets/v1`): only the members nosblox reads

#[derive(Clone, Debug, Deserialize)]
pub struct FileRecord {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Product {
    pub files: Vec<FileRecord>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Install {
    pub refs: Vec<FileRecord>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Dropped {
    pub id: String,
}
#[derive(Clone, Debug, Deserialize)]
pub struct RoleRecipe {
    pub exe: String,
    pub argv: Vec<String>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Launch {
    pub world: Vec<String>,
    pub roles: BTreeMap<String, RoleRecipe>,
    pub client_launch: serde_json::Value,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Receipt {
    pub schema: String,
    pub status: String,
    pub seeded: bool,
    pub products: Vec<Product>,
    pub install: Install,
    pub dropped: Vec<Dropped>,
    pub launch: Launch,
}

fn printable(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

impl Receipt {
    /// Strict on every member nosblox reads; other members are ignored.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let receipt: Self = serde_json::from_slice(bytes)
            .map_err(|error| invalid(format!("prepared.json: {error}")))?;
        receipt.validate()?;
        Ok(receipt)
    }

    fn validate(&self) -> Result<()> {
        if self.schema != catalog::PREPARED_SCHEMA {
            return Err(invalid(format!(
                "prepared.json schema is {:?}, not {}",
                self.schema,
                catalog::PREPARED_SCHEMA
            )));
        }
        if !matches!(self.status.as_str(), "complete" | "incomplete") {
            return Err(invalid(format!(
                "prepared.json status {:?} is neither complete nor incomplete",
                self.status
            )));
        }
        let files: Vec<&FileRecord> = self.products.iter().flat_map(|p| &p.files).collect();
        if files.len() > MAX_RECEIPT_FILES
            || self.install.refs.len() > MAX_INSTALL_REFS
            || self.dropped.len() > MAX_DROPPED
        {
            return Err(invalid(
                "prepared.json lists more entries than nosblox reads",
            ));
        }
        let mut seen = BTreeSet::new();
        for file in &files {
            Self::record(file, "product")?;
            if !seen.insert(file.path.to_ascii_lowercase()) {
                return Err(invalid(format!(
                    "prepared.json lists product file {} twice",
                    file.path
                )));
            }
        }
        let mut seen = BTreeSet::new();
        for file in &self.install.refs {
            Self::record(file, "install")?;
            if !seen.insert(file.path.to_ascii_lowercase()) {
                return Err(invalid(format!(
                    "prepared.json lists install file {} twice",
                    file.path
                )));
            }
        }
        for dropped in &self.dropped {
            if !printable(&dropped.id, 128) {
                return Err(invalid("prepared.json has an invalid dropped product id"));
            }
        }
        let launch = &self.launch;
        if launch.roles.len() > 64
            || launch
                .roles
                .iter()
                .any(|(name, role)| !printable(name, 64) || role.argv.len() > MAX_ROLE_ARGS)
        {
            return Err(invalid("prepared.json has invalid launch roles"));
        }
        Ok(())
    }

    fn record(file: &FileRecord, kind: &str) -> Result<()> {
        util::validate_rel(&file.path).map_err(|_| {
            invalid(format!(
                "prepared.json {kind} path {:?} is unsafe",
                file.path
            ))
        })?;
        if !util::valid_hash(&file.sha256) {
            return Err(invalid(format!(
                "prepared.json {kind} file {} has an invalid sha256",
                file.path
            )));
        }
        Ok(())
    }

    pub fn complete(&self) -> bool {
        self.status == "complete"
    }

    pub fn dropped_ids(&self) -> Vec<String> {
        self.dropped
            .iter()
            .map(|dropped| dropped.id.clone())
            .collect()
    }

    fn product(&self, path: &str) -> Option<&FileRecord> {
        self.products
            .iter()
            .flat_map(|product| &product.files)
            .find(|file| file.path == path)
    }

    /// SHA-256 the receipt records for the product file a world flag names as
    /// `{prepared}/<path>`, for example `--profile`.
    pub fn world_product_sha256(&self, flag: &str) -> Result<String> {
        let value = self
            .launch
            .world
            .windows(2)
            .find(|pair| pair[0] == flag)
            .map(|pair| pair[1].as_str());
        value
            .and_then(|value| value.strip_prefix("{prepared}/"))
            .and_then(|rel| self.product(rel))
            .map(|file| file.sha256.clone())
            .ok_or_else(|| {
                contract(format!(
                    "The receipt's world must name its {flag} product file as {{prepared}}/<path>"
                ))
            })
    }
}

/// SHA-256 over the sorted lines `p\t<path>\t<size>\t<sha256>\n` (each product
/// file) and `i\t<path>\t<size>\t<sha256>\n` (each install ref). It ignores the
/// folder's location and the preparing PC, so byte copies have equal digests.
pub fn prepared_digest(receipt: &Receipt) -> String {
    let line = |kind: char, file: &FileRecord| {
        format!("{kind}\t{}\t{}\t{}\n", file.path, file.size, file.sha256)
    };
    let mut lines: Vec<String> = receipt
        .products
        .iter()
        .flat_map(|product| &product.files)
        .map(|file| line('p', file))
        .chain(receipt.install.refs.iter().map(|file| line('i', file)))
        .collect();
    lines.sort();
    util::sha256(lines.concat().as_bytes())
}

// ---------------------------------------------------------------------------
// A folder on disk: marker and receipt (no product hashing)

#[derive(Clone, Debug)]
pub struct PreparedFolder {
    pub dir: PathBuf,
    pub receipt: Receipt,
    /// SHA-256 of the exact `prepared.json` bytes read.
    pub receipt_sha256: String,
}

fn read_bounded(path: &Path, max: u64, what: &str) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|_| invalid(format!("{what} is missing in {}", display_parent(path))))?;
    if util::reject_link(path).is_err() || !metadata.is_file() {
        return Err(invalid(format!("{what} is not a regular file")));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err(invalid(format!("{what} exceeds {max} bytes")));
    }
    Ok(bytes)
}

fn display_parent(path: &Path) -> String {
    path.parent().unwrap_or(path).display().to_string()
}

/// Reads a prepared folder's marker and receipt.
pub fn read_folder(dir: &Path) -> Result<PreparedFolder> {
    let marker = read_bounded(
        &dir.join(catalog::PREPARED_MARKER),
        64,
        catalog::PREPARED_MARKER,
    )?;
    if marker != MARKER_BYTES {
        return Err(invalid(format!(
            "{} is not a t6-prepare marker",
            dir.join(catalog::PREPARED_MARKER).display()
        )));
    }
    let bytes = read_bounded(
        &dir.join(catalog::PREPARED_RECEIPT),
        MAX_RECEIPT_BYTES,
        catalog::PREPARED_RECEIPT,
    )?;
    Ok(PreparedFolder {
        dir: dir.to_owned(),
        receipt: Receipt::parse(&bytes)?,
        receipt_sha256: util::sha256(&bytes),
    })
}

/// The imported folder, for a launch: missing → `PREPARED_MISSING`; a receipt that
/// is not `complete` → `PREPARED_INCOMPLETE`.
pub fn read_imported(layout: &Layout) -> Result<PreparedFolder> {
    let missing = || {
        Error::new(
            "PREPARED_MISSING",
            format!(
                "No prepared folder is imported in {}. Import one with `nosblox port-assets {} --import <folder>`.",
                layout.assets_dir().display(),
                layout.package
            ),
        )
    };
    match fs::symlink_metadata(layout.assets_dir().join(catalog::PREPARED_MARKER)) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(missing()),
        Err(error) => return Err(error.into()),
    }
    let dir = util::safe_join(
        &layout.data_dir,
        &format!("ports/{}/assets", layout.package),
    )?;
    let folder = read_folder(&dir)?;
    if !folder.receipt.complete() {
        return Err(incomplete(&folder.receipt));
    }
    Ok(folder)
}

fn incomplete(receipt: &Receipt) -> Error {
    Error::new(
        "PREPARED_INCOMPLETE",
        format!(
            "The prepared folder's receipt status is {:?}, not complete. Import a complete folder.",
            receipt.status
        ),
    )
}

/// `port-status` `prepared`: from the receipt only (ports-m4.md JF1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedStatus {
    pub imported: bool,
    pub complete: bool,
    pub seeded: bool,
    pub digest: Option<String>,
    pub dropped: Vec<String>,
}
impl PreparedStatus {
    fn of(receipt: &Receipt) -> Self {
        Self {
            imported: true,
            complete: receipt.complete(),
            seeded: receipt.seeded,
            digest: Some(prepared_digest(receipt)),
            dropped: receipt.dropped_ids(),
        }
    }
}

/// Read-only: never creates or hashes anything but the receipt's own lines. An
/// unreadable or invalid folder reports `imported: false`.
pub fn status(layout: &Layout) -> PreparedStatus {
    let assets = layout.assets_dir();
    if fs::symlink_metadata(&assets).is_err() {
        return PreparedStatus::default();
    }
    util::safe_join(
        &layout.data_dir,
        &format!("ports/{}/assets", layout.package),
    )
    .and_then(|dir| read_folder(&dir))
    .map(|folder| PreparedStatus::of(&folder.receipt))
    .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Tokens, world splice and the drift cross-check

/// A safe relative path below `root`, with the platform's separators.
pub(crate) fn join_rel(root: &Path, rel: &str) -> Result<PathBuf> {
    util::validate_rel(rel)?;
    let mut path = root.to_owned();
    for part in rel.split('/') {
        path.push(part);
    }
    Ok(path)
}

fn text(path: PathBuf) -> Result<String> {
    path.into_os_string()
        .into_string()
        .map_err(|_| Error::new("LAUNCH_PATH", "Session paths must be valid Unicode"))
}

/// Concrete values for the receipt's tokens `{prepared}`, `{game}` and `{session}`.
#[derive(Clone, Copy, Debug)]
pub struct Tokens<'a> {
    pub prepared: &'a Path,
    pub game: &'a Path,
    pub session: &'a Path,
}
impl Tokens<'_> {
    fn root(&self, name: &str) -> Option<&Path> {
        match name {
            "prepared" => Some(self.prepared),
            "game" => Some(self.game),
            "session" => Some(self.session),
            _ => None,
        }
    }
}

/// Names (lower-case first path components) a receipt may not write in the
/// session folder: nosblox's own records and every session file a manifest role names.
pub fn reserved_session_names(port: &Port) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = NOSBLOX_SESSION_NAMES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    let role_files = port
        .roles
        .iter()
        .flat_map(|role| &role.args)
        .filter_map(|arg| arg.strip_prefix("{session_dir}/"));
    let generated = port.generated_files.iter().map(|file| file.path.as_str());
    for rel in role_files.chain(generated) {
        let first = rel.split('/').next().unwrap_or(rel);
        for slot in catalog::SLOTS {
            names.insert(
                first
                    .replace(catalog::SLOT_PLACEHOLDER, slot)
                    .to_ascii_lowercase(),
            );
        }
    }
    names
}

fn flag(value: &str) -> bool {
    value.strip_prefix("--").is_some_and(|name| {
        (1..=64).contains(&name.len())
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    })
}

/// Splices the receipt's `launch.world` (ports-m4.md JF1 "World splice"):
/// `{prepared}`, `{game}` and `{session}` start an element and may be followed by
/// `/<safe relative path>`; flags match `--[a-z0-9-]{1,64}` and may not be one a
/// manifest role sets itself; other elements are plain values without paths.
pub fn expand_world(
    world: &[String],
    tokens: &Tokens,
    reserved: &BTreeSet<String>,
) -> Result<Vec<String>> {
    if world.len() > MAX_WORLD_ARGS {
        return Err(contract(format!(
            "The receipt's world has {} arguments; at most {MAX_WORLD_ARGS}",
            world.len()
        )));
    }
    world
        .iter()
        .map(|element| {
            if element.is_empty()
                || element.len() > MAX_WORLD_ARG_BYTES
                || element.chars().any(char::is_control)
            {
                return Err(contract("The receipt's world has an empty, oversized or control-character argument"));
            }
            if element.starts_with("--") {
                if !flag(element) {
                    return Err(contract(format!(
                        "The receipt's world flag {element:?} is not --[a-z0-9-]{{1,64}}"
                    )));
                }
                if RESERVED_WORLD_FLAGS.contains(&element.as_str()) {
                    return Err(contract(format!(
                        "The receipt's world sets {element}, which the manifest role sets itself"
                    )));
                }
                return Ok(element.clone());
            }
            if let Some(rest) = element.strip_prefix('{') {
                let (name, tail) = rest
                    .split_once('}')
                    .ok_or_else(|| contract(format!("Unclosed token in the receipt's world: {element:?}")))?;
                let root = tokens.root(name).ok_or_else(|| {
                    contract(format!("Unknown token {{{name}}} in the receipt's world"))
                })?;
                if tail.is_empty() {
                    return text(root.to_owned());
                }
                let rel = tail.strip_prefix('/').filter(|rel| !rel.contains(['{', '}'])).ok_or_else(|| {
                    contract(format!("The receipt's world path {element:?} is not {{{name}}}/<path>"))
                })?;
                if name == "session" {
                    let first = rel.split('/').next().unwrap_or(rel).to_ascii_lowercase();
                    if reserved.contains(&first) || first.starts_with(".nosblox-") {
                        return Err(contract(format!(
                            "The receipt's world names {element}, a file nosblox owns in the session folder"
                        )));
                    }
                }
                let path = join_rel(root, rel).map_err(|_| {
                    contract(format!("The receipt's world path {element:?} leaves its folder"))
                })?;
                return text(path);
            }
            if element.contains(['{', '}', '/', '\\', ':']) {
                return Err(contract(format!(
                    "The receipt's world value {element:?} is a path or token outside {{prepared}}, {{game}} and {{session}}"
                )));
            }
            Ok(element.clone())
        })
        .collect()
}

/// The receipt's role for a manifest role (launcher-prepare §5 item 4).
pub fn receipt_role(role: &str) -> Option<&'static str> {
    Some(match role {
        "server" => "server_barrier",
        "client" => "client_barrier",
        "server-lobby-host" => "server_lobby_host",
        "client-lobby-host" => "client_lobby_host",
        "server-identity-only" => "server_identity_only",
        "client-joiner" => "client_joiner",
        "protocol-probe" => "joiner_preflight",
        _ => return None,
    })
}

/// Values a role's arguments are expanded with, shared by the manifest and the
/// receipt so the comparison is exact.
#[derive(Clone, Copy, Debug)]
pub struct RoleValues<'a> {
    pub tokens: Tokens<'a>,
    pub slot: Option<&'a str>,
    pub bind: Option<&'a str>,
}

/// One receipt role argument. `{shutdown_token}` stays a placeholder, as in plans.
fn expand_recipe_arg(arg: &str, values: &RoleValues) -> Result<String> {
    let refuse = || {
        contract(format!(
            "Unknown or misplaced token in the receipt's role argument {arg:?}"
        ))
    };
    match arg {
        "{shutdown_token}" => return Ok(arg.to_owned()),
        "{bind}" => return values.bind.map(str::to_owned).ok_or_else(refuse),
        _ => {}
    }
    let Some(rest) = arg.strip_prefix('{') else {
        return if arg.contains(['{', '}']) {
            Err(refuse())
        } else {
            Ok(arg.to_owned())
        };
    };
    let (name, tail) = rest.split_once('}').ok_or_else(refuse)?;
    let root = values.tokens.root(name).ok_or_else(refuse)?;
    if tail.is_empty() {
        return text(root.to_owned());
    }
    let mut rel = tail.strip_prefix('/').ok_or_else(refuse)?.to_owned();
    if name == "session"
        && let Some(slot) = values.slot
    {
        rel = rel.replace(catalog::SLOT_PLACEHOLDER, slot);
    }
    if rel.contains(['{', '}']) {
        return Err(refuse());
    }
    text(join_rel(root, &rel).map_err(|_| refuse())?)
}

/// SD2 cross-check: the receipt's own recipe for `role`, expanded with the same
/// values, must equal the manifest's expanded arguments and name the same executable.
pub fn check_drift(
    receipt: &Receipt,
    role: &Role,
    expanded: &[String],
    values: &RoleValues,
) -> Result<()> {
    let drift = |detail: String| {
        Error::new(
            "PORT_CONTRACT_DRIFT",
            format!(
                "The prepared folder's receipt disagrees with the manifest for role {}: {detail}. Use a prepared folder made by the pinned BO2Rust.",
                role.id
            ),
        )
    };
    let name = receipt_role(&role.id)
        .ok_or_else(|| drift("the role has no receipt counterpart".into()))?;
    let recipe = receipt
        .launch
        .roles
        .get(name)
        .ok_or_else(|| drift(format!("the receipt has no {name} role")))?;
    let exe = Path::new(&role.exe.path)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    if recipe.exe != exe {
        return Err(drift(format!(
            "the receipt runs {:?}, the manifest {exe:?}",
            recipe.exe
        )));
    }
    let theirs = recipe
        .argv
        .iter()
        .map(|arg| expand_recipe_arg(arg, values))
        .collect::<Result<Vec<_>>>()
        .map_err(|error| drift(error.message))?;
    if let Some(index) = (0..theirs.len().max(expanded.len()))
        .find(|&index| theirs.get(index) != expanded.get(index))
    {
        return Err(drift(format!(
            "argument {index} is {:?} in the receipt and {:?} in the manifest",
            theirs.get(index).map_or("<none>", String::as_str),
            expanded.get(index).map_or("<none>", String::as_str)
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Static client launch members from the receipt

fn under_prepared(key: &str, value: &serde_json::Value, tokens: &Tokens) -> Result<String> {
    value
        .as_str()
        .and_then(|value| value.strip_prefix("{prepared}/"))
        .filter(|rel| !rel.contains(['{', '}']))
        .and_then(|rel| join_rel(tokens.prepared, rel).ok())
        .map(text)
        .transpose()?
        .ok_or_else(|| {
            contract(format!(
                "The receipt's client launch member {key} must be {{prepared}}/<path>"
            ))
        })
}

fn bounded_number(key: &str, value: &serde_json::Value, low: f64, high: f64) -> Result<f64> {
    value
        .as_f64()
        .filter(|number| number.is_finite() && *number > low && *number <= high)
        .ok_or_else(|| {
            contract(format!(
                "The receipt's client launch member {key} must be a number in ({low}, {high}]"
            ))
        })
}

/// The receipt's `launch.client_launch` members the manifest maps from it, each
/// checked and with its tokens expanded: path members under the prepared folder,
/// `prepared_assets` exactly `{root: <prepared>, bo2_root: <game>}`. Any member
/// the manifest does not map is refused.
pub fn client_launch_members(
    receipt: &Receipt,
    keys: &[&str],
    tokens: &Tokens,
) -> Result<BTreeMap<String, serde_json::Value>> {
    let template = receipt
        .launch
        .client_launch
        .as_object()
        .ok_or_else(|| contract("The receipt's client_launch is not an object"))?;
    for (key, value) in template {
        if key == "schema" {
            if value != catalog::LAUNCH_SCHEMA {
                return Err(contract(format!(
                    "The receipt's client_launch schema is not {}",
                    catalog::LAUNCH_SCHEMA
                )));
            }
        } else if !keys.contains(&key.as_str()) {
            return Err(contract(format!(
                "The receipt's client_launch member {key:?} is not in the manifest's launch mapping"
            )));
        }
    }
    let mut members = BTreeMap::new();
    for key in keys {
        let value = template
            .get(*key)
            .ok_or_else(|| contract(format!("The receipt's client_launch has no {key:?}")))?;
        let checked: serde_json::Value = match *key {
            key if catalog::LAUNCH_PATH_FIELDS.contains(&key) => {
                under_prepared(key, value, tokens)?.into()
            }
            "render_scene_format" => {
                let format = value
                    .as_str()
                    .filter(|format| catalog::RENDER_SCENE_FORMATS.contains(format))
                    .ok_or_else(|| {
                        contract("The receipt's render_scene_format is not a known format")
                    })?;
                format.into()
            }
            "weapon_source" => {
                let object = value
                    .as_object()
                    .filter(|object| object.len() == 2 && object.get("kind") == Some(&"zone_install".into()))
                    .ok_or_else(|| {
                        contract("The receipt's weapon_source must be exactly {kind: zone_install, cache_root}")
                    })?;
                let cache = under_prepared(
                    "weapon_source.cache_root",
                    object.get("cache_root").unwrap_or(&serde_json::Value::Null),
                    tokens,
                )?;
                serde_json::json!({"kind": "zone_install", "cache_root": cache})
            }
            "width" | "height" => {
                let pixels = value
                    .as_u64()
                    .filter(|pixels| (1..=16_384).contains(pixels))
                    .ok_or_else(|| contract(format!("The receipt's {key} must be 1..=16384")))?;
                pixels.into()
            }
            "fov" => {
                bounded_number(key, value, 0.0, 179.0)?;
                value.clone()
            }
            "near" | "far" => {
                bounded_number(key, value, 0.0, 1.0e7)?;
                value.clone()
            }
            "prepared_assets" => {
                if *value != serde_json::json!({"root": "{prepared}", "bo2_root": "{game}"}) {
                    return Err(contract(
                        "The receipt's prepared_assets must be exactly {root: {prepared}, bo2_root: {game}}",
                    ));
                }
                serde_json::json!({
                    "root": text(tokens.prepared.to_owned())?,
                    "bo2_root": text(tokens.game.to_owned())?,
                })
            }
            other => {
                return Err(contract(format!(
                    "nosblox does not know how to check client launch member {other:?}"
                )));
            }
        };
        members.insert((*key).to_owned(), checked);
    }
    if let (Some(near), Some(far)) = (
        members.get("near").and_then(serde_json::Value::as_f64),
        members.get("far").and_then(serde_json::Value::as_f64),
    ) && near >= far
    {
        return Err(contract("The receipt's near must be smaller than far"));
    }
    Ok(members)
}

/// Checks a receipt against the manifest without starting anything: the world
/// splice, the static client launch members and every role the receipt mirrors.
pub fn check_contract(port: &Port, receipt: &Receipt, tokens: &Tokens) -> Result<()> {
    let world = expand_world(&receipt.launch.world, tokens, &reserved_session_names(port))?;
    receipt.world_product_sha256("--profile")?;
    receipt.world_product_sha256("--transform")?;
    let launch = port
        .generated_files
        .iter()
        .find(|file| file.schema == catalog::LAUNCH_SCHEMA)
        .ok_or_else(|| contract("The manifest declares no client launch file"))?;
    client_launch_members(receipt, &receipt_keys(&launch.fields), tokens)?;
    for role in &port.roles {
        if receipt_role(&role.id).is_none() {
            continue;
        }
        let slots: &[&str] = if role.id == catalog::SLOT_ROLE {
            &catalog::SLOTS
        } else {
            &["a"]
        };
        for slot in slots {
            let values = RoleValues {
                tokens: *tokens,
                slot: Some(slot),
                bind: Some("127.0.0.1:0"),
            };
            let expanded = expand_role(role, &world, &values)?;
            check_drift(receipt, role, &expanded, &values)?;
        }
    }
    Ok(())
}

/// The manifest launch members whose source is the receipt.
pub fn receipt_keys(fields: &serde_json::Value) -> Vec<&str> {
    fields
        .as_object()
        .map(|object| {
            object
                .iter()
                .filter(|(_, source)| *source == catalog::LAUNCH_RECEIPT_SOURCE)
                .map(|(key, _)| key.as_str())
                .collect()
        })
        .unwrap_or_default()
}

/// A manifest role's arguments with the receipt's tokens' values: `{world}` is the
/// spliced world, `{assets_dir}`, `{game_dir}` and `{session_dir}` are the token
/// roots, `{slot}` and `{bind}` the given values. Other placeholders are refused
/// here: this expansion is for the cross-check and import only.
fn expand_role(role: &Role, world: &[String], values: &RoleValues) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for arg in &role.args {
        match arg.as_str() {
            "{world}" => out.extend(world.iter().cloned()),
            "{shutdown_token}" => out.push(arg.clone()),
            "{bind}" => out.push(
                values
                    .bind
                    .ok_or_else(|| contract("{bind} needs an address"))?
                    .to_owned(),
            ),
            _ => out.push(expand_manifest_arg(arg, values)?),
        }
    }
    Ok(out)
}

fn expand_manifest_arg(arg: &str, values: &RoleValues) -> Result<String> {
    let Some(rest) = arg.strip_prefix('{') else {
        return Ok(arg.to_owned());
    };
    let (name, tail) = rest
        .split_once('}')
        .ok_or_else(|| contract("Unclosed placeholder"))?;
    let token = match name {
        "assets_dir" => "prepared",
        "game_dir" => "game",
        "session_dir" => "session",
        _ => return Err(contract(format!("{{{name}}} has no receipt counterpart"))),
    };
    expand_recipe_arg(&format!("{{{token}}}{tail}"), values)
}

// ---------------------------------------------------------------------------
// `t6-prepare verify` (`t6-prepare-verify/v1` on stdout)

#[derive(Deserialize)]
struct VerifyReport {
    schema: String,
    status: String,
    install: String,
    #[serde(default)]
    unsupported: Vec<serde_json::Value>,
    #[serde(default)]
    mismatches: Vec<VerifyMismatch>,
}
#[derive(Deserialize)]
struct VerifyMismatch {
    path: serde_json::Value,
}

fn listed(items: Vec<String>, total: usize) -> String {
    let mut text = items.join(", ");
    if total > items.len() {
        text.push_str(&format!(" and {} more", total - items.len()));
    }
    text
}

/// Maps a `t6-prepare verify` run to nosblox's codes. Exit 0 complete, 3
/// incomplete, 1 failure; a failure anywhere wins. Only relative paths are
/// reported, never hashes or the tool's own error text.
pub fn verify_result(code: u32, stdout: &[u8]) -> Result<()> {
    let report: Option<VerifyReport> = serde_json::from_slice(stdout)
        .ok()
        .filter(|report: &VerifyReport| report.schema == VERIFY_SCHEMA);
    let mismatches = report.as_ref().map_or(0, |report| report.mismatches.len());
    if code == 1 || mismatches > 0 {
        let paths: Vec<String> = report
            .as_ref()
            .map(|report| {
                report
                    .mismatches
                    .iter()
                    .filter_map(|mismatch| mismatch.path.as_str())
                    .filter(|path| util::validate_rel(path).is_ok())
                    .take(LISTED_PATHS)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let detail = if paths.is_empty() {
            "no file list".to_owned()
        } else {
            listed(paths, mismatches)
        };
        return Err(Error::new(
            "PREPARED_VERIFY_FAILED",
            format!(
                "t6-prepare verify found differences from the receipt or the Black Ops 2 folder: {detail} (exit {code})"
            ),
        ));
    }
    let status = report.as_ref().map(|report| report.status.as_str());
    if code == 3 || status == Some("incomplete") {
        let unsupported: Vec<String> = report
            .as_ref()
            .map(|report| {
                report
                    .unsupported
                    .iter()
                    .filter_map(|id| id.as_str())
                    .filter(|id| printable(id, 128))
                    .take(LISTED_PATHS)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        return Err(Error::new(
            "PREPARED_INCOMPLETE",
            format!(
                "t6-prepare verify reports an incomplete folder (unsupported: {}; exit {code}). Import a complete one.",
                if unsupported.is_empty() {
                    "not listed".to_owned()
                } else {
                    unsupported.join(", ")
                }
            ),
        ));
    }
    match &report {
        Some(report) if code == 0 && report.status == "complete" && report.install == "checked" => {
            Ok(())
        }
        _ => Err(Error::new(
            "PREPARED_VERIFY_FAILED",
            format!(
                "t6-prepare verify exited with {code} without a complete, install-checked {VERIFY_SCHEMA} report"
            ),
        )),
    }
}

/// `prepare-verify`'s arguments: only `{assets_dir}` and `{game_dir}` exist for it.
pub(crate) fn verify_args(role: &Role, assets: &Path, game: &Path) -> Result<Vec<String>> {
    role.args
        .iter()
        .map(|arg| match arg.as_str() {
            "{assets_dir}" => text(assets.to_owned()),
            "{game_dir}" => text(game.to_owned()),
            _ if arg.contains(['{', '}']) => Err(contract(format!(
                "{VERIFY_ROLE} may use only {{assets_dir}} and {{game_dir}}, not {arg:?}"
            ))),
            _ => Ok(arg.clone()),
        })
        .collect()
}

pub(crate) fn verify_role(port: &Port) -> Result<&Role> {
    port.roles
        .iter()
        .find(|role| role.id == VERIFY_ROLE)
        .ok_or_else(|| contract(format!("The manifest has no {VERIFY_ROLE} role")))
}

// ---------------------------------------------------------------------------
// Import

/// One entry of the source folder, in creation order (parents first).
struct Entry {
    rel: String,
    /// `None` for a folder.
    size: Option<u64>,
}

/// Import bounds and the verify time limit; [`Default`] is the specification's.
#[derive(Clone, Copy, Debug)]
pub struct ImportOptions {
    pub verify_timeout: Duration,
    /// Most files, and separately most folders, a source may hold.
    pub max_files: u64,
    pub max_bytes: u64,
}
impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            verify_timeout: DEFAULT_VERIFY_TIMEOUT,
            max_files: MAX_IMPORT_FILES,
            max_bytes: MAX_IMPORT_BYTES,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub package: String,
    pub prepared: PreparedStatus,
    /// Old copies that could not be removed now; the next import removes them.
    #[serde(skip)]
    pub leftovers: Vec<PathBuf>,
}

fn source_error(message: impl Into<String>) -> Error {
    Error::new("PREPARED_SOURCE", message)
}

/// The nearest existing ancestor, canonicalised, plus the rest of the path.
fn resolved(path: &Path) -> Result<PathBuf> {
    for ancestor in path.ancestors() {
        if fs::symlink_metadata(ancestor).is_ok() {
            let rest = path.strip_prefix(ancestor).unwrap_or(Path::new(""));
            return Ok(ancestor.canonicalize()?.join(rest));
        }
    }
    Ok(path.to_owned())
}

fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// The source folder: absolute, no link or junction on the way, outside any git
/// work tree (which keeps BO2Rust's `private/` out), the Black Ops 2 folder and
/// the nosblox data folder.
fn checked_source(source: &Path, game: &Path, data_dir: &Path) -> Result<PathBuf> {
    if !source.is_absolute() {
        return Err(source_error(format!(
            "{} is not an absolute folder",
            source.display()
        )));
    }
    match fs::symlink_metadata(source) {
        Ok(metadata) if metadata.is_dir() => {}
        _ => {
            return Err(source_error(format!(
                "{} is not a folder",
                source.display()
            )));
        }
    }
    for ancestor in source.ancestors() {
        util::reject_link(ancestor).map_err(|_| {
            source_error(format!(
                "{} is a link or junction; links are refused",
                ancestor.display()
            ))
        })?;
    }
    let canonical = source.canonicalize()?;
    for ancestor in canonical.ancestors() {
        if fs::symlink_metadata(ancestor.join(".git")).is_ok() {
            return Err(source_error(format!(
                "{} is inside a git work tree ({}); copy the prepared folder outside it first",
                source.display(),
                ancestor.display()
            )));
        }
    }
    if overlaps(&canonical, &game.canonicalize()?) {
        return Err(source_error(
            "The prepared folder and the Black Ops 2 folder must not contain each other",
        ));
    }
    if overlaps(&canonical, &resolved(data_dir)?) {
        return Err(source_error(
            "The prepared folder and the nosblox data folder must not contain each other",
        ));
    }
    Ok(canonical)
}

/// Every entry below `root`, bounded; links, junctions and special files refused.
fn census(root: &Path, options: &ImportOptions) -> Result<Vec<Entry>> {
    let mut entries = Vec::new();
    let (mut files, mut dirs, mut bytes) = (0u64, 0u64, 0u64);
    let mut pending = vec![String::new()];
    while let Some(dir) = pending.pop() {
        let path = if dir.is_empty() {
            root.to_owned()
        } else {
            join_rel(root, &dir)?
        };
        let mut names = Vec::new();
        for entry in fs::read_dir(&path)? {
            let name = entry?.file_name();
            let name = name.to_str().ok_or_else(|| {
                source_error(format!("A name in {} is not valid Unicode", path.display()))
            })?;
            names.push(name.to_owned());
        }
        names.sort();
        for name in names {
            let rel = if dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            };
            util::validate_rel(&rel)
                .map_err(|_| source_error(format!("{rel:?} is not a safe file name")))?;
            let child = join_rel(root, &rel)?;
            let metadata = fs::symlink_metadata(&child)?;
            util::reject_link(&child).map_err(|_| {
                source_error(format!("{rel} is a link or junction; links are refused"))
            })?;
            if metadata.is_dir() {
                dirs += 1;
                entries.push(Entry {
                    rel: rel.clone(),
                    size: None,
                });
                pending.push(rel);
            } else if metadata.is_file() {
                files += 1;
                bytes = bytes.saturating_add(metadata.len());
                entries.push(Entry {
                    rel,
                    size: Some(metadata.len()),
                });
            } else {
                return Err(source_error(format!(
                    "{rel} is not a regular file or folder"
                )));
            }
            if files > options.max_files || dirs > options.max_files {
                return Err(Error::new(
                    "PREPARED_TOO_LARGE",
                    format!(
                        "The prepared folder has more than {} files or folders",
                        options.max_files
                    ),
                ));
            }
            if bytes > options.max_bytes {
                return Err(Error::new(
                    "PREPARED_TOO_LARGE",
                    format!(
                        "The prepared folder holds more than {} bytes",
                        options.max_bytes
                    ),
                ));
            }
        }
    }
    Ok(entries)
}

/// Copies exactly the census into `dest` (which exists and is empty), flushing each file.
fn copy_tree(source: &Path, dest: &Path, entries: &[Entry]) -> Result<()> {
    for entry in entries {
        let from = join_rel(source, &entry.rel)?;
        let to = join_rel(dest, &entry.rel)?;
        let Some(size) = entry.size else {
            fs::create_dir(&to)?;
            continue;
        };
        util::reject_link(&from)
            .map_err(|_| source_error(format!("{} became a link during the copy", entry.rel)))?;
        let mut input = fs::File::open(&from)?;
        let metadata = input.metadata()?;
        if !metadata.is_file() || metadata.len() != size {
            return Err(source_error(format!(
                "{} changed during the copy",
                entry.rel
            )));
        }
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&to)?;
        let copied = std::io::copy(&mut (&mut input).take(size + 1), &mut output)?;
        if copied != size {
            return Err(source_error(format!(
                "{} changed during the copy",
                entry.rel
            )));
        }
        output.flush()?;
        output.sync_all()?;
    }
    Ok(())
}

/// Directory rename with a bounded retry for transient sharing violations.
pub(crate) fn rename_dir(from: &Path, to: &Path) -> Result<()> {
    let mut attempt = 0;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) if attempt < 20 && matches!(error.raw_os_error(), Some(5 | 32 | 33)) => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(error) => {
                return Err(Error::new(
                    "IO",
                    format!(
                        "Cannot move {} to {}: {error}",
                        from.display(),
                        to.display()
                    ),
                ));
            }
        }
    }
}

pub(crate) fn remove_tree(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(Error::new(
            "CLEANUP_FAILED",
            format!("Could not remove {}: {error}", path.display()),
        )),
    }
}

/// Removes a failed import's copy; a removal failure is added to the error.
fn discard(path: &Path, error: Error) -> Error {
    match remove_tree(path) {
        Ok(()) => error,
        Err(cleanup) => Error::new(
            error.code,
            format!("{}; {cleanup}; the next import removes it", error.message),
        ),
    }
}

/// `.import-<id>`, `.ready-<id>` and `.trash-<id>` folders of earlier imports.
pub(crate) fn import_leftovers(port_dir: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut found = Vec::new();
    let entries = match fs::read_dir(port_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(found),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        for prefix in [".import-", ".ready-", ".trash-"] {
            if name.strip_prefix(prefix).is_some_and(|id| {
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit() || b == b'-')
            }) {
                found.push((prefix.to_owned(), entry.path()));
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Finishes or undoes an import a crash interrupted, then removes every leftover.
/// With `assets` missing, a verified `.ready-<id>` copy is moved into place (the
/// import had passed verify); otherwise the old folder in `.trash-<id>` returns.
/// Returns the leftovers it could not remove.
pub fn recover(layout: &Layout) -> Result<Vec<PathBuf>> {
    let port_dir = layout.data_dir.join("ports").join(&layout.package);
    let leftovers = import_leftovers(&port_dir)?;
    let assets = layout.assets_dir();
    if fs::symlink_metadata(&assets).is_err() {
        let of = |kind: &str| -> Vec<&PathBuf> {
            leftovers
                .iter()
                .filter(|(prefix, _)| prefix == kind)
                .map(|(_, path)| path)
                .collect()
        };
        match (of(".ready-").as_slice(), of(".trash-").as_slice()) {
            ([ready], _) => rename_dir(ready, &assets)?,
            ([], [trash]) => rename_dir(trash, &assets)?,
            _ => {}
        }
    }
    let mut kept = Vec::new();
    for (_, path) in import_leftovers(&port_dir)? {
        if remove_tree(&path).is_err() {
            kept.push(path);
        }
    }
    Ok(kept)
}

/// `nosblox port-assets <package> --import <source>` (ports-m4.md JF1).
pub fn import(
    package: &Package,
    data_dir: &Path,
    source: &Path,
    game_dir: Option<&Path>,
    options: &ImportOptions,
) -> Result<ImportReport> {
    import_with(
        package,
        data_dir,
        source,
        game_dir,
        options,
        &mut |_| Ok(()),
    )
}

/// [`import`] with a test hook called at `copied`, `verified`, `moved-old` and
/// `swapped`. A hook error returns at once without any cleanup, as a crash at
/// that point would; [`recover`] then restores a consistent `assets` folder.
pub fn import_with(
    package: &Package,
    data_dir: &Path,
    source: &Path,
    game_dir: Option<&Path>,
    options: &ImportOptions,
    hook: &mut dyn FnMut(&str) -> Result<()>,
) -> Result<ImportReport> {
    let port = session::port_of(package)?;
    let layout = Layout::new(data_dir, &package.id)?;
    let game = session::checked_game_dir(game_dir)?;
    let source = checked_source(source, &game, data_dir)?;
    // Refusals before anything is written: marker, receipt, status, bounds, contract.
    let folder = read_folder(&source)?;
    if !folder.receipt.complete() {
        return Err(incomplete(&folder.receipt));
    }
    let entries = census(&source, options)?;
    let assets = layout.assets_dir();
    let session_probe = layout.sessions_dir().join("import-check");
    let tokens = Tokens {
        prepared: &assets,
        game: &game,
        session: &session_probe,
    };
    check_contract(port, &folder.receipt, &tokens)?;
    let role = verify_role(port)?;
    let record = session::read_runtime(&layout, port)?;
    let runtime_dir = session::verify_outputs(&layout, &record)?;
    session::check_runtime_blocklist(
        data_dir,
        &record
            .outputs
            .iter()
            .map(|output| session::output_artifact(port, output))
            .collect::<Vec<_>>(),
    )?;
    let exe = join_rel(&runtime_dir, &role.exe.path)?;

    let port_dir = layout.data_dir.join("ports").join(&layout.package);
    fs::create_dir_all(&port_dir)?;
    crate::cache::reject_link_chain(&port_dir)?;
    let _lock = util::installation_lock(&port_dir)?;
    if let Some(id) = session::running_session(&layout)? {
        return Err(Error::new(
            "SESSION_RUNNING",
            format!(
                "Session {id} is running from the prepared folder; stop it with `nosblox stop {}` first",
                layout.package
            ),
        ));
    }
    let mut leftovers = recover(&layout)?;

    let id = util::unique_id();
    let staged = port_dir.join(format!(".import-{id}"));
    fs::create_dir(&staged)?;
    if let Err(error) = copy_tree(&source, &staged, &entries) {
        return Err(discard(&staged, error));
    }
    hook("copied")?;
    // The copy itself must be complete and pass verify before it replaces anything.
    let checked = read_folder(&staged).and_then(|copy| {
        if copy.receipt.complete() {
            check_contract(port, &copy.receipt, &tokens)
        } else {
            Err(incomplete(&copy.receipt))
        }
    });
    if let Err(error) = checked {
        return Err(discard(&staged, error));
    }
    if let Err(error) = run_verify(
        data_dir,
        package,
        &exe,
        role,
        &staged,
        &game,
        options.verify_timeout,
    ) {
        return Err(discard(&staged, error));
    }
    let ready = port_dir.join(format!(".ready-{id}"));
    if let Err(error) = rename_dir(&staged, &ready) {
        return Err(discard(&staged, error));
    }
    hook("verified")?;

    let trash = port_dir.join(format!(".trash-{id}"));
    let had_old = fs::symlink_metadata(&assets).is_ok();
    if had_old && let Err(error) = rename_dir(&assets, &trash) {
        return Err(discard(&ready, error));
    }
    hook("moved-old")?;
    if let Err(error) = rename_dir(&ready, &assets) {
        if had_old && let Err(undo) = rename_dir(&trash, &assets) {
            return Err(Error::new(
                error.code,
                format!(
                    "{}; restoring the old folder also failed ({undo}); the next import restores it",
                    error.message
                ),
            ));
        }
        return Err(discard(&ready, error));
    }
    hook("swapped")?;
    if had_old && remove_tree(&trash).is_err() {
        leftovers.push(trash);
    }
    let imported = read_folder(&assets)?;
    Ok(ImportReport {
        package: package.id.clone(),
        prepared: PreparedStatus::of(&imported.receipt),
        leftovers,
    })
}

fn run_verify(
    data_dir: &Path,
    package: &Package,
    exe: &Path,
    role: &Role,
    folder: &Path,
    game: &Path,
    timeout: Duration,
) -> Result<()> {
    let args: Vec<std::ffi::OsString> = verify_args(role, folder, game)?
        .into_iter()
        .map(Into::into)
        .collect();
    let work = runtime::WorkDir::new(data_dir, package)?;
    let run = runtime::run_tool(
        exe,
        &args,
        &crate::supervisor::game_environment()?,
        work.path(),
        timeout,
        MAX_VERIFY_STDOUT,
    );
    work.remove()?;
    let run = run.map_err(|error| {
        Error::new(
            "PREPARED_VERIFY_FAILED",
            format!("t6-prepare verify did not finish: {}", error.message),
        )
    })?;
    verify_result(run.code, &run.stdout)
}
