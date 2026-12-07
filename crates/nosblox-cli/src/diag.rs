//! Diagnostics of the CLI process (docs/design/diagnostics.md 4.1) and `diag export`
//! (section 7).
//!
//! - [`start`] initialises this process's sink (`cli`, or `session-host` for the
//!   hidden `__port-host`), takes `NOSBLOX_DIAG_OP` as the process's `op` (a fresh
//!   `cli-…` op otherwise) and writes `app.start`; [`exit`] writes `app.exit`.
//!   `args` holds the subcommand path and the names of the flags given, never a
//!   value: stdin payloads, join codes and tokens never reach a record.
//! - `diag export` merges this machine's `<diag dir>/*.jsonl` (rotated files too) with
//!   the BO2Rust `DIAG <json>` lines of `ports/*/sessions/*/logs/*.stderr.log`, filters
//!   them and prints them sorted by `ts` as JSON Lines. Files are streamed line by
//!   line; a file last written before `--since` is skipped unread.

use clap::{ArgMatches, Subcommand, parser::ValueSource};
use nosblox_core::{Error, Result, util};
use serde_json::{Map, Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Subcommand)]
pub enum DiagAction {
    /// Merged, time-sorted JSON Lines of this machine's diagnostics files and the
    /// BO2Rust `DIAG` lines of its port sessions (docs/design/diagnostics.md 7).
    Export {
        /// Only records at or after this time: RFC 3339 (`2026-11-30T16:00:00Z`) or a
        /// span back from now (`90s`, `30m`, `2h`, `1d`).
        #[arg(long)]
        since: Option<String>,
        /// Only records whose `corr`, `op`, `session` or `trace` is this ID.
        #[arg(long)]
        corr: Option<String>,
        /// Only records whose `ev` starts with this prefix (comma-separated list).
        #[arg(long)]
        grep: Option<String>,
    },
}

/// Longest line read from a diagnostics or log file; longer lines are skipped.
const MAX_LINE: usize = 256 * 1024;
/// Most port session folders looked at per package.
const MAX_SESSIONS: usize = 10_000;

/// This CLI run's start, for `app.exit`'s `ms`.
pub struct Run {
    started: Instant,
    /// `app.start` and a successful `app.exit` are debug records.
    quiet: bool,
}

/// Initialises diagnostics for this run and writes `app.start`. `data` is the data
/// folder when the command uses one; commands without one write no records.
pub fn start(matches: &ArgMatches, data: Option<&Path>) -> Run {
    let started = Instant::now();
    let (cmd, flags, package) = describe(matches);
    let host_mode = cmd == "__port-host";
    let Some(data) = data else {
        return Run {
            started,
            quiet: false,
        };
    };
    let component = if host_mode { "session-host" } else { "cli" };
    let Some(diag_dir) = nosblox_diag::init(component, data) else {
        return Run {
            started,
            quiet: false,
        };
    };
    let given = std::env::var("NOSBLOX_DIAG_OP").ok();
    let op = given
        .as_deref()
        .and_then(nosblox_diag::trace_id)
        .map(str::to_owned)
        .unwrap_or_else(|| nosblox_diag::new_id("cli"));
    nosblox_diag::set_op(Some(&op));
    let exe = std::env::current_exe().ok();
    let metadata = exe.as_deref().and_then(|exe| fs::metadata(exe).ok());
    let mtime = metadata
        .as_ref()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|since| nosblox_diag::rfc3339_ms(since.as_millis() as u64));
    let mut fields = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "exe": exe.as_deref().map(|exe| exe.display().to_string()),
        "exe_size": metadata.as_ref().map(fs::Metadata::len),
        "exe_mtime": mtime,
        "data_dir": data.display().to_string(),
        "diag_dir": diag_dir.display().to_string(),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "args": {"cmd": cmd, "flags": flags, "package": package},
        "op_from_env": given.is_some(),
    });
    if given.is_some() && given.as_deref().and_then(nosblox_diag::trace_id).is_none() {
        fields["op_env_invalid"] = true.into();
    }
    // The session host owns a session for minutes or hours: its exact build matters.
    if host_mode && let Some(exe) = &exe {
        fields["exe_sha256"] = util::sha256_file(exe).ok().into();
    }
    // SD15: the desktop asks `port-ingame` about once a second while a friend's invite
    // is offered in the game, so its runs are debug records unless one fails.
    let level = if cmd == POLLED_EVERY_SECOND {
        nosblox_diag::Level::Debug
    } else {
        nosblox_diag::Level::Info
    };
    nosblox_diag::record(level, "app.start", None, None, fields);
    Run {
        started,
        quiet: cmd == POLLED_EVERY_SECOND,
    }
}

