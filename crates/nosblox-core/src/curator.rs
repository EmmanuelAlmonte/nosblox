//! Offline checking of raw curator records (verification-and-tips.md 2.11).
//! Values are display data only. Removal paths never call this module.
use crate::{
    Error, Result,
    hub::{self, Catalog},
    util,
};
use secp256k1::{Secp256k1, XOnlyPublicKey, schnorr::Signature};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub const SCHEMA: &str = "nosblox-curator-records/v1";
pub const ROOT_SCHEMA: &str = "nosblox-catalog-curators/v1";
pub const STORE: &str = "curator-records.json";
pub const FORMAT_EPOCH: u64 = 1793491200;
pub const MAX_EVENTS: usize = 1024;
pub const MAX_BYTES: usize = 1024 * 1024;
pub const QUESTION: &str = "Import these curator records? A revocation in them blocks install and launch of that exact file on this PC; uninstall and restore stay available. Reviews and reports are dated records, not a promise.";
pub const REFUSED: &str = "This file holds a record nosblox cannot read or whose signature does not match. Nothing was imported. Ask the curator for an undamaged copy.";
pub const FIXED_TEXTS: [&str; 2] = [QUESTION, REFUSED];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curator {
    pub pubkey: String,
    pub name: String,
    pub roles: Vec<String>,
    pub status: String,
    pub added_on: String,
    pub added_by: String,
    pub evidence: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retired_on: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retired_reason: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Curators {
    pub schema: String,
    pub curators: Vec<Curator>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub id: String,
    pub pubkey: String,
    pub created_at: u32,
    pub kind: u16,
    pub tags: Vec<Vec<String>>,
    pub content: String,
    pub sig: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Records {
    pub schema: String,
    pub events: Vec<Event>,
}
impl Default for Records {
    fn default() -> Self {
        Self {
            schema: SCHEMA.into(),
            events: Vec::new(),
        }
    }
}
fn invalid(reason: impl AsRef<str>) -> Error {
    Error::new(
        "INVALID_CURATOR_RECORDS",
        format!(
            "{REFUSED} {} Delete {STORE} to recover if it is the damaged file; doing so also drops imported revocations.",
            reason.as_ref()
        ),
    )
}
fn lower_hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn decode(s: &str) -> Vec<u8> {
    s.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| {
            let digit = |b: u8| if b <= b'9' { b - b'0' } else { b - b'a' + 10 };
            digit(p[0]) * 16 + digit(p[1])
        })
        .collect()
}
fn tag_name(tag: &[String]) -> &str {
    tag.first().map(String::as_str).unwrap_or("")
}
fn text(s: &str) -> bool {
    !s.chars().any(|c| c.is_control() || matches!(c, '\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
}
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
/// Gregorian UTC date, including the full envelope timestamp range.
pub fn date(seconds: u32) -> String {
    let z = i64::from(seconds) / 86400 + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    format!("{:04}-{month:02}-{day:02}", y + i64::from(month <= 2))
}
impl Event {
    pub fn computed_id(&self) -> String {
        util::sha256(
            &serde_json::to_vec(&(
                0,
                &self.pubkey,
                self.created_at,
                self.kind,
                &self.tags,
                &self.content,
            ))
            .expect("event serialization"),
        )
    }
    pub fn verify(&self) -> Result<()> {
        if !lower_hex(&self.id, 64) || !lower_hex(&self.pubkey, 64) || !lower_hex(&self.sig, 128) {
            return Err(invalid("hex"));
        }
        if self.tags.is_empty()
            || self.tags.len() > 32
            || self.tags.iter().any(|t| {
                t.is_empty() || t.len() > 8 || t.iter().any(|s| s.len() > 1024 || !text(s))
            })
            || self.content.len() > 4096
            || !text(&self.content)
            || serde_json::to_vec(self)?.len() > 16384
        {
            return Err(invalid("bounds or text"));
        }
        if self.computed_id() != self.id {
            return Err(invalid("id"));
        }
        let pk =
            XOnlyPublicKey::from_slice(&decode(&self.pubkey)).map_err(|_| invalid("public key"))?;
        let sig = Signature::from_slice(&decode(&self.sig)).map_err(|_| invalid("signature"))?;
        Secp256k1::verification_only()
            .verify_schnorr(&sig, &decode(&self.id), &pk)
            .map_err(|_| invalid("signature"))
    }
    fn tag(&self, name: &str) -> Option<&str> {
        self.tags
            .iter()
            .find(|t| t.first().is_some_and(|s| s == name))
            .and_then(|t| t.get(1))
            .map(String::as_str)
    }
    fn count(&self, name: &str) -> usize {
        self.tags
            .iter()
            .filter(|t| t.first().is_some_and(|s| s == name))
            .count()
    }
    fn revoked(&self) -> bool {
        self.kind == 1985
            && self.tags.iter().any(|t| {
                t.len() >= 3 && tag_name(t) == "l" && t[1] == "revoked" && t[2] == "nosblox.trust"
            })
    }
    pub fn record(&self) -> &str {
        if self.kind == 1063 {
            "file-event"
        } else if self.kind == 1984 {
            "report"
        } else if self.revoked() {
            "revocation"
        } else if self.kind == 1985 {
            match self.tag("l") {
                Some("reviewed") => "review",
                Some("build-provenance") => "build-provenance",
                Some("rebuilt-and-matched") => "rebuilt-and-matched",
                _ => "unknown",
            }
        } else {
            "unknown"
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCurators {
    schema: String,
    curators: Vec<Box<serde_json::value::RawValue>>,
}
pub fn load_curators(path: &Path) -> Result<Curators> {
    let run = || -> Result<Curators> {
        let Some(raw) = crate::trust::read_optional::<RawCurators>(path, "INVALID_CATALOG")? else {
            return Ok(Curators::default());
        };
        let mut root = Curators {
            schema: raw.schema,
            curators: Vec::new(),
        };
        for item in raw.curators {
            let c: Curator = serde_json::from_str(item.get())?;
            let v: Value = serde_json::from_str(item.get())?;
            let retired = c.status == "retired";
            if v.as_object().is_none_or(|o| {
                o.contains_key("retired_on") != retired
                    || o.contains_key("retired_reason") != retired
            }) {
                return Err(invalid("retirement members"));
            }
            root.curators.push(c);
        }
        if root.schema != ROOT_SCHEMA || root.curators.len() > 16 {
            return Err(invalid("curator schema or count"));
        }
        let mut keys = BTreeSet::new();
        let mut names = BTreeSet::new();
        for c in &root.curators {
            let strings = [
                &c.pubkey,
                &c.name,
                &c.status,
                &c.added_on,
                &c.added_by,
                &c.evidence,
            ];
            if strings
                .into_iter()
                .chain(c.roles.iter())
                .chain(c.retired_on.iter())
                .chain(c.retired_reason.iter())
                .any(|s| {
                    s.is_empty()
                        || s.len() > 4096
                        || !text(s)
                        || s.contains("UNRESOLVED")
                        || hub::verdict_word(s).is_some()
                })
                || !lower_hex(&c.pubkey, 64)
                || XOnlyPublicKey::from_slice(&decode(&c.pubkey)).is_err()
                || !keys.insert(&c.pubkey)
                || !names.insert(&c.name)
                || c.roles.is_empty()
                || c.roles.len() > 2
                || c.roles
                    .iter()
                    .any(|r| !matches!(r.as_str(), "curator" | "verifier"))
                || c.roles.iter().collect::<BTreeSet<_>>().len() != c.roles.len()
                || !matches!(c.status.as_str(), "active" | "retired")
                || !hub::iso_date(&c.added_on)
                || (c.status == "retired") != c.retired_on.is_some()
                || (c.status == "retired") != c.retired_reason.is_some()
                || c.retired_on.as_ref().is_some_and(|s| !hub::iso_date(s))
            {
                return Err(invalid("curator fields"));
            }
        }
        Ok(root)
    };
    run().map_err(|e| Error::new("INVALID_CATALOG", e.message))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRecords {
    schema: String,
    events: Vec<Box<serde_json::value::RawValue>>,
}
impl RawRecords {
    fn container(&self) -> Result<()> {
        if self.schema != SCHEMA || self.events.len() > MAX_EVENTS {
            return Err(invalid("schema or count"));
        }
        Ok(())
    }
    fn event(&self, index: usize) -> Result<Event> {
        let raw = self.events[index].get();
        if raw.len() > 16384 {
            return Err(invalid(format!("event {index}: event bound")));
        }
        serde_json::from_str(raw).map_err(|e| invalid(format!("event {index}: {e}")))
    }
    fn records(&self) -> Result<Records> {
        self.container()?;
        Ok(Records {
            schema: SCHEMA.into(),
            events: (0..self.events.len())
                .map(|i| self.event(i))
                .collect::<Result<_>>()?,
        })
    }
}
fn raw_read(path: &Path) -> Result<Option<RawRecords>> {
    crate::trust::read_optional::<RawRecords>(path, "INVALID_CURATOR_RECORDS")
        .map_err(|e| invalid(e.message))
}
pub fn parse(bytes: &[u8]) -> Result<Records> {
    if bytes.len() > MAX_BYTES {
        return Err(invalid("file bound"));
    }
    let raw: RawRecords = serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    raw.records()
}
pub fn read(path: &Path) -> Result<Option<Records>> {
    let Some(raw) = raw_read(path)? else {
        return Ok(None);
    };
    let r = raw.records()?;
    validate(&r)?;
    Ok(Some(r))
}
/// Shows per-event integrity failures without losing duplicate JSON member names.
/// Import uses this same evaluation and refuses any invalid outcome before consent.
pub fn inspect_input(
    path: &Path,
    stored: &Records,
    catalog: &Catalog,
    now: u64,
) -> Result<(Records, Vec<Outcome>)> {
    let raw = raw_read(path)?.ok_or_else(|| invalid("missing input"))?;
    raw.container()?;
    let mut input = Records::default();
    let mut indices = Vec::new();
    let mut invalids = Vec::new();
    for i in 0..raw.events.len() {
        match raw.event(i) {
            Ok(e) => {
                input.events.push(e);
                indices.push(i);
            }
            Err(e) => invalids.push(Outcome {
                index: i,
                id: String::new(),
                kind: 0,
                record: "unknown".into(),
                outcome: "invalid".into(),
                reason: Some(e.message),
                warnings: vec![],
                sha256: None,
                curator: None,
                on: String::new(),
                already_imported: false,
            }),
        }
    }
    let mut outcomes = check(&input, stored, catalog, now);
    for o in &mut outcomes {
        o.index = indices[o.index];
    }
    outcomes.extend(invalids);
    outcomes.sort_by_key(|o| o.index);
    Ok((input, outcomes))
}
fn validate(r: &Records) -> Result<()> {
    if r.schema != SCHEMA || r.events.len() > MAX_EVENTS || serde_json::to_vec(r)?.len() > MAX_BYTES
    {
        return Err(invalid("schema or count"));
    }
    for (i, e) in r.events.iter().enumerate() {
        e.verify()
            .map_err(|err| invalid(format!("event {i}: {}", err.message)))?;
    }
    Ok(())
}
#[derive(Clone, Debug, Serialize)]
pub struct Outcome {
    pub index: usize,
    pub id: String,
    pub kind: u16,
    pub record: String,
    pub outcome: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curator: Option<String>,
    pub on: String,
    pub already_imported: bool,
}
fn https(s: &str) -> bool {
    hub::https_url(s)
}
fn digits(s: &str) -> bool {
    !s.is_empty() && s.len() <= 10 && s.bytes().all(|b| b.is_ascii_digit())
}
fn profile(e: &Event, all: &[Event], catalog: &Catalog) -> std::result::Result<(), &'static str> {
    let kind = e.record();
    let allowed: &[&str] = match kind {
        "review" => &["L", "l", "r", "x", "read", "expiration"],
        "report" => &["x", "e", "p", "expiration"],
        "build-provenance" => &[
            "L",
            "l",
            "r",
            "x",
            "repo",
            "commit",
            "workflow",
            "expiration",
        ],
        "rebuilt-and-matched" => &["L", "l", "r", "x", "repo", "commit", "expiration"],
        _ => return Err("unsupported"),
    };
    if e.tags.iter().any(|t| {
        t.is_empty()
            || !allowed.contains(&tag_name(t))
            || t.len()
                != if tag_name(t) == "l" || (kind == "report" && matches!(tag_name(t), "x" | "e")) {
                    3
                } else {
                    2
                }
    }) || allowed
        .iter()
        .filter(|n| !matches!(**n, "read" | "expiration"))
        .any(|n| e.count(n) != 1)
        || e.count("expiration") > 1
        || e.tag("expiration").is_some_and(|s| !digits(s))
    {
        return Err("profile");
    }
    if kind != "report"
        && (e.tag("L") != Some("nosblox.trust")
            || !e
                .tags
                .iter()
                .any(|t| tag_name(t) == "l" && t[2] == "nosblox.trust"))
    {
        return Err("profile");
    }
    let hash = e.tag("x").ok_or("profile")?;
    if !lower_hex(hash, 64) {
        return Err("profile");
    }
    let urls = catalog.pin_urls(hash);
    if urls.is_empty() {
        return Err("not-in-catalog");
    }
    if kind != "report" && !e.tag("r").is_some_and(|r| urls.contains(&r)) {
        return Err("profile");
    }
    if kind == "review" {
        let values: Vec<_> = e
            .tags
            .iter()
            .filter(|t| tag_name(t) == "read")
            .map(|t| t[1].as_str())
            .collect();
        if values.is_empty()
            || values.len() > 7
            || values.iter().any(|v| !hub::READ_ITEMS.contains(v))
            || values.iter().collect::<BTreeSet<_>>().len() != values.len()
        {
            return Err("profile");
        }
    }
    if matches!(kind, "build-provenance" | "rebuilt-and-matched")
        && (!e.tag("repo").is_some_and(https)
            || !e
                .tag("commit")
                .is_some_and(|c| lower_hex(c, 40) || lower_hex(c, 64))
            || (kind == "build-provenance"
                && !e.tag("workflow").is_some_and(|s| {
                    !s.is_empty()
                        && s.chars().count() <= 256
                        && !s.starts_with(['/', '\\'])
                        && !s.contains("..")
                        && !s.contains(':')
                })))
    {
        return Err("profile");
    }
    if kind == "report" {
        let t = &e
            .tags
            .iter()
            .find(|t| tag_name(t) == "x")
            .ok_or("profile")?[2];
        let event_tag = e
            .tags
            .iter()
            .find(|t| tag_name(t) == "e")
            .ok_or("profile")?;
        if !matches!(t.as_str(), "malware" | "other") || &event_tag[2] != t {
            return Err("profile");
        }
        let f = all
            .iter()
            .find(|f| f.id == event_tag[1] && f.kind == 1063)
            .ok_or("profile")?;
        if !file_profile(f) || f.tag("x") != Some(hash) || e.tag("p") != Some(f.pubkey.as_str()) {
            return Err("profile");
        }
    }
    if e.tags
        .iter()
        .flatten()
        .chain(std::iter::once(&e.content))
        .any(|s| hub::verdict_word(s).is_some())
    {
        return Err("verdict-word");
    }
    Ok(())
}
fn file_profile(e: &Event) -> bool {
    e.kind == 1063
        && e.tags.iter().all(|t| {
            t.len() == 2
                && matches!(tag_name(t), "url" | "m" | "x" | "ox" | "size")
                && e.count(tag_name(t)) == 1
        })
        && e.tag("url").is_some_and(https)
        && e.tag("m").is_some_and(|s| !s.is_empty() && s.contains('/'))
        && e.tag("x").is_some_and(|s| lower_hex(s, 64))
        && e.tag("ox").is_none_or(|s| lower_hex(s, 64))
        && e.tag("size")
            .is_none_or(|s| !s.is_empty() && s.parse::<u64>().is_ok())
}
pub fn evaluate(
    e: &Event,
    index: usize,
    all: &[Event],
    catalog: Option<&Catalog>,
    now: u64,
) -> Outcome {
    let mut out = Outcome {
        index,
        id: e.id.clone(),
        kind: e.kind,
        record: e.record().into(),
        outcome: "skipped".into(),
        reason: None,
        warnings: Vec::new(),
        sha256: e.tag("x").map(str::to_owned),
        curator: None,
        on: date(e.created_at),
        already_imported: false,
    };
    if let Err(err) = e.verify() {
        out.outcome = "invalid".into();
        out.reason = Some(err.message);
        return out;
    }
    let mut policy = || -> std::result::Result<(), &'static str> {
        if e.kind == 1063 {
            return if file_profile(e) {
                Ok(())
            } else {
                Err("profile")
            };
        }
        let c = catalog
            .and_then(|c| c.curators.curators.iter().find(|c| c.pubkey == e.pubkey))
            .ok_or("unknown-key")?;
        out.curator = Some(c.name.clone());
        let curator = c.roles.iter().any(|r| r == "curator");
        if !curator
            && (!matches!(e.record(), "build-provenance" | "rebuilt-and-matched")
                || !c.roles.iter().any(|r| r == "verifier"))
        {
            return Err("role");
        }
        if e.revoked() {
            if !e.tags.iter().any(|t| {
                t.first().is_some_and(|name| name == "x")
                    && t.get(1).is_some_and(|s| lower_hex(s, 64))
            }) {
                out.outcome = "invalid".into();
                return Err("revocation-without-hash");
            }
            if e.tags.iter().any(|t| {
                t.is_empty()
                    || !matches!(tag_name(t), "L" | "l" | "r" | "x" | "expiration")
                    || t.len() != if tag_name(t) == "l" { 3 } else { 2 }
            }) || e.count("L") != 1
                || e.count("l") != 1
                || e.count("r") > 1
                || e.tag("L") != Some("nosblox.trust")
            {
                out.warnings.push("extra-tags-ignored".into());
            }
            if e.tag("r").is_none() {
                out.warnings.push("target-missing".into());
            }
            if e.count("expiration") > 0 {
                out.warnings.push("expiration-ignored".into());
            }
            if u64::from(e.created_at) < FORMAT_EPOCH
                || u64::from(e.created_at) > now.saturating_add(600)
            {
                out.warnings.push("date-out-of-range".into());
            }
            if e.content.is_empty() || hub::verdict_word(&e.content).is_some() {
                out.warnings.push("reason-not-shown".into());
            }
            return Ok(());
        }
        if c.status == "retired" {
            return Err("retired-key");
        }
        profile(e, all, catalog.ok_or("unknown-key")?)?;
        if u64::from(e.created_at) < FORMAT_EPOCH {
            return Err("too-old");
        }
        if u64::from(e.created_at) > now.saturating_add(600) {
            return Err("future");
        }
        if e.tag("expiration")
            .is_some_and(|s| s.parse::<u64>().is_ok_and(|t| t <= now))
        {
            return Err("expired");
        }
        Ok(())
    };
    match policy() {
        Ok(()) => out.outcome = "accepted".into(),
        Err(reason) => out.reason = Some(reason.into()),
    }
    out
}
/// Evaluate the complete input before any write, including all-or-nothing integrity.
pub fn check(input: &Records, stored: &Records, catalog: &Catalog, now: u64) -> Vec<Outcome> {
    let mut all = catalog.records.events.clone();
    all.extend(stored.events.clone());
    all.extend(input.events.clone());
    let mut seen: BTreeSet<_> = catalog
        .records
        .events
        .iter()
        .chain(&stored.events)
        .map(|e| e.id.clone())
        .collect();
    input
        .events
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let mut out = evaluate(e, i, &all, Some(catalog), now);
            out.already_imported = seen.contains(&e.id);
            if out.outcome == "accepted" && !seen.insert(e.id.clone()) {
                out.outcome = "duplicate".into();
            }
            out
        })
        .collect()
}
pub fn import(
    engine: &crate::deploy::Engine,
    catalog: &Catalog,
    input: &Records,
    now: u64,
) -> Result<Vec<Outcome>> {
    import_inner(engine, catalog, input, now, |_| {})
}
fn import_inner(
    engine: &crate::deploy::Engine,
    catalog: &Catalog,
    input: &Records,
    now: u64,
    candidate_hook: impl FnOnce(&mut Vec<u8>),
) -> Result<Vec<Outcome>> {
    let _lock = engine.lock()?;
    let path = engine.data_dir.join(STORE);
    let mut stored = read(&path)?.unwrap_or_default();
    let outcomes = check(input, &stored, catalog, now);
    if let Some(o) = outcomes.iter().find(|o| o.outcome == "invalid") {
        return Err(invalid(format!(
            "event {}: {}",
            o.index,
            o.reason.as_deref().unwrap_or("integrity")
        )));
    }
    let reports: Vec<_> = input
        .events
        .iter()
        .zip(&outcomes)
        .filter(|(e, o)| e.kind == 1984 && o.outcome == "accepted")
        .filter_map(|(e, _)| e.tag("e"))
        .collect();
    let mut added = false;
    for (e, o) in input.events.iter().zip(&outcomes) {
        if o.outcome == "accepted"
            && (e.kind != 1063 || reports.contains(&e.id.as_str()))
            && !stored.events.iter().any(|s| s.id == e.id)
            && !catalog.records.events.iter().any(|s| s.id == e.id)
        {
            stored.events.push(e.clone());
            added = true;
        }
    }
    // A report may refer to a supporting event already accepted earlier in this input.
    stored.events.sort_by(|a, b| a.id.cmp(&b.id));
    let mut bytes = serde_json::to_vec(&stored)?;
    candidate_hook(&mut bytes);
    if stored.events.len() > MAX_EVENTS || bytes.len() > MAX_BYTES {
        return Err(Error::new(
            "CURATOR_RECORDS_FULL",
            "The curator record store is full; nothing was imported.",
        ));
    }
    let candidate = parse(&bytes)?;
    validate(&candidate)?;
    if added {
        util::atomic_write(&path, &bytes)?;
        read(&path)?.ok_or_else(|| invalid("reload"))?;
    }
    Ok(outcomes)
}
/// Strict bundled policy. Time hides facts but never invalidates the catalog.
pub fn validate_bundle(catalog: &Catalog) -> Result<()> {
    let mut ids = BTreeSet::new();
    for (i, e) in catalog.records.events.iter().enumerate() {
        let o = evaluate(e, i, &catalog.records.events, Some(catalog), now());
        let temporal = matches!(o.reason.as_deref(), Some("future" | "expired" | "too-old"));
        let retired_positive = o.reason.as_deref() == Some("retired-key")
            && profile(e, &catalog.records.events, catalog).is_ok();
        let forbidden = e
            .tags
            .iter()
            .flatten()
            .chain(std::iter::once(&e.content))
            .any(|s| hub::verdict_word(s).is_some());
        if forbidden
            || !ids.insert(&e.id)
            || (o.outcome != "accepted" && !temporal && !retired_positive)
            || (e.kind == 1063
                && !catalog
                    .records
                    .events
                    .iter()
                    .any(|r| r.kind == 1984 && r.tag("e") == Some(e.id.as_str())))
        {
            return Err(Error::new(
                "INVALID_CATALOG",
                format!("record {i}: {:?}", o.reason),
            ));
        }
        if e.revoked() {
            for hash in e
                .tags
                .iter()
                .filter(|t| tag_name(t) == "x")
                .filter_map(|t| t.get(1))
            {
                if catalog.entries.iter().any(|entry| {
                    entry.record.releases.iter().any(|r| {
                        r.state != hub::State::Revoked
                            && r.artifacts.iter().any(|a| &a.sha256 == hash)
                    })
                }) {
                    return Err(Error::new(
                        "INVALID_CATALOG",
                        "A non-revoked release pins a revoked hash",
                    ));
                }
            }
        }
    }
    Ok(())
}
pub fn check_gate(catalog_dir: Option<&Path>, data: &Path, hashes: &[String]) -> Result<()> {
    let catalog = catalog_dir.map(Catalog::load).transpose()?.flatten();
    let stored = read(&data.join(STORE))?.unwrap_or_default();
    let mut all = catalog
        .as_ref()
        .map(|c| c.records.events.clone())
        .unwrap_or_default();
    all.extend(stored.events);
    for (i, e) in all.iter().enumerate() {
        let o = evaluate(e, i, &all, catalog.as_ref(), now());
        if o.outcome == "invalid" {
            return Err(invalid(format!("event {i}: {:?}", o.reason)));
        }
        if e.revoked() && o.outcome == "accepted" {
            for hash in hashes {
                if e.tags
                    .iter()
                    .any(|t| tag_name(t) == "x" && t.get(1) == Some(hash))
                {
                    let reason = if o.warnings.iter().any(|w| w == "reason-not-shown") {
                        "Reason not shown"
                    } else {
                        &e.content
                    };
                    return Err(Error::new(
                        "REVOKED_HASH",
                        format!(
                            "SHA-256 {hash} is revoked by curator {} ({}) on {}: {reason}. Install and launch are blocked; uninstall/restore remains available.",
                            o.curator.unwrap_or_default(),
                            &e.pubkey[..12],
                            o.on
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}
/// Read-only projection; corrupt imported bytes never conceal bundled facts.
pub fn views(catalog: &Catalog, data: Option<&Path>, now: u64) -> (BTreeMap<String, Value>, Value) {
    let stored = data.map(|d| read(&d.join(STORE))).transpose();
    let (imported, state, error) = match stored {
        Ok(Some(Some(r))) => (r, "read", Value::Null),
        Ok(_) => (Records::default(), "none", Value::Null),
        Err(_) => (
            Records::default(),
            "unreadable",
            json!("INVALID_CURATOR_RECORDS"),
        ),
    };
    let mut all = catalog.records.events.clone();
    all.extend(imported.events.clone());
    all.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
    all.dedup_by(|a, b| a.id == b.id);
    let bundled: BTreeSet<_> = catalog.records.events.iter().map(|e| &e.id).collect();
    let mut map = BTreeMap::new();
    let mut latest = BTreeSet::new();
    for (i, e) in all.iter().enumerate() {
        let o = evaluate(e, i, &all, Some(catalog), now);
        if e.kind == 1063 || o.outcome == "invalid" {
            continue;
        }
        let field = match e.record() {
            "review" => "reviews",
            "revocation" => "revocations",
            "report" => "reports",
            "build-provenance" => "provenance",
            "rebuilt-and-matched" => "rebuilds",
            _ => continue,
        };
        let hashes: Vec<_> = e
            .tags
            .iter()
            .filter(|t| tag_name(t) == "x")
            .filter_map(|t| t.get(1))
            .filter(|s| lower_hex(s, 64))
            .collect();
        for hash in hashes {
            if !matches!(field, "revocations" | "reports")
                && !latest.insert((field, hash.clone(), e.pubkey.clone()))
            {
                continue;
            }
            if o.outcome != "accepted" {
                continue;
            }
            let records=map.entry(hash.clone()).or_insert_with(||json!({"reviews":[],"revocations":[],"reports":[],"provenance":[],"rebuilds":[]}));
            let list = records[field].as_array_mut().expect("record array");
            if field == "reports" && list.len() >= 8 {
                continue;
            }
            let mut value = json!({"source":if bundled.contains(&e.id){"bundled-signed"}else{"imported"},"event_id":e.id,"curator":o.curator,"pubkey":e.pubkey,"on":o.on,"created_at":e.created_at});
            match field {
                "reviews" => {
                    value["read"] = json!(
                        e.tags
                            .iter()
                            .filter(|t| tag_name(t) == "read")
                            .map(|t| &t[1])
                            .collect::<Vec<_>>()
                    );
                    value["note"] = json!(e.content);
                }
                "revocations" => {
                    value["reason"] =
                        json!(if o.warnings.iter().any(|w| w == "reason-not-shown") {
                            "Reason not shown"
                        } else {
                            &e.content
                        });
                    value["warnings"] = json!(o.warnings);
                }
                "reports" => {
                    value["type"] = json!(
                        e.tags
                            .iter()
                            .find(|t| tag_name(t) == "x")
                            .and_then(|t| t.get(2))
                    );
                    value["text"] = json!(e.content);
                }
                _ => {
                    value["repo"] = json!(e.tag("repo"));
                    value["commit"] = json!(e.tag("commit"));
                    if field == "provenance" {
                        value["workflow"] = json!(e.tag("workflow"));
                    }
                }
            }
            list.push(value);
        }
    }
    for records in map.values_mut() {
        records["revocations"]
            .as_array_mut()
            .expect("array")
            .sort_by(|a, b| {
                a["created_at"]
                    .as_u64()
                    .cmp(&b["created_at"].as_u64())
                    .then(a["event_id"].as_str().cmp(&b["event_id"].as_str()))
            });
    }
    (
        map,
        json!({"bundled":if catalog.records_present {"read"}else{"none"},"imported":state,"error":error}),
    )
}

/// Input reader checks the container first; individual envelope failures are shown
/// by check-records, and refuse import atomically.
pub fn read_input(path: &Path) -> Result<Records> {
    raw_read(path)?
        .ok_or_else(|| invalid("missing input"))?
        .records()
}

/// Only called after strict bundle validation, so every revocation has a pinned
/// curator signature and its core. Used to extend HX9's coherence rule.
pub(crate) fn bundled_revoked_hashes(catalog: &Catalog) -> BTreeSet<&str> {
    catalog
        .records
        .events
        .iter()
        .filter(|e| e.revoked())
        .flat_map(|e| {
            e.tags
                .iter()
                .filter(|t| tag_name(t) == "x")
                .filter_map(|t| t.get(1))
                .map(String::as_str)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn va42_candidate_bytes_are_checked_before_any_store_write() {
        let data = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("nosblox-curator-candidate-{}", util::unique_id()));
        std::fs::create_dir(&data).unwrap();
        let run = || {
            let engine = crate::deploy::Engine::with_steam_roots(&data, Vec::new()).unwrap();
            let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let mut catalog = Catalog::load(&repo).unwrap().unwrap();
            let fixture: Value = serde_json::from_str(include_str!(
                "../../nosblox-social/tests/data/curator-fixtures.json"
            ))
            .unwrap();
            catalog.curators = serde_json::from_value(fixture["curators"].clone()).unwrap();
            let input = Records {
                schema: SCHEMA.into(),
                events: vec![serde_json::from_value(fixture["events"][1].clone()).unwrap()],
            };
            let result = import_inner(&engine, &catalog, &input, now(), |bytes| {
                *bytes = b"{}".to_vec()
            });
            (result.is_err(), data.join(STORE).exists())
        };
        let (refused, wrote) = run();
        std::fs::remove_dir_all(&data).unwrap();
        assert!(refused);
        assert!(!wrote, "candidate was written before the reader checked it");
    }
}
