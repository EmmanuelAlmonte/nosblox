//! The curated catalog, "nosblox picks" (hub-redesign.md 3.2-3.4, 4.2-4.4 and D7a;
//! backlog HX9), and the data behind the Updates view (HX14).
//!
//! The catalog is curator-side data in `registry/catalog/` (layout:
//! `registry/catalog/README.md`), shipped with the app like `manifests/`. A record
//! here is never a field a package sets about itself, and never a verdict: a review
//! record says who looked at which exact hash on which date and what they read; a
//! revocation says which hash, why, when and who. Nothing here reaches a network,
//! and nothing here writes: an update is the existing remove and install path.
use crate::catalog::{EntryKind, Kind, Package, Platform};
use crate::deploy::{Engine, State as LedgerState};
use crate::ports::{release, runtime};
use crate::{Error, Result, util};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// The catalog folder, relative to the catalog directory (`--catalog-dir`).
pub const CATALOG_DIR: &str = "registry/catalog";
pub const INDEX_FILE: &str = "index.json";
pub const README_FILE: &str = "README.md";
pub const ENTRY_FILE: &str = "entry.json";
pub const REVIEWS_FILE: &str = "reviews.json";
pub const REVOCATIONS_FILE: &str = "revocations.json";
/// Manifests of pins other than the current one live in `<id>/pins/`.
pub const PINS_DIR: &str = "pins";
pub const INDEX_SCHEMA: &str = "nosblox-catalog/v1";
pub const ENTRY_SCHEMA: &str = "nosblox-catalog-entry/v1";
pub const REVIEWS_SCHEMA: &str = "nosblox-catalog-reviews/v1";
pub const REVOCATIONS_SCHEMA: &str = "nosblox-catalog-revocations/v1";
pub const UPDATES_SCHEMA: &str = "nosblox-updates/v1";
pub const VIEW_SCHEMA: &str = "nosblox-catalog-view/v1";

pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
pub const MAX_ENTRIES: usize = 256;
pub const MAX_RELEASES: usize = 64;
pub const MAX_PIN_ARTIFACTS: usize = 32;
pub const MAX_HISTORY: usize = 64;
pub const MAX_REVIEWS: usize = 1024;
pub const MAX_REVOCATIONS: usize = 1024;
pub const MAX_VERSION_CHARS: usize = 64;
pub const MAX_PERSON_CHARS: usize = 256;
pub const MAX_TEXT_CHARS: usize = 1024;
pub const MAX_TITLE_CHARS: usize = 120;
/// Bounded scan of `<data>/ports/*/runtime/*` for installed port builds.
pub const MAX_RUNTIME_SCAN: usize = 256;
/// `nosblox catalog list` and `nosblox catalog show` are subcommands; no entry may
/// take their names.
pub const RESERVED_IDS: [&str; 4] = ["list", "show", "check-records", "import-records"];
/// The two entries shipped before the catalog existed. Only they may be recorded
/// without the candidate-to-listed history (hub-redesign.md D2); every later entry
/// enters as `candidate`.
pub const PRE_CATALOG_ENTRIES: [&str; 2] = ["skycraft", "bo2rust"];

/// Entry lifecycle (hub-redesign.md 3.3), kept per release record: a new upstream
/// release is its own `update-pending` record and never replaces a listed pin.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Candidate,
    Evaluated,
    Pinned,
    Listed,
    UpdatePending,
    Revoked,
}
pub const STATES: [&str; 6] = [
    "candidate",
    "evaluated",
    "pinned",
    "listed",
    "update-pending",
    "revoked",
];
impl State {
    pub const ALL: [Self; 6] = [
        Self::Candidate,
        Self::Evaluated,
        Self::Pinned,
        Self::Listed,
        Self::UpdatePending,
        Self::Revoked,
    ];
    pub fn as_str(self) -> &'static str {
        STATES[Self::ALL
            .iter()
            .position(|state| *state == self)
            .unwrap_or(0)]
    }
    /// A pinned release: it names a manifest and its exact artifact hashes.
    pub fn is_pin(self) -> bool {
        matches!(self, Self::Pinned | Self::Listed | Self::Revoked)
    }
}
/// The transitions of hub-redesign.md 3.3, and no others:
/// `candidate -> evaluated -> pinned -> listed -> (update-pending -> pinned) -> revoked`.
pub const TRANSITIONS: [(State, State); 6] = [
    (State::Candidate, State::Evaluated),
    (State::Evaluated, State::Pinned),
    (State::Pinned, State::Listed),
    (State::Listed, State::UpdatePending),
    (State::UpdatePending, State::Pinned),
    (State::Listed, State::Revoked),
];
pub fn transition_allowed(from: State, to: State) -> bool {
    TRANSITIONS.contains(&(from, to))
}
/// A release record starts as a candidate (a new entry) or as an update-pending
/// record (a newer upstream release of a listed entry).
pub const ENTRY_STATES: [State; 2] = [State::Candidate, State::UpdatePending];

/// What a reviewer read (closed list; hub-redesign.md 4.2).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum ReadItem {
    UpstreamIdentity,
    MaintainerSignals,
    InstallScripts,
    BuildScripts,
    CapabilityReport,
    DiffSinceLastReview,
    Licence,
}
pub const READ_ITEMS: [&str; 7] = [
    "upstream-identity",
    "maintainer-signals",
    "install-scripts",
    "build-scripts",
    "capability-report",
    "diff-since-last-review",
    "licence",
];
/// Words a catalog record may never use (hub-redesign.md 4.3), matched as whole
/// words in every string of every catalog file, case-insensitively. `malware-free`
/// and `virus-free` are matched with or without the hyphen.
pub const VERDICT_WORDS: [&str; 9] = [
    "safe",
    "secure",
    "malware-free",
    "virus-free",
    "clean",
    "trusted",
    "certified",
    "guaranteed",
    "sandboxed",
];

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pub schema: String,
    /// Entry ids in display order; each is one folder.
    pub entries: Vec<String>,
}