/// The subcommand the desktop runs about once a second (SD15).
const POLLED_EVERY_SECOND: &str = "port-ingame";

/// `app.exit` with the exit code and, on failure, the error's code and text.
pub fn exit(run: &Run, result: &Result<()>) {
    let ms = u64::try_from(run.started.elapsed().as_millis()).unwrap_or(u64::MAX);
    match result {
        Ok(()) => nosblox_diag::record(
            if run.quiet {
                nosblox_diag::Level::Debug
            } else {
                nosblox_diag::Level::Info
            },
            "app.exit",
            None,
            None,
            json!({"code": 0, "ms": ms}),
        ),
        Err(error) => nosblox_diag::warn(
            "app.exit",
            None,
            json!({"code": 1, "ms": ms, "error_code": error.code,
                "error": nosblox_diag::text(&error.message)}),
        ),
    }
}

/// `cli.stdin`: a join request read from stdin, as its byte count and the invite ID
/// it names. Never its contents (they hold the join code).
pub fn stdin_request(purpose: &str, bytes: usize, invite: Option<&str>) {
    nosblox_diag::info(
        "cli.stdin",
        invite,
        json!({"purpose": purpose, "bytes": bytes, "invite": invite}),
    );
}

/// The subcommand path (`release install`), the IDs of the arguments given on the
/// command line (`json`, `lan_address`: names, no values) and the `package` value.
fn describe(matches: &ArgMatches) -> (String, Vec<String>, Option<String>) {
    let mut path = vec![];
    let mut flags = vec![];
    let mut package = None;
    let mut level = Some(matches);
    while let Some(current) = level {
        for id in current.ids() {
            let id = id.as_str();
            if current.value_source(id) != Some(ValueSource::CommandLine) {
                continue;
            }
            if id == "package" {
                package = current
                    .try_get_one::<String>(id)
                    .ok()
                    .flatten()
                    .filter(|value| nosblox_diag::trace_id(value).is_some())
                    .cloned();
            }
            flags.push(id.to_owned());
        }
        level = current.subcommand().map(|(name, sub)| {
            path.push(name.to_owned());
            sub
        });
    }
    (path.join(" "), flags, package)
}

// ---------------------------------------------------------------------------
// diag export

struct Filter {
    since_ms: Option<u64>,
    corr: Option<String>,
    grep: Vec<String>,
}

impl Filter {
    fn keeps(&self, record: &Map<String, Value>, ts_ms: Option<u64>) -> bool {
        if let Some(since) = self.since_ms
            && ts_ms.is_none_or(|ts| ts < since)
        {
            return false;
        }
        if let Some(corr) = &self.corr {
            let hit = ["corr", "op", "session", "trace"]
                .iter()
                .any(|key| record.get(*key).and_then(Value::as_str) == Some(corr.as_str()));
            if !hit {
                return false;
            }
        }
        if !self.grep.is_empty() {
            let ev = record.get("ev").and_then(Value::as_str).unwrap_or_default();
            if !self
                .grep
                .iter()
                .any(|prefix| ev.starts_with(prefix.as_str()))
            {
                return false;
            }
        }
        true
    }
}

struct Entry {
    ts_ms: u64,
    ts: String,
    host: String,
    comp: String,
    pid: u64,
    seq: u64,
    line: String,
}