/// One entry's curator record (`<id>/entry.json`).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EntryRecord {
    pub schema: String,
    pub id: String,
    /// Listing data for entries whose manifests are all schema v1 (no `entry_kind`,
    /// `title`, `summary` or `platforms` of their own). Refused when any pin is v2.
    #[serde(default)]
    pub display_kind: Option<EntryKind>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub platforms: Vec<Platform>,
    /// Curator note: how the entry got its state. Never a verdict.
    #[serde(default)]
    pub note: Option<String>,
    /// The version of the listed pin nosblox offers now.
    #[serde(default)]
    pub current: Option<String>,
    pub releases: Vec<Release>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub version: String,
    pub state: State,
    /// Pins only: `manifests/<id>.json` for the current pin, otherwise
    /// `registry/catalog/<id>/pins/<file>.json`.
    #[serde(default)]
    pub manifest: Option<String>,
    /// Pins only: exactly the artifact pins of the manifest, by id and SHA-256.
    #[serde(default)]
    pub artifacts: Vec<PinnedHash>,
    /// Pins of a source build only: the manifest's `port.runtime.rev`.
    #[serde(default)]
    pub source_rev: Option<String>,
    #[serde(default)]
    pub pinned_by: Option<String>,
    #[serde(default)]
    pub pinned_on: Option<String>,
    /// Where the pin's who and when come from (a commit, a doc).
    #[serde(default)]
    pub evidence: Option<String>,
    /// Releases not yet pinned: who recorded this upstream release, and when.
    #[serde(default)]
    pub noted_by: Option<String>,
    #[serde(default)]
    pub noted_on: Option<String>,
    #[serde(default)]
    pub upstream_url: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    /// A revoked pin with no revoked hash (a source build) says why here.
    #[serde(default)]
    pub revocation: Option<ReleaseRevocation>,
    #[serde(default)]
    pub history: Vec<HistoryItem>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PinnedHash {
    pub id: String,
    pub sha256: String,
    /// Schema v1 artifacts only (v2 release artifacts carry their own).
    #[serde(default)]
    pub acquired_by: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryItem {
    pub state: State,
    pub on: String,
    pub by: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReleaseRevocation {
    pub reason: String,
    pub on: String,
    pub by: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewsFile {
    pub schema: String,
    pub reviews: Vec<Review>,
}

/// D7a: who looked at which exact artifact hash on which date, and what they read.
/// An opinion with a date, not a guarantee.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub sha256: String,
    pub reviewer: String,
    pub on: String,
    pub read: Vec<ReadItem>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RevocationsFile {
    pub schema: String,
    pub revocations: Vec<HashRevocation>,
}

/// A bundled revocation: blocks install, replay and every launch of this exact
/// hash; uninstall, restore and repair-rollback stay available.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HashRevocation {
    pub sha256: String,
    pub reason: String,
    pub on: String,
    pub by: String,
}

/// One validated entry with its loaded pin manifests.
#[derive(Clone, Debug)]
pub struct Entry {
    pub record: EntryRecord,
    /// Pin manifests by release version.
    pub manifests: BTreeMap<String, Package>,
    pub reviews: Vec<Review>,
    pub revocations: Vec<HashRevocation>,
}

/// The whole validated catalog, in index order.
#[derive(Clone, Debug)]
pub struct Catalog {
    pub entries: Vec<Entry>,
    pub curators: crate::curator::Curators,
    pub records: crate::curator::Records,
    pub records_present: bool,
}

fn invalid(message: impl Into<String>) -> Error {
    Error::new("INVALID_CATALOG", message)
}

fn text(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.chars().count() <= max
        && value.trim() == value
        && !value.chars().any(char::is_control)
}
fn person(value: &str) -> bool {
    text(value, MAX_PERSON_CHARS)
}
fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 80
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
/// `YYYY-MM-DD` with a plausible month and day.
pub fn iso_date(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || !bytes.iter().enumerate().all(|(i, b)| {
            if matches!(i, 4 | 7) {
                *b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return false;
    }
    let number = |range: std::ops::Range<usize>| value[range].parse::<u32>().unwrap_or(0);
    (1..=12).contains(&number(5..7)) && (1..=31).contains(&number(8..10))
}
pub(crate) fn https_url(value: &str) -> bool {
    if value.chars().count() > 4096
        || value
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
    {
        return false;
    }
    let Some(rest) = value.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty()
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.as_bytes()[0].is_ascii_alphanumeric()
                && label.as_bytes()[label.len() - 1].is_ascii_alphanumeric()
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// The first verdict word in `value`, if any (whole words, any case).
pub fn verdict_word(value: &str) -> Option<&'static str> {
    let lower = value.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    for (index, word) in words.iter().enumerate() {
        let next = words.get(index + 1).copied();
        for verdict in VERDICT_WORDS {
            let hit = match verdict.split_once('-') {
                Some((first, second)) => {
                    (*word == first && next == Some(second)) || *word == verdict.replace('-', "")
                }
                None => *word == verdict,
            };
            if hit {
                return Some(verdict);
            }
        }
    }
    None
}

/// Every string of a catalog file, recursively: no UNRESOLVED and no verdict word.
fn check_strings(value: &Value) -> Result<()> {
    match value {
        Value::String(s) => {
            if s.contains("UNRESOLVED") {
                return Err(Error::new(
                    "UNRESOLVED",
                    "A catalog record contains UNRESOLVED",
                ));
            }
            if let Some(word) = verdict_word(s) {
                return Err(Error::new(
                    "VERDICT_WORDS_FORBIDDEN",
                    format!(
                        "Catalog records name checks, never conclusions; refused word {word:?}"
                    ),
                ));
            }
            Ok(())
        }
        Value::Array(items) => items.iter().try_for_each(check_strings),
        Value::Object(object) => {
            for (key, child) in object {
                check_strings(&Value::String(key.clone()))?;
                check_strings(child)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn read_record<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_BYTES {
        return Err(invalid(format!(
            "{} must be a regular file of at most 1 MiB",
            path.display()
        )));
    }
    util::reject_link(path)?;
    let value: Value = util::read_json(path)
        .map_err(|error| invalid(format!("{}: {}", path.display(), error.message)))?;
    check_strings(&value)?;
    serde_json::from_value(value).map_err(|error| invalid(format!("{}: {error}", path.display())))
}

fn is_missing(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.into()),
    }
}

/// Lists a directory's children by name, refusing links and anything that is
/// neither a plain file nor a plain folder.
fn children(dir: &Path, max: usize) -> Result<Vec<(String, bool)>> {
    util::reject_link(dir)?;
    let mut items = Vec::new();
    for item in fs::read_dir(dir)? {
        let item = item?;
        if items.len() >= max {
            return Err(invalid(format!("{} holds too many items", dir.display())));
        }
        let name = item
            .file_name()
            .into_string()
            .map_err(|_| invalid("Catalog names must be UTF-8"))?;
        let kind = fs::symlink_metadata(item.path())?;
        if kind.file_type().is_symlink() || !(kind.is_file() || kind.is_dir()) {
            return Err(invalid(format!("{name}: links are refused")));
        }
        items.push((name, kind.is_dir()));
    }
    items.sort();
    Ok(items)
}

impl Catalog {
    /// Loads and validates `<catalog_dir>/registry/catalog/`. `None` when the folder
    /// does not exist (fixture catalog directories hold only `manifests/`).
    pub fn load(catalog_dir: &Path) -> Result<Option<Self>> {
        let root = catalog_dir.join(CATALOG_DIR);
        if is_missing(&root)? {
            return Ok(None);
        }
        if !fs::symlink_metadata(&root)?.is_dir() {
            return Err(invalid("registry/catalog must be a folder"));
        }
        let index: Index = read_record(&root.join(INDEX_FILE))?;
        if index.schema != INDEX_SCHEMA {
            return Err(invalid(format!("index.json schema must be {INDEX_SCHEMA}")));
        }
        if index.entries.is_empty() || index.entries.len() > MAX_ENTRIES {
            return Err(invalid("The index lists 1 to 256 entries"));
        }
        let mut ids = BTreeSet::new();
        for id in &index.entries {
            if !identifier(id) || RESERVED_IDS.contains(&id.as_str()) {
                return Err(invalid(format!("Invalid or reserved entry id {id:?}")));
            }
            if !ids.insert(id.as_str()) {
                return Err(invalid(format!("Duplicate entry id {id:?}")));
            }
        }
        let mut folders = BTreeSet::new();
        for (name, is_dir) in children(&root, MAX_ENTRIES + 4)? {
            match (name.as_str(), is_dir) {
                (INDEX_FILE | README_FILE | "curators.json" | "records.json", false) => {}
                (_, true) => {
                    folders.insert(name);
                }
                _ => return Err(invalid(format!("Unknown catalog file {name:?}"))),
            }
        }
        if folders.iter().map(String::as_str).collect::<BTreeSet<_>>() != ids {
            return Err(invalid(
                "Each index entry needs exactly one folder, and each folder an index entry",
            ));
        }
        let entries = index
            .entries
            .iter()
            .map(|id| Entry::load(catalog_dir, id))
            .collect::<Result<Vec<_>>>()?;
        let curators = crate::curator::load_curators(&root.join("curators.json"))?;
        let records_present = !is_missing(&root.join("records.json"))?;
        let records = crate::curator::read(&root.join("records.json"))
            .map_err(|e| invalid(e.message))?
            .unwrap_or_default();
        let catalog = Self {
            entries,
            curators,
            records,
            records_present,
        };
        crate::curator::validate_bundle(&catalog)?;
        let signed = crate::curator::bundled_revoked_hashes(&catalog);
        for entry in &catalog.entries {
            entry.coherence(&signed)?;
        }
        Ok(Some(catalog))
    }

    /// Official artifact URLs for one exact pin, across v1 and v2 manifests.
    pub fn pin_urls(&self, hash: &str) -> Vec<&str> {
        self.entries
            .iter()
            .flat_map(|e| e.manifests.values())
            .flat_map(|p| {
                p.artifacts
                    .iter()
                    .filter(|a| a.sha256 == hash)
                    .map(|a| a.source_url.as_str())
                    .chain(
                        p.release
                            .iter()
                            .flat_map(|r| &r.artifacts)
                            .filter(|a| a.sha256 == hash)
                            .map(|a| a.source_url.as_str()),
                    )
            })
            .collect()
    }

    pub fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.record.id == id)
    }

    /// The bundled revocation of `sha256`, with its entry id.
    pub fn revocation(&self, sha256: &str) -> Option<(&str, &HashRevocation)> {
        self.entries.iter().find_map(|entry| {
            entry
                .revocation(sha256)
                .map(|record| (entry.record.id.as_str(), record))
        })
    }
}

impl Entry {
    fn load(catalog_dir: &Path, id: &str) -> Result<Self> {
        let folder = catalog_dir.join(CATALOG_DIR).join(id);
        let mut pin_files = BTreeSet::new();
        let mut has_entry = false;
        for (name, is_dir) in children(&folder, 8)? {
            match (name.as_str(), is_dir) {
                (ENTRY_FILE, false) => has_entry = true,
                (REVIEWS_FILE | REVOCATIONS_FILE, false) => {}
                (PINS_DIR, true) => {
                    for (pin, pin_is_dir) in children(&folder.join(PINS_DIR), MAX_RELEASES)? {
                        if pin_is_dir || !pin.ends_with(".json") {
                            return Err(invalid(format!("{id}/pins holds only .json manifests")));
                        }
                        pin_files.insert(format!("{CATALOG_DIR}/{id}/{PINS_DIR}/{pin}"));
                    }
                }
                _ => return Err(invalid(format!("Unknown file {id}/{name}"))),
            }
        }
        if !has_entry {
            return Err(invalid(format!("{id}/entry.json is missing")));
        }
        let record: EntryRecord = read_record(&folder.join(ENTRY_FILE))?;
        let reviews = match is_missing(&folder.join(REVIEWS_FILE))? {
            true => Vec::new(),
            false => {
                let file: ReviewsFile = read_record(&folder.join(REVIEWS_FILE))?;
                if file.schema != REVIEWS_SCHEMA {
                    return Err(invalid(format!(
                        "reviews.json schema must be {REVIEWS_SCHEMA}"
                    )));
                }
                file.reviews
            }
        };
        let revocations = match is_missing(&folder.join(REVOCATIONS_FILE))? {
            true => Vec::new(),
            false => {
                let file: RevocationsFile = read_record(&folder.join(REVOCATIONS_FILE))?;
                if file.schema != REVOCATIONS_SCHEMA {
                    return Err(invalid(format!(
                        "revocations.json schema must be {REVOCATIONS_SCHEMA}"
                    )));
                }
                file.revocations
            }
        };
        let mut entry = Self {
            record,
            manifests: BTreeMap::new(),
            reviews,
            revocations,
        };
        entry.validate(catalog_dir, id, &pin_files)?;
        Ok(entry)
    }

    fn validate(
        &mut self,
        catalog_dir: &Path,
        id: &str,
        pin_files: &BTreeSet<String>,
    ) -> Result<()> {
        let record = &self.record;
        if record.schema != ENTRY_SCHEMA {
            return Err(invalid(format!("entry.json schema must be {ENTRY_SCHEMA}")));
        }
        if record.id != id {
            return Err(invalid(format!(
                "entry.json id {:?} is not its folder {id:?}",
                record.id
            )));
        }
        if record
            .note
            .as_deref()
            .is_some_and(|note| !text(note, MAX_TEXT_CHARS))
        {
            return Err(invalid("An entry note is bounded plain text"));
        }
        if record.releases.is_empty() || record.releases.len() > MAX_RELEASES {
            return Err(invalid("An entry has 1 to 64 release records"));
        }
        let current_manifest = format!("manifests/{id}.json");
        let mut versions = BTreeSet::new();
        let mut used_paths = BTreeSet::new();
        let mut manifests = BTreeMap::new();
        for release in &record.releases {
            if !text(&release.version, MAX_VERSION_CHARS) || !versions.insert(&release.version) {
                return Err(invalid(format!(
                    "Release versions are bounded text and distinct: {:?}",
                    release.version
                )));
            }
            release_fields(release)?;
            if let Some(path) = &release.manifest {
                if path != &current_manifest && !pin_files.contains(path) {
                    return Err(invalid(format!(
                        "A pin manifest is manifests/{id}.json or a file in {CATALOG_DIR}/{id}/pins/: {path:?}"
                    )));
                }
                if !used_paths.insert(path.clone()) {
                    return Err(invalid(format!("Two releases share the manifest {path:?}")));
                }
                util::validate_rel(path)?;
                let package = Package::load(&catalog_dir.join(path)).map_err(|error| {
                    invalid(format!("Pin manifest {path} does not validate: {error}"))
                })?;
                pin_matches_manifest(release, &package, id)?;
                manifests.insert(release.version.clone(), package);
            }
        }
        if let Some(orphan) = pin_files.iter().find(|path| !used_paths.contains(*path)) {
            return Err(invalid(format!("{orphan} is not referenced by a release")));
        }
        // Lifecycle: one current listed pin, offered from manifests/<id>.json.
        let listed: Vec<_> = record
            .releases
            .iter()
            .filter(|release| release.state == State::Listed)
            .collect();
        match &record.current {
            Some(version) => {
                let release = listed
                    .iter()
                    .find(|release| &release.version == version)
                    .ok_or_else(|| {
                        invalid(format!("current {version:?} must name a listed release"))
                    })?;
                if release.manifest.as_deref() != Some(current_manifest.as_str()) {
                    return Err(invalid(format!(
                        "The current pin's manifest is manifests/{id}.json"
                    )));
                }
            }
            None if !listed.is_empty() => {
                return Err(invalid(
                    "An entry with a listed release names its current pin",
                ));
            }
            None => {}
        }
        if record.current.is_none()
            && record
                .releases
                .iter()
                .any(|release| release.state == State::UpdatePending)
        {
            return Err(invalid(
                "An update-pending record belongs to an entry with a listed pin",
            ));
        }
        for release in &record.releases {
            history(release, PRE_CATALOG_ENTRIES.contains(&id))?;
        }
        self.listing_fields(&manifests)?;
        let pinned: BTreeSet<&str> = record
            .releases
            .iter()
            .flat_map(|release| release.artifacts.iter().map(|pin| pin.sha256.as_str()))
            .collect();
        self.records(&pinned)?;
        self.manifests = manifests;
        Ok(())
    }

    /// v1 manifests carry no listing data; the record carries it. v2 manifests carry
    /// their own, and the record may not repeat or override it.
    fn listing_fields(&self, manifests: &BTreeMap<String, Package>) -> Result<()> {
        let record = &self.record;
        let any_v2 = manifests
            .values()
            .any(|package| package.schema_version == 2);
        let kinds: BTreeSet<_> = manifests
            .values()
            .map(|package| format!("{:?}", package.kind))
            .collect();
        let entry_kinds: BTreeSet<_> = manifests
            .values()
            .filter_map(|package| package.entry_kind)
            .collect();
        if kinds.len() > 1 || entry_kinds.len() > 1 {
            return Err(invalid(
                "Every pin of an entry has the same data model and entry kind",
            ));
        }
        if any_v2 {
            if record.display_kind.is_some()
                || record.title.is_some()
                || record.summary.is_some()
                || !record.platforms.is_empty()
            {
                return Err(invalid(
                    "A v2 manifest carries its own entry kind, title, summary and platforms",
                ));
            }
            return Ok(());
        }
        let display_kind = record
            .display_kind
            .ok_or_else(|| invalid("An entry without a v2 manifest needs display_kind"))?;
        if record
            .title
            .as_deref()
            .is_none_or(|title| !text(title, MAX_TITLE_CHARS))
            || record
                .summary
                .as_deref()
                .is_none_or(|summary| !text(summary, MAX_TEXT_CHARS))
        {
            return Err(invalid(
                "An entry without a v2 manifest needs a title and summary",
            ));
        }
        let platforms: BTreeSet<_> = record.platforms.iter().collect();
        if record.platforms.is_empty() || platforms.len() != record.platforms.len() {
            return Err(invalid("platforms lists each platform once"));
        }
        if display_kind.model() == Kind::Passthrough && record.platforms != [Platform::Windows] {
            return Err(invalid("A passthrough entry lists exactly windows"));
        }
        if let Some(package) = manifests
            .values()
            .find(|package| package.kind != display_kind.model())
        {
            return Err(invalid(format!(
                "display_kind {} uses the {:?} data model; the manifest is {:?}",
                display_kind.as_str(),
                display_kind.model(),
                package.kind
            )));
        }
        Ok(())
    }

    /// Review and revocation records: each names a hash this entry pins.
    fn records(&self, pinned: &BTreeSet<&str>) -> Result<()> {
        if self.reviews.len() > MAX_REVIEWS || self.revocations.len() > MAX_REVOCATIONS {
            return Err(invalid("Too many review or revocation records"));
        }
        let mut seen = BTreeSet::new();
        for review in &self.reviews {
            let read: BTreeSet<_> = review.read.iter().collect();
            if !util::valid_hash(&review.sha256)
                || !person(&review.reviewer)
                || !iso_date(&review.on)
                || review.read.is_empty()
                || read.len() != review.read.len()
                || review
                    .note
                    .as_deref()
                    .is_some_and(|note| !text(note, MAX_TEXT_CHARS))
            {
                return Err(invalid(
                    "A review names a SHA-256, a reviewer, a date and what was read, each once",
                ));
            }
            if !pinned.contains(review.sha256.as_str()) {
                return Err(invalid(format!(
                    "Review of {} names a hash this entry does not pin",
                    review.sha256
                )));
            }
            if !seen.insert((&review.sha256, &review.reviewer, &review.on)) {
                return Err(invalid("Duplicate review record"));
            }
        }
        let mut revoked = BTreeSet::new();
        for revocation in &self.revocations {
            if !util::valid_hash(&revocation.sha256)
                || !text(&revocation.reason, MAX_TEXT_CHARS)
                || !iso_date(&revocation.on)
                || !person(&revocation.by)
            {
                return Err(invalid(
                    "A revocation names a SHA-256, a plain reason, a date and who",
                ));
            }
            if !pinned.contains(revocation.sha256.as_str()) {
                return Err(invalid(format!(
                    "Revocation of {} names a hash this entry does not pin",
                    revocation.sha256
                )));
            }
            if !revoked.insert(revocation.sha256.as_str()) {
                return Err(invalid("Duplicate revocation record"));
            }
        }
        Ok(())
    }

    fn coherence(&self, signed: &BTreeSet<&str>) -> Result<()> {
        let revoked: BTreeSet<_> = self
            .revocations
            .iter()
            .map(|r| r.sha256.as_str())
            .chain(signed.iter().copied())
            .collect();
        for release in &self.record.releases {
            let hits = release
                .artifacts
                .iter()
                .any(|pin| revoked.contains(pin.sha256.as_str()));
            if hits && release.state != State::Revoked {
                return Err(invalid(format!(
                    "Release {} pins a revoked hash and must be revoked",
                    release.version
                )));
            }
            if release.state == State::Revoked && !hits && release.revocation.is_none() {
                return Err(invalid(format!(
                    "Revoked release {} needs a revoked hash or its own revocation reason",
                    release.version
                )));
            }
        }
        Ok(())
    }

    pub fn revocation(&self, sha256: &str) -> Option<&HashRevocation> {
        self.revocations
            .iter()
            .find(|revocation| revocation.sha256 == sha256)
    }

    /// The latest review of `sha256` (by date), if any.
    pub fn review(&self, sha256: &str) -> Option<&Review> {
        self.reviews
            .iter()
            .filter(|review| review.sha256 == sha256)
            .max_by(|a, b| a.on.cmp(&b.on))
    }

    pub fn current(&self) -> Option<&Release> {
        let version = self.record.current.as_ref()?;
        self.record
            .releases
            .iter()
            .find(|release| &release.version == version)
    }

    /// The entry's state: the current pin's (`listed`), else its most advanced
    /// release (`pinned`, `evaluated`, `candidate`), else `revoked`.
    pub fn state(&self) -> State {
        if self.current().is_some() {
            return State::Listed;
        }
        [State::Pinned, State::Evaluated, State::Candidate]
            .into_iter()
            .find(|state| self.record.releases.iter().any(|r| r.state == *state))
            .unwrap_or(State::Revoked)
    }

    /// Only a listed entry can be installed or run through the catalog path.
    pub fn installable(&self) -> bool {
        self.state() == State::Listed
    }

    pub fn pending_updates(&self) -> Vec<&Release> {
        self.record
            .releases
            .iter()
            .filter(|release| release.state == State::UpdatePending)
            .collect()
    }

    /// The manifest the listing data comes from: the current pin's, else the last pin's.
    fn listing_manifest(&self) -> Option<&Package> {
        self.current()
            .and_then(|release| self.manifests.get(&release.version))
            .or_else(|| {
                self.record
                    .releases
                    .iter()
                    .rev()
                    .find_map(|release| self.manifests.get(&release.version))
            })
    }

    fn release_view(&self, release: &Release) -> Value {
        let package = self.manifests.get(&release.version);
        let mut artifacts = Vec::new();
        if let Some(package) = package {
            for artifact in &package.artifacts {
                let acquired_by = release
                    .artifacts
                    .iter()
                    .find(|pin| pin.id == artifact.id)
                    .and_then(|pin| pin.acquired_by.clone());
                artifacts.push(json!({
                    "id": artifact.id,
                    "filename": artifact.filename,
                    "bytes": artifact.size.resolved().ok(),
                    "sha256": artifact.sha256,
                    "source_url": artifact.source_url,
                    "checked_on": artifact.checked_on,
                    "acquired_by": acquired_by,
                    "acquisition": artifact.acquisition,
                    "format": artifact.format,
                    "platform": Value::Null,
                    "review": self.review(&artifact.sha256),
                    "revocation": self.revocation(&artifact.sha256),
                }));
            }
            for artifact in package.release.iter().flat_map(|r| &r.artifacts) {
                artifacts.push(json!({
                    "id": artifact.id,
                    "filename": artifact.filename,
                    "bytes": artifact.size,
                    "sha256": artifact.sha256,
                    "source_url": artifact.source_url,
                    "checked_on": artifact.checked_on,
                    "acquired_by": artifact.acquired_by,
                    "acquisition": artifact.acquisition,
                    "format": artifact.format,
                    "platform": artifact.platform.map(Platform::as_str),
                    "review": self.review(&artifact.sha256),
                    "revocation": self.revocation(&artifact.sha256),
                }));
            }
        }
        json!({
            "version": release.version,
            "state": release.state.as_str(),
            "manifest": release.manifest,
            "schema_version": package.map(|p| p.schema_version),
            "execution": package.and_then(Package::execution),
            "source_rev": release.source_rev,
            "pinned_by": release.pinned_by,
            "pinned_on": release.pinned_on,
            "evidence": release.evidence,
            "noted_by": release.noted_by,
            "noted_on": release.noted_on,
            "upstream_url": release.upstream_url,
            "note": release.note,
            "artifacts": artifacts,
            "revocation": release.revocation,
            "history": release.history,
        })
    }

    /// Everything the Discover grid, item page and checks panel need.
    pub fn view(&self) -> Value {
        let record = &self.record;
        let package = self.listing_manifest();
        let v2 = package.filter(|package| package.schema_version == 2);
        let entry_kind = v2
            .and_then(|package| package.entry_kind)
            .or(record.display_kind);
        let platforms: Vec<&str> = match v2 {
            Some(package) => package.platforms.iter().map(|p| p.as_str()).collect(),
            None => record.platforms.iter().map(|p| p.as_str()).collect(),
        };
        let data_model = package
            .map(|package| package.kind.clone())
            .or_else(|| entry_kind.map(EntryKind::model));
        let pins: Vec<Value> = record
            .releases
            .iter()
            .filter(|release| release.state.is_pin())
            .map(|release| self.release_view(release))
            .collect();
        let in_review: Vec<Value> = record
            .releases
            .iter()
            .filter(|release| matches!(release.state, State::Candidate | State::Evaluated))
            .map(|release| self.release_view(release))
            .collect();
        let pending: Vec<Value> = self
            .pending_updates()
            .into_iter()
            .map(|release| self.release_view(release))
            .collect();
        let state = self.state();
        json!({
            "id": record.id,
            "title": v2.and_then(|p| p.title.clone()).or_else(|| record.title.clone()),
            "summary": v2.and_then(|p| p.summary.clone()).or_else(|| record.summary.clone()),
            "entry_kind": entry_kind.map(EntryKind::as_str),
            "entry_kind_source": if v2.is_some() { "manifest" } else { "catalog" },
            "data_model": data_model,
            "execution": package.and_then(Package::execution),
            "platforms": platforms,
            "licence": {
                "spdx": package.and_then(|p| p.licence_spdx.clone()),
                "text": package.map(|p| p.license.clone()),
            },
            "repository": package.map(|p| p.repo.clone()),
            "creator": package.map(|p| p.creator.clone()),
            "state": state.as_str(),
            "installable": self.installable(),
            "not_installable_reason": (!self.installable()).then(|| not_listed_reason(self)),
            "note": record.note,
            "current_pin": self.current().map(|release| self.release_view(release)),
            "pins": pins,
            "pending_updates": pending,
            "in_review": in_review,
        })
    }
}

fn not_listed_reason(entry: &Entry) -> String {
    format!(
        "{} is {} in the catalog; only listed entries can be installed or run",
        entry.record.id,
        entry.state().as_str()
    )
}

/// The fields each release state has, and only those.
fn release_fields(release: &Release) -> Result<()> {
    let version = &release.version;
    let fail = |message: &str| Err(invalid(format!("Release {version}: {message}")));
    let optional_text =
        |value: &Option<String>, max: usize| value.as_deref().is_none_or(|value| text(value, max));
    if !optional_text(&release.note, MAX_TEXT_CHARS)
        || !optional_text(&release.evidence, MAX_TEXT_CHARS)
        || release.noted_by.as_deref().is_some_and(|by| !person(by))
        || release.noted_on.as_deref().is_some_and(|on| !iso_date(on))
        || release
            .upstream_url
            .as_deref()
            .is_some_and(|url| !https_url(url))
    {
        return fail("notes are bounded text, dates YYYY-MM-DD, URLs HTTPS");
    }
    if release.state.is_pin() {
        if release.manifest.is_none()
            || release.pinned_by.as_deref().is_none_or(|by| !person(by))
            || release.pinned_on.as_deref().is_none_or(|on| !iso_date(on))
            || release.evidence.is_none()
        {
            return fail("a pin names its manifest, who pinned it, when, and the evidence");
        }
        if release.artifacts.len() > MAX_PIN_ARTIFACTS {
            return fail("too many pinned artifacts");
        }
    } else {
        if release.manifest.is_some()
            || !release.artifacts.is_empty()
            || release.source_rev.is_some()
            || release.pinned_by.is_some()
            || release.pinned_on.is_some()
        {
            return fail("only a pinned release names a manifest, artifacts and who pinned it");
        }
        if release.noted_by.is_none() || release.noted_on.is_none() {
            return fail("a release not yet pinned names who recorded it and when");
        }
    }
    match &release.revocation {
        Some(_) if release.state != State::Revoked => {
            return fail("only a revoked release carries a revocation");
        }
        Some(revocation)
            if !text(&revocation.reason, MAX_TEXT_CHARS)
                || !iso_date(&revocation.on)
                || !person(&revocation.by) =>
        {
            return fail("a revocation has a plain reason, a date and who");
        }
        _ => {}
    }
    let mut ids = BTreeSet::new();
    for pin in &release.artifacts {
        if !identifier(&pin.id)
            || !util::valid_hash(&pin.sha256)
            || !ids.insert(&pin.id)
            || pin.acquired_by.as_deref().is_some_and(|by| !person(by))
        {
            return fail("pinned artifacts have distinct ids and lower-case SHA-256");
        }
    }
    Ok(())
}

/// The pin names exactly the manifest's artifact pins and source rev.
fn pin_matches_manifest(release: &Release, package: &Package, id: &str) -> Result<()> {
    let version = &release.version;
    if package.id != id || package.version != release.version {
        return Err(invalid(format!(
            "Release {version}: the manifest is {} {}, not {id} {version}",
            package.id, package.version
        )));
    }
    let mut expected: BTreeMap<&str, &str> = BTreeMap::new();
    for artifact in &package.artifacts {
        expected.insert(&artifact.id, &artifact.sha256);
    }
    let v2_ids: BTreeSet<&str> = package
        .release
        .iter()
        .flat_map(|r| &r.artifacts)
        .map(|artifact| {
            expected.insert(&artifact.id, &artifact.sha256);
            artifact.id.as_str()
        })
        .collect();
    let named: BTreeMap<&str, &str> = release
        .artifacts
        .iter()
        .map(|pin| (pin.id.as_str(), pin.sha256.as_str()))
        .collect();
    if named != expected {
        return Err(invalid(format!(
            "Release {version}: artifacts must be exactly the manifest's pins (id and SHA-256)"
        )));
    }
    if release
        .artifacts
        .iter()
        .any(|pin| pin.acquired_by.is_some() && v2_ids.contains(pin.id.as_str()))
    {
        return Err(invalid(format!(
            "Release {version}: a v2 release artifact carries its own acquired_by"
        )));
    }
    let rev = package.port.as_ref().map(|port| port.runtime.rev.as_str());
    if release.source_rev.as_deref() != rev {
        return Err(invalid(format!(
            "Release {version}: source_rev must equal the manifest's port.runtime.rev"
        )));
    }
    Ok(())
}

/// History, when recorded: starts where a release record may start, follows only
/// the spec's transitions, ends at the release's state, dates never go back.
fn history(release: &Release, pre_catalog: bool) -> Result<()> {
    let version = &release.version;
    if release.history.len() > MAX_HISTORY {
        return Err(invalid(format!("Release {version}: history is too long")));
    }
    let Some(first) = release.history.first() else {
        // No history: a new record starts as candidate or update-pending. Only the
        // two pre-catalog entries were recorded at a later state (D2).
        if ENTRY_STATES.contains(&release.state) || pre_catalog {
            return Ok(());
        }
        return Err(invalid(format!(
            "Release {version} is {} without a history from candidate or update-pending",
            release.state.as_str()
        )));
    };
    if !ENTRY_STATES.contains(&first.state) {
        return Err(invalid(format!(
            "Release {version}: history starts at candidate or update-pending"
        )));
    }
    for item in &release.history {
        if !iso_date(&item.on) || !person(&item.by) {
            return Err(invalid(format!(
                "Release {version}: history items have a date and who"
            )));
        }
    }
    for pair in release.history.windows(2) {
        if !transition_allowed(pair[0].state, pair[1].state) || pair[1].on < pair[0].on {
            return Err(invalid(format!(
                "Release {version}: {} -> {} is not a lifecycle transition (hub-redesign.md 3.3)",
                pair[0].state.as_str(),
                pair[1].state.as_str()
            )));
        }
    }
    if release.history.last().map(|item| item.state) != Some(release.state) {
        return Err(invalid(format!(
            "Release {version}: history ends at its state"
        )));
    }
    Ok(())
}

/// The bundled revocations of the catalog in `catalog_dir`. Called beside the local
/// blocklist by [`crate::trust::TrustStore::check_hashes`], so it covers install,
/// replay and every launch, and never uninstall, restore or repair-rollback. No
/// catalog folder means no bundled records; an invalid catalog refuses (fail closed).
pub fn check_bundled_revocations(catalog_dir: &Path, hashes: &[String]) -> Result<()> {
    let Some(catalog) = Catalog::load(catalog_dir)? else {
        return Ok(());
    };
    for hash in hashes {
        if let Some((entry, record)) = catalog.revocation(hash) {
            return Err(Error::new(
                "REVOKED_HASH",
                format!(
                    "SHA-256 {hash} is revoked by the nosblox catalog ({entry}, {} by {}): {}. Install and launch are blocked; uninstall/restore remains available.",
                    record.on, record.by, record.reason
                ),
            ));
        }
    }
    Ok(())
}

/// Install, fetch, prepare and launch go through here: the entry must be listed,
/// and `manifests/<id>.json` is then its current listed pin (validated). No catalog
/// folder (fixture catalogs) means no catalog gate.
pub fn require_listed(catalog_dir: &Path, id: &str) -> Result<()> {
    let Some(catalog) = Catalog::load(catalog_dir)? else {
        return Ok(());
    };
    listed_in(&catalog, id)
}

/// The same rule for the commands added after the catalog (`release setup`,
/// `release approve`, `release play` and `user-file check`), with one difference:
/// no catalog folder refuses too (fail closed), so a catalog directory without
/// `registry/catalog/` never passes the gate.
pub fn require_listed_strict(catalog_dir: &Path, id: &str) -> Result<()> {
    match Catalog::load(catalog_dir)? {
        Some(catalog) => listed_in(&catalog, id),
        None => Err(not_in_catalog(id)),
    }
}

fn not_in_catalog(id: &str) -> Error {
    Error::new("NOT_LISTED", format!("{id} is not in the nosblox catalog"))
}

fn listed_in(catalog: &Catalog, id: &str) -> Result<()> {
    let entry = catalog.entry(id).ok_or_else(|| not_in_catalog(id))?;
    if !entry.installable() {
        return Err(Error::new("NOT_LISTED", not_listed_reason(entry)));
    }
    Ok(())
}

/// `nosblox catalog list --json`.
pub fn list_view(catalog_dir: &Path) -> Result<Value> {
    list_view_with_records(catalog_dir, None, crate::curator::now())
}
pub fn list_view_with_records(catalog_dir: &Path, data: Option<&Path>, now: u64) -> Result<Value> {
    let catalog = Catalog::load(catalog_dir)?
        .ok_or_else(|| Error::new("NO_CATALOG", format!("{CATALOG_DIR} is missing")))?;
    let (records, state) = crate::curator::views(&catalog, data, now);
    Ok(json!({
        "schema": VIEW_SCHEMA,
        "entries": catalog.entries.iter().map(|entry| record_view(entry,&records,&state,data)).collect::<Vec<_>>(),
        "records_state": state,
    }))
}

/// `nosblox catalog show <id> --json`.
pub fn show_view(catalog_dir: &Path, id: &str) -> Result<Value> {
    show_view_with_records(catalog_dir, id, None, crate::curator::now())
}
pub fn show_view_with_records(
    catalog_dir: &Path,
    id: &str,
    data: Option<&Path>,
    now: u64,
) -> Result<Value> {
    let catalog = Catalog::load(catalog_dir)?
        .ok_or_else(|| Error::new("NO_CATALOG", format!("{CATALOG_DIR} is missing")))?;
    let entry = catalog
        .entry(id)
        .ok_or_else(|| Error::new("UNKNOWN_ENTRY", format!("{id} is not in the catalog")))?;
    let (records, state) = crate::curator::views(&catalog, data, now);
    let mut view = record_view(entry, &records, &state, data);
    view["schema"] = VIEW_SCHEMA.into();
    Ok(view)
}

/// HX14 statuses, in precedence order (the first that applies wins).
pub const UPDATE_STATUSES: [&str; 5] = [
    "installed-pin-revoked",
    "installed-pin-unknown",
    "update-available",
    "update-pending-review",
    "up-to-date",
];

/// `installed.source` of a pinned release set up under `<data>/ports/<id>/release/`.
pub const RELEASE_SOURCE: &str = "pinned-release";

/// What is installed or set up on this PC, as the updates view compares it.
#[derive(Clone, Debug)]
struct Installed {
    entry: String,
    source: &'static str,
    version: Option<String>,
    source_rev: Option<String>,
    sha256: Vec<String>,
    /// Deployments: the ledger's source artifacts as (id, SHA-256).
    artifacts: Vec<(String, String)>,
    ledger_state: Option<LedgerState>,
    error: Option<String>,
    /// Ports: other builds of the same entry still on this PC (their revs).
    other_builds: Vec<String>,
}

fn deployments(engine: &Engine) -> Result<Vec<Installed>> {
    Ok(engine
        .status()?
        .into_iter()
        .filter(|ledger| ledger.state != LedgerState::Restored)
        .map(|ledger| {
            let mut sha256: Vec<String> = ledger
                .plan
                .source_artifacts
                .iter()
                .map(|artifact| artifact.sha256.clone())
                .collect();
            sha256.sort();
            Installed {
                entry: ledger.plan.package_id.clone(),
                source: "deployment-ledger",
                version: Some(ledger.plan.package_version.clone()),
                source_rev: None,
                sha256,
                artifacts: ledger
                    .plan
                    .source_artifacts
                    .iter()
                    .map(|artifact| (artifact.id.clone(), artifact.sha256.clone()))
                    .collect(),
                ledger_state: Some(ledger.state),
                error: None,
                other_builds: Vec::new(),
            }
        })
        .collect())
}

/// `<data>/ports/<id>/runtime/<rev>/runtime.json`, read raw: a build of an older
/// rev is still installed even though the current manifest names another.
fn port_builds(data_dir: &Path) -> Result<Vec<Installed>> {
    let ports = data_dir.join("ports");
    if is_missing(&ports)? {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for (package, is_dir) in children(&ports, MAX_RUNTIME_SCAN)? {
        let runtime_root = ports.join(&package).join("runtime");
        if !is_dir || is_missing(&runtime_root)? {
            continue;
        }
        for (rev, rev_is_dir) in children(&runtime_root, MAX_RUNTIME_SCAN)? {
            let path = runtime_root.join(&rev).join(runtime::RECORD_FILE);
            if !rev_is_dir || is_missing(&path)? {
                continue;
            }
            let record = util::read_json::<runtime::RuntimeRecord>(&path);
            let error = match &record {
                Ok(record)
                    if record.schema == runtime::SCHEMA
                        && record.package == package
                        && record.rev == rev =>
                {
                    None
                }
                Ok(_) => Some(format!("{} does not match its folder", path.display())),
                Err(error) => Some(error.to_string()),
            };
            let mut sha256: Vec<String> = record
                .iter()
                .flat_map(|record| record.outputs.iter().map(|o| o.sha256.clone()))
                .collect();
            sha256.sort();
            found.push(Installed {
                entry: package.clone(),
                source: "port-runtime",
                version: None,
                source_rev: Some(rev),
                sha256,
                artifacts: Vec::new(),
                ledger_state: None,
                error,
                other_builds: Vec::new(),
            });
        }
    }
    Ok(found)
}

/// `<data>/ports/<id>/release/`: the pinned releases set up on this PC, read raw
/// from their unpack records. One row per entry. `release setup` of a newer pin
/// leaves the older pin's folder, so a row can hold the archives of several pins;
/// [`matching_release`] says which pin it stands for.
fn release_setups(data_dir: &Path) -> Result<Vec<Installed>> {
    let ports = data_dir.join("ports");
    if is_missing(&ports)? {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for (package, is_dir) in children(&ports, MAX_RUNTIME_SCAN)? {
        if !is_dir || is_missing(&ports.join(&package).join("release"))? {
            continue;
        }
        let (artifacts, error) = match release::unpacked_pins(data_dir, &package) {
            Ok(pins) if pins.is_empty() => continue,
            Ok(pins) => (pins, None),
            Err(error) => (Vec::new(), Some(error.to_string())),
        };
        let mut sha256: Vec<String> = artifacts.iter().map(|(_, hash)| hash.clone()).collect();
        sha256.sort();
        sha256.dedup();
        found.push(Installed {
            entry: package,
            source: RELEASE_SOURCE,
            version: None,
            source_rev: None,
            sha256,
            artifacts,
            ledger_state: None,
            error,
            other_builds: Vec::new(),
        });
    }
    Ok(found)
}

fn matching_release<'a>(entry: &'a Entry, installed: &Installed) -> Option<&'a Release> {
    if installed.error.is_some() {
        return None;
    }
    if installed.source == RELEASE_SOURCE {
        // A pin is set up when every file its run target needs on this platform is
        // unpacked. The current pin wins: an older pin's folder may still be there.
        let set_up = |release: &&Release| {
            release.state.is_pin()
                && entry
                    .manifests
                    .get(&release.version)
                    .zip(release::this_platform())
                    .and_then(|(package, platform)| release::target(package, platform).ok())
                    .is_some_and(|target| {
                        target.artifacts.iter().all(|artifact| {
                            installed
                                .artifacts
                                .iter()
                                .any(|(id, hash)| id == &artifact.id && hash == &artifact.sha256)
                        })
                    })
        };
        return entry
            .current()
            .filter(set_up)
            .or_else(|| entry.record.releases.iter().find(set_up));
    }
    entry.record.releases.iter().find(|release| {
        release.state.is_pin()
            && match &installed.source_rev {
                Some(rev) => release.source_rev.as_deref() == Some(rev.as_str()),
                // A deployment names at least one source artifact, every one is a
                // pin of this release (same id and hash), and the entry's own
                // artifact, when the pin has one, is among them. A ledger without
                // source artifacts matches no pin.
                None => {
                    installed.version.as_deref() == Some(release.version.as_str())
                        && release.source_rev.is_none()
                        && !installed.artifacts.is_empty()
                        && installed.artifacts.iter().all(|(id, hash)| {
                            release
                                .artifacts
                                .iter()
                                .any(|pin| &pin.id == id && &pin.sha256 == hash)
                        })
                        && release
                            .artifacts
                            .iter()
                            .filter(|pin| pin.id == entry.record.id)
                            .all(|pin| installed.artifacts.iter().any(|(_, h)| *h == pin.sha256))
                }
            }
    })
}

fn step(order: u32, command: &str, args: &[&str], what: &str) -> Value {
    json!({"order": order, "command": command, "args": args, "what": what})
}

/// The existing commands an update runs, in order, as data. Each still shows its
/// own plan and asks for its own consent; nothing here writes.
fn update_steps(model: &Kind, id: &str) -> Vec<Value> {
    match model {
        Kind::Passthrough => vec![
            step(
                1,
                "uninstall",
                &[id, "--json"],
                "Remove the installed pin; the game folder is restored exactly.",
            ),
            step(
                2,
                "plan",
                &[id, "--json"],
                "Plan the new pin. The plan's digest and its new hashes make the one consent screen.",
            ),
            step(
                3,
                "install",
                &[id, "--expect-plan", "<digest from step 2>", "--json"],
                "Install the new pin after the player agrees; each new hash needs new approval (--approve-download, --approve-native).",
            ),
        ],
        Kind::Port => vec![
            step(
                1,
                "remove",
                &[id, "--json"],
                "Remove the installed build and the prepared folder; saves stay.",
            ),
            step(
                2,
                "prepare",
                &[id, "--source", "<source checkout>", "--json"],
                "Build the new pinned rev after the player agrees; its new hashes need new approval (--approve-native).",
            ),
            step(
                3,
                "port-assets",
                &[id, "--import", "<prepared folder>", "--json"],
                "Import the prepared folder again; step 1 deleted it.",
            ),
        ],
    }
}

/// A pinned release is updated in place with its own commands: the listed pin is
/// obtained and unpacked beside the older one, then its new files are approved.
/// Never `release remove`: that deletes what the program wrote in its folder.
fn release_update_steps(id: &str) -> Vec<Value> {
    vec![
        step(
            1,
            "release",
            &["setup", id, "--json"],
            "Obtain and unpack the listed pin after the player agrees; a file that must be downloaded needs --approve-download.",
        ),
        step(
            2,
            "release",
            &["plan", id, "--json"],
            "Show the files to approve. The plan's digest and its new hashes make the one consent screen.",
        ),
        step(
            3,
            "release",
            &[
                "approve",
                id,
                "--expect-plan",
                "<digest from step 2>",
                "--json",
            ],
            "Approve the new files after the player agrees; each new hash needs new approval.",
        ),
    ]
}

/// The listed pin is unpacked but some of its files are not approved yet.
fn release_approve_steps(id: &str, digest: &str) -> Vec<Value> {
    vec![step(
        1,
        "release",
        &["approve", id, "--expect-plan", digest, "--json"],
        "Approve the unpacked files after the player agrees; `release plan` lists them with this digest.",
    )]
}

fn release_removal_steps(id: &str) -> Vec<Value> {
    vec![step(
        1,
        "release",
        &["remove", id, "--json"],
        "Remove the revoked release's folder; the player's own files and saves written elsewhere stay.",
    )]
}

fn removal_steps(model: &Kind, id: &str) -> Vec<Value> {
    match model {
        Kind::Passthrough => vec![step(
            1,
            "uninstall",
            &[id, "--json"],
            "Remove the revoked pin; the game folder is restored exactly.",
        )],
        Kind::Port => vec![step(
            1,
            "remove",
            &[id, "--json"],
            "Remove the revoked build and the prepared folder; saves stay.",
        )],
    }
}

fn update_item(catalog: Option<&Catalog>, data_dir: &Path, installed: &Installed) -> Value {
    let entry = catalog.and_then(|catalog| catalog.entry(&installed.entry));
    let matched = entry.and_then(|entry| matching_release(entry, installed));
    let current = entry.and_then(Entry::current);
    let pinned_release = installed.source == RELEASE_SOURCE;
    let model = entry
        .and_then(|entry| entry.listing_manifest().map(|p| p.kind.clone()))
        .unwrap_or(if installed.source == "port-runtime" || pinned_release {
            Kind::Port
        } else {
            Kind::Passthrough
        });
    // A pinned release's records hold no version: the matched pin names it, else
    // the start of its first archive hash.
    let label = installed
        .version
        .clone()
        .or_else(|| installed.source_rev.clone())
        .or_else(|| matched.map(|release| release.version.clone()))
        .or_else(|| {
            installed
                .sha256
                .first()
                .map(|hash| hash.chars().take(12).collect())
        })
        .unwrap_or_default();
    let hash_revocation = catalog.and_then(|catalog| {
        installed
            .sha256
            .iter()
            .find_map(|hash| catalog.revocation(hash).map(|(_, record)| record))
    });
    let release_revocation = matched
        .filter(|release| release.state == State::Revoked)
        .map(|release| {
            release
                .revocation
                .clone()
                .map(|r| json!({"sha256": null, "reason": r.reason, "on": r.on, "by": r.by}))
                .or_else(|| {
                    release.artifacts.iter().find_map(|pin| {
                        entry
                            .and_then(|entry| entry.revocation(&pin.sha256))
                            .map(|r| json!(r))
                    })
                })
                .unwrap_or(Value::Null)
        });
    let signed = catalog.and_then(|c| {
        let (records, _) = crate::curator::views(c, Some(data_dir), crate::curator::now());
        installed.sha256.iter().find_map(|h| {
            records
                .get(h)
                .and_then(|r| r["revocations"].as_array())
                .and_then(|a| a.first())
                .cloned()
        })
    });
    let revocation = hash_revocation
        .map(|r| json!(r))
        .or(release_revocation)
        .or(signed);
    let pending = entry.map(Entry::pending_updates).unwrap_or_default();
    // A pinned release that is the listed pin and unpacked may still wait for the
    // player's approval of its files: `release status` says so, read-only.
    let approval_pending = entry
        .zip(current)
        .filter(|(_, current)| {
            pinned_release && matched.map(|r| &r.version) == Some(&current.version)
        })
        .and_then(|(entry, current)| entry.manifests.get(&current.version))
        .and_then(|package| release::status(package, data_dir).ok())
        .filter(|status| status.stage == release::Stage::Approve)
        .and_then(|status| Some((status.approvals_missing, status.digest?)));
    let (status, message, steps) = if let Some(revocation) = &revocation {
        let reason = revocation["reason"]
            .as_str()
            .unwrap_or("no reason recorded");
        if pinned_release {
            (
                "installed-pin-revoked",
                format!(
                    "The set-up release {label} is revoked: {reason}. Set-up and Play are blocked; removing it still works."
                ),
                release_removal_steps(&installed.entry),
            )
        } else {
            (
                "installed-pin-revoked",
                format!(
                    "The installed pin {label} is revoked: {reason}. Install and launch are blocked; removing it still restores exactly."
                ),
                removal_steps(&model, &installed.entry),
            )
        }
    } else if matched.is_none() || current.is_none() {
        (
            "installed-pin-unknown",
            match &installed.error {
                Some(error) => format!("What is installed could not be read: {error}"),
                None if entry.is_none() => {
                    format!("{} is not in the nosblox catalog.", installed.entry)
                }
                None if current.is_none() => format!(
                    "The catalog does not list {} now; {label} is not offered.",
                    installed.entry
                ),
                None => format!("What is installed ({label}) is not a pin the catalog knows."),
            },
            Vec::new(),
        )
    } else if matched.map(|r| &r.version) != current.map(|r| &r.version) && pinned_release {
        let listed = current.map(|r| r.version.as_str()).unwrap_or_default();
        (
            "update-available",
            format!(
                "Version {listed} is listed; {label} is set up. Updating obtains and unpacks {listed} beside it after you agree; its new files need your approval. Nothing of {label} is deleted."
            ),
            release_update_steps(&installed.entry),
        )
    } else if matched.map(|r| &r.version) != current.map(|r| &r.version) {
        (
            "update-available",
            format!(
                "Version {} is listed; {label} is installed. Updating removes {label} (exact restore) and installs {} after you agree; new files need your approval.",
                current.map(|r| r.version.as_str()).unwrap_or_default(),
                current.map(|r| r.version.as_str()).unwrap_or_default()
            ),
            update_steps(&model, &installed.entry),
        )
    } else if !pending.is_empty() {
        (
            "update-pending-review",
            format!(
                "A newer upstream release ({}) exists and has not been reviewed. nosblox does not offer it until it is reviewed and pinned; {label} stays as it is.",
                pending
                    .iter()
                    .map(|r| r.version.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Vec::new(),
        )
    } else if let Some((missing, digest)) = approval_pending {
        (
            "up-to-date",
            format!(
                "{label} is the listed pin and is unpacked; {missing} of its files still need your approval before Play."
            ),
            release_approve_steps(&installed.entry, &digest),
        )
    } else {
        (
            "up-to-date",
            format!("{label} is the listed pin."),
            Vec::new(),
        )
    };
    // An interrupted transaction is repaired first, whatever the status.
    let interrupted = installed
        .ledger_state
        .as_ref()
        .is_some_and(|state| *state != LedgerState::Deployed);
    let steps = if interrupted {
        vec![step(
            1,
            "repair",
            &[&installed.entry, "--json"],
            "Finish or roll back the interrupted transaction first.",
        )]
    } else {
        steps
    };
    let changed: Vec<Value> = match (status, entry, matched, current) {
        ("update-available", Some(entry), Some(old), Some(new)) => {
            let old_hashes: BTreeSet<&str> = old
                .artifacts
                .iter()
                .map(|pin| pin.sha256.as_str())
                .collect();
            entry.release_view(new)["artifacts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|artifact| {
                    !artifact["sha256"]
                        .as_str()
                        .is_some_and(|hash| old_hashes.contains(hash))
                })
                .map(|artifact| {
                    let mut artifact = artifact.clone();
                    artifact["previous_sha256"] = old
                        .artifacts
                        .iter()
                        .find(|pin| Some(pin.id.as_str()) == artifact["id"].as_str())
                        .map(|pin| pin.sha256.clone())
                        .into();
                    artifact
                })
                .collect()
        }
        _ => Vec::new(),
    };
    // A pinned release: the matched pin's version, and the archives of other pins
    // still unpacked beside it.
    let installed_version = installed.version.clone().or_else(|| {
        matched
            .filter(|_| pinned_release)
            .map(|release| release.version.clone())
    });
    let other_builds: Vec<String> = match matched.filter(|_| pinned_release) {
        Some(release) => installed
            .artifacts
            .iter()
            .filter(|(id, hash)| {
                !release
                    .artifacts
                    .iter()
                    .any(|pin| &pin.id == id && &pin.sha256 == hash)
            })
            .map(|(_, hash)| hash.clone())
            .collect(),
        None => installed.other_builds.clone(),
    };
    json!({
        "entry": installed.entry,
        "title": entry.map(|entry| entry.view()["title"].clone()),
        "installed": {
            "source": installed.source,
            "version": installed_version,
            "source_rev": installed.source_rev,
            "sha256": installed.sha256,
            "ledger_state": installed.ledger_state,
            "pin_state": matched.map(|release| release.state.as_str()),
            "other_builds": other_builds,
        },
        "status": status,
        "message": message,
        "interrupted": interrupted,
        "current_pin": current.map(|release| json!({
            "version": release.version,
            "source_rev": release.source_rev,
        })),
        "changed_artifacts": changed,
        "pending_updates": pending.iter().map(|release| json!({
            "version": release.version,
            "noted_on": release.noted_on,
            "noted_by": release.noted_by,
            "upstream_url": release.upstream_url,
            "note": release.note,
        })).collect::<Vec<_>>(),
        "revocation": revocation,
        "steps": steps,
    })
}

/// `prepare` keeps older rev folders after a repin, so one port entry can have
/// several builds. Report one row per entry: the current pin's build, else the
/// latest known pin's, else the first; the others are listed in `other_builds`.
fn one_build_per_entry(catalog: Option<&Catalog>, builds: Vec<Installed>) -> Vec<Installed> {
    let mut grouped: BTreeMap<String, Vec<Installed>> = BTreeMap::new();
    for build in builds {
        grouped.entry(build.entry.clone()).or_default().push(build);
    }
    grouped
        .into_values()
        .map(|mut builds| {
            let entry = catalog.and_then(|catalog| catalog.entry(&builds[0].entry));
            let rank = |build: &Installed| -> usize {
                let Some(entry) = entry else {
                    return usize::MAX;
                };
                let Some(release) = matching_release(entry, build) else {
                    return usize::MAX;
                };
                if entry.current().map(|r| &r.version) == Some(&release.version) {
                    return 0;
                }
                let index = entry
                    .record
                    .releases
                    .iter()
                    .position(|r| r.version == release.version)
                    .unwrap_or(0);
                MAX_RELEASES + 1 - index
            };
            builds.sort_by_key(|build| rank(build));
            let mut chosen = builds.remove(0);
            chosen.other_builds = builds.into_iter().filter_map(|b| b.source_rev).collect();
            chosen
        })
        .collect()
}

/// `nosblox updates --json` (HX14): each entry installed or set up on this PC
/// (deployments, source-built ports and pinned releases) against the catalog's
/// current listed pin. Reads only; never asks any upstream.
pub fn updates(catalog_dir: &Path, engine: &Engine) -> Result<Value> {
    let catalog = Catalog::load(catalog_dir)?;
    let mut installed = deployments(engine)?;
    installed.extend(one_build_per_entry(
        catalog.as_ref(),
        port_builds(&engine.data_dir)?,
    ));
    installed.extend(release_setups(&engine.data_dir)?);
    Ok(json!({
        "schema": UPDATES_SCHEMA,
        "network": "none: nosblox never asks an upstream for releases; curators record them in the catalog",
        "catalog": catalog.is_some(),
        "items": installed
            .iter()
            .map(|item| update_item(catalog.as_ref(), &engine.data_dir, item))
            .collect::<Vec<_>>(),
    }))
}

/// The catalog folder for a catalog directory (for messages and tests).
pub fn catalog_folder(catalog_dir: &Path) -> PathBuf {
    catalog_dir.join(CATALOG_DIR)
}

/// Add signed record members without changing HX9's unsigned members.
fn record_view(
    entry: &Entry,
    records: &BTreeMap<String, Value>,
    state: &Value,
    data: Option<&Path>,
) -> Value {
    fn add(value: &mut Value, records: &BTreeMap<String, Value>) {
        match value {
            Value::Object(object) => {
                if object.contains_key("sha256") {
                    let found=object.get("sha256").and_then(Value::as_str).and_then(|h|records.get(h)).cloned()
                        .unwrap_or_else(||json!({"reviews":[],"revocations":[],"reports":[],"provenance":[],"rebuilds":[]}));
                    object.insert("records".into(), found);
                }
                for child in object.values_mut() {
                    add(child, records);
                }
            }
            Value::Array(items) => {
                for item in items {
                    add(item, records);
                }
            }
            _ => {}
        }
    }
    let mut view = entry.view();
    add(&mut view, records);
    view["records_state"] = state.clone();
    let mut hashes: BTreeSet<String> = entry
        .record
        .releases
        .iter()
        .flat_map(|r| &r.artifacts)
        .map(|a| a.sha256.clone())
        .collect();
    hashes.extend(
        entry
            .manifests
            .values()
            .flat_map(|p| &p.user_files)
            .flat_map(|f| &f.accepted)
            .map(|a| a.sha256.clone()),
    );
    let local_hashes = || -> Result<Vec<String>> {
        let Some(data) = data else {
            return Ok(Vec::new());
        };
        let mut local = Vec::new();
        for build in port_builds(data)?.into_iter().chain(release_setups(data)?) {
            if build.entry == entry.record.id && build.error.is_none() {
                local.extend(build.sha256);
            }
        }
        let ledger = crate::trust::read_optional::<crate::deploy::Ledger>(
            &data
                .join("ledgers")
                .join(format!("{}.json", entry.record.id)),
            "INVALID_LEDGER",
        )?;
        if let Some(ledger) = ledger
            .filter(|l| l.plan.package_id == entry.record.id && l.state != LedgerState::Restored)
        {
            local.extend(
                ledger
                    .plan
                    .source_artifacts
                    .iter()
                    .map(|a| a.sha256.clone()),
            );
            local.extend(ledger.plan.writes.iter().map(|w| w.post_sha256.clone()));
            local.extend(
                ledger
                    .plan
                    .verified_present
                    .iter()
                    .map(|f| f.sha256.clone()),
            );
            local.push(ledger.plan.game_sha256);
        }
        Ok(local)
    };
    match local_hashes() {
        Ok(local) => hashes.extend(local),
        Err(_) => view["known_files_unreadable"] = true.into(),
    }
    // Only checked facts are projected. Paths and private user-file records never
    // leave core; the item page receives hashes scoped to this package.
    view["known_files"] = json!(
        hashes
            .into_iter()
            .filter(|h| util::valid_hash(h))
            .filter_map(|sha256| records
                .get(&sha256)
                .map(|r| json!({"sha256":sha256,"records":r})))
            .collect::<Vec<_>>()
    );
    view
}
/// Both facts require a record for every artifact of the current pin.
/// Empty pin sets never imply that a check happened.
pub fn record_outcomes(catalog: Option<&Catalog>, data: &Path, id: &str, now: u64) -> (bool, bool) {
    let Some(catalog) = catalog else {
        return (false, false);
    };
    let hashes: Vec<_> = catalog
        .entry(id)
        .and_then(Entry::current)
        .into_iter()
        .flat_map(|r| &r.artifacts)
        .map(|a| &a.sha256)
        .collect();
    if hashes.is_empty() {
        return (false, false);
    }
    let (records, _) = crate::curator::views(catalog, Some(data), now);
    let every = |kind: &str| {
        hashes.iter().all(|h| {
            records
                .get(*h)
                .and_then(|v| v[kind].as_array())
                .is_some_and(|a| !a.is_empty())
        })
    };
    (every("reviews"), every("rebuilds"))
}

/// Evidence callers use the catalog bound at CLI startup, without changing inspect.
pub fn bound_record_outcomes(data: &Path, id: &str) -> (bool, bool) {
    let catalog = crate::trust::BUNDLED_CATALOG
        .get()
        .and_then(|p| Catalog::load(p).ok())
        .flatten();
    record_outcomes(catalog.as_ref(), data, id, crate::curator::now())
}