/// `diag export`: prints the merged records to stdout.
pub fn export(
    data: &Path,
    since: Option<&str>,
    corr: Option<&str>,
    grep: Option<&str>,
) -> Result<()> {
    let filter = Filter {
        since_ms: since.map(since_ms).transpose()?,
        corr: corr.map(str::to_owned),
        grep: grep
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|prefix| !prefix.is_empty())
            .map(str::to_owned)
            .collect(),
    };
    let mut entries = vec![];
    let diag_dir = nosblox_diag::dir_for(data);
    for file in files(&diag_dir, |name| name.ends_with(".jsonl")) {
        if written_before(&file, filter.since_ms) {
            continue;
        }
        read_lines(&file, |line| {
            let Ok(Value::Object(record)) = serde_json::from_str::<Value>(line) else {
                return;
            };
            let ts_ms = record.get("ts").and_then(Value::as_str).and_then(parse_ts);
            if filter.keeps(&record, ts_ms) {
                entries.push(entry(&record, ts_ms, line.trim_end().to_owned()));
            }
        });
    }
    let host = nosblox_diag::host_label(data);
    for (session, file) in session_logs(data) {
        if written_before(&file, filter.since_ms) {
            continue;
        }
        read_lines(&file, |line| {
            let Some(start) = line.find("DIAG {") else {
                return;
            };
            let Ok(Value::Object(mut record)) = serde_json::from_str::<Value>(&line[start + 5..])
            else {
                return;
            };
            record
                .entry("host")
                .or_insert_with(|| Value::String(host.clone()));
            record
                .entry("comp")
                .or_insert_with(|| Value::String("bo2rust".into()));
            record
                .entry("session")
                .or_insert_with(|| Value::String(session.clone()));
            if !record.contains_key("corr")
                && let Some(trace) = record.get("trace").and_then(Value::as_str)
                && !trace.is_empty()
            {
                let trace = trace.to_owned();
                record.insert("corr".into(), trace.into());
            }
            let ts_ms = record.get("ts").and_then(Value::as_str).and_then(parse_ts);
            if filter.keeps(&record, ts_ms) {
                let line = Value::Object(record.clone()).to_string();
                entries.push(entry(&record, ts_ms, line));
            }
        });
    }
    entries.sort_by(|a, b| {
        (a.ts_ms, &a.ts, &a.host, &a.comp, a.pid, a.seq)
            .cmp(&(b.ts_ms, &b.ts, &b.host, &b.comp, b.pid, b.seq))
    });
    let stdout = std::io::stdout();
    let mut out = std::io::BufWriter::new(stdout.lock());
    for entry in entries {
        // A closed pipe (`| head`) ends the export quietly.
        if writeln!(out, "{}", entry.line).is_err() {
            return Ok(());
        }
    }
    let _ = out.flush();
    Ok(())
}

fn entry(record: &Map<String, Value>, ts_ms: Option<u64>, line: String) -> Entry {
    let text = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let number = |key: &str| record.get(key).and_then(Value::as_u64).unwrap_or(0);
    Entry {
        ts_ms: ts_ms.unwrap_or(0),
        ts: text("ts"),
        host: text("host"),
        comp: text("comp"),
        pid: number("pid"),
        seq: number("seq"),
        line,
    }
}

/// Regular files in `dir` whose name passes `keep`, sorted by name.
fn files(dir: &Path, keep: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter(|entry| entry.file_name().to_str().is_some_and(&keep))
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

/// `(session id, file)` for every `ports/*/sessions/*/logs/*.stderr.log`.
fn session_logs(data: &Path) -> Vec<(String, PathBuf)> {
    let mut logs = vec![];
    let dirs = |dir: &Path| -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
            .take(MAX_SESSIONS)
            .collect();
        found.sort();
        found
    };
    for package in dirs(&data.join("ports")) {
        for session in dirs(&package.join("sessions")) {
            let Some(id) = session.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            for file in files(&session.join("logs"), |name| name.ends_with(".stderr.log")) {
                logs.push((id.to_owned(), file));
            }
        }
    }
    logs
}

/// A file last modified before the cutoff holds no record at or after it.
fn written_before(file: &Path, since_ms: Option<u64>) -> bool {
    let Some(since) = since_ms else {
        return false;
    };
    fs::metadata(file)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .is_some_and(|modified| (modified.as_millis() as u64) < since)
}

/// Calls `each` with every line of `file` (lossy UTF-8) up to [`MAX_LINE`] bytes;
/// longer lines are skipped. Unreadable files are skipped.
fn read_lines(file: &Path, mut each: impl FnMut(&str)) {
    let Ok(handle) = fs::File::open(file) else {
        return;
    };
    let mut reader = BufReader::with_capacity(64 * 1024, handle);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let mut skipping = false;
        // Reads one line in bounded chunks, so a huge line never fills memory.
        let ended = loop {
            let available = match reader.fill_buf() {
                Ok(bytes) => bytes,
                Err(_) => return,
            };
            if available.is_empty() {
                break buffer.is_empty() && !skipping;
            }
            let (take, done) = match available.iter().position(|byte| *byte == b'\n') {
                Some(at) => (at + 1, true),
                None => (available.len(), false),
            };
            if !skipping {
                buffer.extend_from_slice(&available[..take]);
                if buffer.len() > MAX_LINE {
                    buffer.clear();
                    skipping = true;
                }
            }
            reader.consume(take);
            if done {
                break false;
            }
        };
        if ended {
            return;
        }
        if !skipping && !buffer.is_empty() {
            each(String::from_utf8_lossy(&buffer).trim_end());
        }
    }
}

/// `--since`: a span back from now (`90s`, `30m`, `2h`, `1d`) or an RFC 3339 time.
fn since_ms(text: &str) -> Result<u64> {
    let text = text.trim();
    let invalid = || {
        Error::new(
            "UNSUPPORTED_OPTION",
            "--since takes an RFC 3339 time (2026-11-30T16:00:00Z) or a span such as 90s, 30m, 2h or 1d",
        )
    };
    if let Some(unit) = text.chars().last().filter(|c| c.is_ascii_alphabetic())
        && text.len() > 1
        && text[..text.len() - 1].bytes().all(|b| b.is_ascii_digit())
    {
        let amount: u64 = text[..text.len() - 1].parse().map_err(|_| invalid())?;
        let seconds = match unit {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            'd' => 86_400,
            _ => return Err(invalid()),
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|since| since.as_millis() as u64)
            .unwrap_or(0);
        return Ok(now.saturating_sub(amount.saturating_mul(seconds * 1000)));
    }
    parse_ts(text).ok_or_else(invalid)
}

/// RFC 3339 (`YYYY-MM-DDTHH:MM:SS[.fff]` then `Z` or `±HH:MM`) as ms since the epoch.
pub fn parse_ts(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 || !matches!(bytes[10], b'T' | b't' | b' ') {
        return None;
    }
    let digits = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = text.get(range)?;
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let (year, month, day) = (digits(0..4)?, digits(5..7)?, digits(8..10)?);
    let (hour, minute, second) = (digits(11..13)?, digits(14..16)?, digits(17..19)?);
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    let mut rest = &text[19..];
    let mut millis = 0i64;
    if let Some(fraction) = rest.strip_prefix('.') {
        let count = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if count == 0 {
            return None;
        }
        let first: String = fraction[..count]
            .chars()
            .chain("00".chars())
            .take(3)
            .collect();
        millis = first.parse().ok()?;
        rest = &fraction[count..];
    }
    let offset_minutes = match rest {
        "Z" | "z" => 0,
        _ if rest.len() == 6 && matches!(&rest[..1], "+" | "-") && &rest[3..4] == ":" => {
            let hours: i64 = rest[1..3].parse().ok()?;
            let minutes: i64 = rest[4..6].parse().ok()?;
            let total = hours * 60 + minutes;
            if rest.starts_with('-') { -total } else { total }
        }
        _ => return None,
    };
    // Days from the civil date (proleptic Gregorian), as in nosblox_diag::rfc3339_ms.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset_minutes * 60;
    u64::try_from(seconds * 1000 + millis).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_round_trip_and_offsets_apply() {
        for ms in [0u64, 951_782_400_000, 1_796_057_568_123] {
            assert_eq!(parse_ts(&nosblox_diag::rfc3339_ms(ms)), Some(ms));
        }
        assert_eq!(
            parse_ts("2026-11-30T17:52:48.123+01:00"),
            Some(1_796_057_568_123)
        );
        assert_eq!(parse_ts("2026-11-30T16:52:48Z"), Some(1_796_057_568_000));
        assert_eq!(parse_ts("2026-11-30T16:52:48.1Z"), Some(1_796_057_568_100));
        assert_eq!(parse_ts("2026-11-30 16:52:48Z"), Some(1_796_057_568_000));
        for bad in [
            "",
            "yesterday",
            "2026-13-30T16:52:48Z",
            "2026-11-30T16:52:48",
        ] {
            assert_eq!(parse_ts(bad), None, "{bad}");
        }
    }

    #[test]
    fn spans_count_back_from_now() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let thirty = since_ms("30m").unwrap();
        // since_ms reads the clock after `now`: allow a few seconds either way.
        let back = now as i64 - thirty as i64;
        assert!(
            (30 * 60_000 - 5_000..=30 * 60_000 + 5_000).contains(&back),
            "{back}"
        );
        assert!(since_ms("2h").unwrap() < thirty);
        assert!(since_ms("5x").is_err());
        assert!(since_ms("m").is_err());
        assert_eq!(since_ms("2026-11-30T16:52:48Z").unwrap(), 1_796_057_568_000);
    }

    #[test]
    fn long_lines_are_skipped_and_the_rest_read() {
        let dir = std::env::temp_dir().join(nosblox_diag::new_id("nosblox-diag-lines"));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("lines.log");
        let mut text = String::from("first\n");
        text.push_str(&"x".repeat(MAX_LINE + 10));
        text.push_str("\nlast");
        fs::write(&file, text).unwrap();
        let mut seen = vec![];
        read_lines(&file, |line| seen.push(line.to_owned()));
        assert_eq!(seen, vec!["first".to_owned(), "last".to_owned()]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
