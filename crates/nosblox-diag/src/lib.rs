//! nosblox diagnostics (docs/design/diagnostics.md).
//!
//! One JSON object per line, appended to `<dir>/<component>.jsonl`, where `<dir>` is
//! `NOSBLOX_DIAG_DIR`, else `<data dir>/diagnostics`. Every record carries the same
//! envelope on every machine so the three machines' files merge by `ts`:
//!
//! ```json
//! {"ts":"2026-11-30T16:55:01.123Z","host":"PC-1","comp":"desktop","pid":4242,
//!  "seq":17,"lvl":"info","ev":"invite.send","corr":"8bbff5a5…","op":"op-…", …fields}
//! ```
//!
//! - `corr` is the cross-machine correlation ID: an invite ID (both machines know it),
//!   else a session ID; `op` is the local operation that caused the record (a UI
//!   action, a CLI call, a sync run).
//! - Levels: `error`, `warn`, `info`, `debug`, `trace`. `NOSBLOX_DIAG` sets the
//!   threshold (`off` disables), else `<dir>/config.json` `{"level": "debug"}`, else
//!   `info`. `NOSBLOX_DIAG_HOST` or `config.json` `"host"` names the machine, else the
//!   OS host name.
//! - Never pass secrets: private keys, nsec/ncryptsec, join codes, lobby tokens,
//!   bearer tokens, invoice or payment secrets, decrypted message text. Public keys go
//!   through [`key`]; free text through [`text`].
//! - Files rotate at [`ROTATE_BYTES`] to `<component>.1.jsonl` … `.<KEEP>.jsonl`.
//! - Logging never fails the caller: every I/O error is swallowed (counted in
//!   [`dropped`]).
#![forbid(unsafe_code)]

use serde_json::{Map, Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

pub use serde_json::json as fields;

/// Size at which a component file rotates.
pub const ROTATE_BYTES: u64 = 32 * 1024 * 1024;
/// Rotated files kept per component.
pub const KEEP: usize = 5;
/// Longest string kept by [`text`] and for any string field.
pub const MAX_TEXT: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error = 1,
    Warn = 2,
    Info = 3,
    Debug = 4,
    Trace = 5,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Debug => "debug",
            Level::Trace => "trace",
        }
    }
    /// `off` is `None`.
    pub fn parse(text: &str) -> Option<Option<Level>> {
        Some(match text.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "none" => None,
            "error" => Some(Level::Error),
            "warn" | "warning" => Some(Level::Warn),
            "info" => Some(Level::Info),
            "debug" => Some(Level::Debug),
            "trace" | "all" => Some(Level::Trace),
            _ => return Option::None,
        })
    }
}

struct Sink {
    component: String,
    dir: PathBuf,
    host: String,
    file: Option<File>,
    written: u64,
}

static SINK: OnceLock<Mutex<Option<Sink>>> = OnceLock::new();
/// 0 = off, else `Level as u8`; 255 = not initialised (records are dropped).
static THRESHOLD: AtomicU8 = AtomicU8::new(255);
static SEQ: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static IDS: AtomicU64 = AtomicU64::new(0);
/// This process's default `op` (see [`set_op`]).
static OP: Mutex<Option<String>> = Mutex::new(None);

fn sink() -> &'static Mutex<Option<Sink>> {
    SINK.get_or_init(|| Mutex::new(None))
}

/// The diagnostics folder for `data_dir`: `NOSBLOX_DIAG_DIR`, else `data_dir/diagnostics`.
pub fn dir_for(data_dir: &Path) -> PathBuf {
    std::env::var_os("NOSBLOX_DIAG_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| data_dir.join("diagnostics"))
}

/// Starts this process's sink for `component` (`desktop`, `cli`, `session-host`, …).
/// Calling it again switches the component or folder. Returns the folder in use, or
/// `None` when diagnostics are off.
pub fn init(component: &str, data_dir: &Path) -> Option<PathBuf> {
    let dir = dir_for(data_dir);
    let config = read_config(&dir);
    let level = std::env::var("NOSBLOX_DIAG")
        .ok()
        .and_then(|text| Level::parse(&text))
        .or_else(|| {
            config
                .get("level")
                .and_then(Value::as_str)
                .and_then(Level::parse)
        })
        .unwrap_or(Some(Level::Info));
    let Some(level) = level else {
        THRESHOLD.store(0, Ordering::SeqCst);
        *lock() = None;
        return None;
    };
    let host = label(&config);
    let _ = fs::create_dir_all(&dir);
    *lock() = Some(Sink {
        component: component.to_owned(),
        dir: dir.clone(),
        host: clip(&host, 64),
        file: None,
        written: 0,
    });
    THRESHOLD.store(level as u8, Ordering::SeqCst);
    Some(dir)
}

/// The machine label records get for `data_dir`: `NOSBLOX_DIAG_HOST`, else the diag
/// folder's `config.json` `"host"`, else the OS host name. Readers (`diag export`)
/// use it for lines that carry no `host` of their own.
pub fn host_label(data_dir: &Path) -> String {
    clip(&label(&read_config(&dir_for(data_dir))), 64)
}

fn label(config: &Map<String, Value>) -> String {
    std::env::var("NOSBLOX_DIAG_HOST")
        .ok()
        .filter(|host| !host.trim().is_empty())
        .or_else(|| {
            config
                .get("host")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(host_name)
}

/// Sets this process's default `op`: records written without an explicit `op` get
/// it (a CLI run started for one UI action, `NOSBLOX_DIAG_OP`). `None` clears it.
pub fn set_op(op: Option<&str>) {
    let mut guard = OP.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = op.filter(|op| !op.is_empty()).map(|op| clip(op, 96));
}

/// This process's default `op`, if one is set.
pub fn op() -> Option<String> {
    OP.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

/// `value` when it is a safe correlation or trace ID: 1 to 96 characters of
/// `[A-Za-z0-9._:-]` (the `trace` of `bo2rust-client-control/v1`, spec section 5).
pub fn trace_id(value: &str) -> Option<&str> {
    (!value.is_empty()
        && value.len() <= 96
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-')))
    .then_some(value)
}

/// Stops this process's sink and closes its file (a test before it deletes the
/// folder, a process at its end). Records after it are dropped until [`init`].
pub fn close() {
    *lock() = None;
    THRESHOLD.store(255, Ordering::SeqCst);
}

/// Whether a record at `level` would be written now.
pub fn enabled(level: Level) -> bool {
    let threshold = THRESHOLD.load(Ordering::Relaxed);
    threshold != 0 && threshold != 255 && level as u8 <= threshold
}

/// Records lost to I/O errors or a poisoned lock.
pub fn dropped() -> u64 {
    DROPPED.load(Ordering::Relaxed)
}

/// Writes one record. `fields` must be a JSON object (anything else goes under
/// `"value"`); envelope keys in it are ignored. Never fails.
pub fn record(level: Level, event: &str, corr: Option<&str>, op: Option<&str>, fields: Value) {
    if !enabled(level) {
        return;
    }
    let default_op = match op {
        Some(op) if !op.is_empty() => None,
        _ => self::op(),
    };
    let op = op.filter(|op| !op.is_empty()).or(default_op.as_deref());
    let mut guard = lock();
    let Some(sink) = guard.as_mut() else {
        return;
    };
    write_record(sink, level, event, corr, op, fields);
}

/// Builds one record's line and appends it to `sink`'s file. Never panics.
fn write_record(
    sink: &mut Sink,
    level: Level,
    event: &str,
    corr: Option<&str>,
    op: Option<&str>,
    fields: Value,
) {
    let mut line = Map::new();
    line.insert("ts".into(), Value::String(now_rfc3339()));
    line.insert("host".into(), Value::String(sink.host.clone()));
    line.insert("comp".into(), Value::String(sink.component.clone()));
    line.insert("pid".into(), json!(std::process::id()));
    line.insert("seq".into(), json!(SEQ.fetch_add(1, Ordering::Relaxed)));
    line.insert("lvl".into(), Value::String(level.name().into()));
    line.insert("ev".into(), Value::String(clip(event, 96)));
    if let Some(corr) = corr.filter(|corr| !corr.is_empty()) {
        line.insert("corr".into(), Value::String(clip(corr, 96)));
    }
    if let Some(op) = op.filter(|op| !op.is_empty()) {
        line.insert("op".into(), Value::String(clip(op, 96)));
    }
    let fields = match fields {
        Value::Object(map) => map,
        Value::Null => Map::new(),
        other => {
            let mut map = Map::new();
            map.insert("value".into(), other);
            map
        }
    };
    for (key, value) in fields {
        if !line.contains_key(&key) {
            line.insert(key, bound(value, 0));
        }
    }
    let mut text = Value::Object(line).to_string();
    text.push('\n');
    if write_line(sink, text.as_bytes()).is_err() {
        sink.file = None;
        DROPPED.fetch_add(1, Ordering::Relaxed);
    }
}

pub fn error(event: &str, corr: Option<&str>, fields: Value) {
    record(Level::Error, event, corr, None, fields);
}
pub fn warn(event: &str, corr: Option<&str>, fields: Value) {
    record(Level::Warn, event, corr, None, fields);
}
pub fn info(event: &str, corr: Option<&str>, fields: Value) {
    record(Level::Info, event, corr, None, fields);
}
pub fn debug(event: &str, corr: Option<&str>, fields: Value) {
    record(Level::Debug, event, corr, None, fields);
}
pub fn trace(event: &str, corr: Option<&str>, fields: Value) {
    record(Level::Trace, event, corr, None, fields);
}

/// Longest panic message kept by the panic hook, in characters.
pub const MAX_PANIC_MESSAGE: usize = 200;

/// Installs a process-wide panic hook that writes one `app.panic` record [error] and
/// then calls the hook that was installed before it (by default Rust's own, which
/// prints the panic to stderr), so stderr output and the exit status are unchanged.
/// Call it first thing in `main`; calling it again does nothing. The record goes to
/// the sink [`init`] set up (its component and folder); a panic before [`init`], after
/// [`close`] or with diagnostics off writes nothing.
///
/// Fields (docs/design/diagnostics.md 4.1):
/// - `location`: `file:line:column` from the panic info (a source path, set at
///   compile time), absent when Rust gives none.
/// - `thread`: the panicking thread's name, when it has one (bounded).
/// - `message_len`: the message's length in characters (absent when the payload is
///   not text).
/// - `message`: the message, control characters replaced and clipped to
///   [`MAX_PANIC_MESSAGE`] characters, **only when it is a compile-time string**
///   (`panic!("literal")`, `unreachable!()` without arguments, `Option::unwrap`). A
///   message built at run time (`panic!("{x}")`, `unwrap`/`expect` on an `Err`,
///   `Option::expect("literal")` too, an index out of bounds, `assert_eq!`) can carry any
///   value the code had at hand, including what section 6 forbids (a join code, a
///   token, a path with a secret), so for those only `message_len` is written.
///   `message_source` says which: `static`, `runtime` or `other`.
///
/// The hook never panics and never blocks for long: it waits at most about 100 ms
/// for the sink's lock (a panic inside a record would otherwise deadlock on it) and
/// drops the record if it cannot get it. After the write it calls `sync_data`, so the
/// record is on disk even if the process is killed or aborts right after.
pub fn install_panic_hook() {
    static INSTALLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        record_panic(info);
        previous(info);
    }));
}

fn record_panic(info: &std::panic::PanicHookInfo<'_>) {
    if !enabled(Level::Error) {
        return;
    }
    let mut fields = Map::new();
    if let Some(at) = info.location() {
        fields.insert(
            "location".into(),
            Value::String(format!("{}:{}:{}", at.file(), at.line(), at.column())),
        );
    }
    if let Some(name) = std::thread::current().name() {
        fields.insert("thread".into(), Value::String(text_bounded(name, 64)));
    }
    let payload = info.payload();
    let (source, message) = if let Some(message) = payload.downcast_ref::<&'static str>() {
        ("static", Some(*message))
    } else if let Some(message) = payload.downcast_ref::<String>() {
        ("runtime", Some(message.as_str()))
    } else {
        ("other", None)
    };
    fields.insert("message_source".into(), Value::String(source.into()));
    if let Some(message) = message {
        fields.insert("message_len".into(), json!(message.chars().count()));
        if source == "static" {
            fields.insert(
                "message".into(),
                // `clip` adds a `…` after its limit: keep the total within the bound.
                Value::String(text_bounded(message, MAX_PANIC_MESSAGE - 1)),
            );
        }
    }
    let op = OP.try_lock().ok().and_then(|guard| guard.clone());
    for _ in 0..50 {
        let mut guard = match sink().try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            }
        };
        let Some(sink) = guard.as_mut() else {
            return;
        };
        write_record(
            sink,
            Level::Error,
            "app.panic",
            None,
            op.as_deref(),
            Value::Object(fields),
        );
        if let Some(file) = &sink.file {
            let _ = file.sync_data();
        }
        return;
    }
    DROPPED.fetch_add(1, Ordering::Relaxed);
}

/// `value` with control characters replaced, clipped to `max` characters.
fn text_bounded(value: &str, max: usize) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    clip(&cleaned, max)
}

/// A new operation ID: `<prefix>-<ms since epoch, hex>-<pid, hex>-<counter>`. Unique
/// across processes and machines in practice (time and pid differ).
pub fn new_id(prefix: &str) -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!(
        "{}-{ms:x}-{:x}-{}",
        clip(prefix, 16),
        std::process::id(),
        IDS.fetch_add(1, Ordering::Relaxed)
    )
}

/// A public key (hex or npub) shortened to its first 16 characters: enough to tell
/// players apart in a log, and still public data.
pub fn key(public: &str) -> String {
    let public = public.trim();
    public.chars().take(16).collect()
}

/// Free text (an error message, a relay's CLOSED/NOTICE/OK reason), clipped to
/// [`MAX_TEXT`] characters with control characters replaced. Never pass decrypted
/// message content or a secret here.
pub fn text(value: &str) -> String {
    text_bounded(value, MAX_TEXT)
}

/// UTC wall time with milliseconds, `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn now_rfc3339() -> String {
    rfc3339_ms(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0),
    )
}

/// `ms` since the epoch as `YYYY-MM-DDTHH:MM:SS.mmmZ` (civil-from-days, UTC).
pub fn rfc3339_ms(ms: u64) -> String {
    let secs = ms / 1000;
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!(
        "{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}.{:03}Z",
        ms % 1000
    )
}

/// Unix seconds as RFC 3339 (for message `sent_at` / `expires_at` fields).
pub fn unix(secs: u64) -> String {
    rfc3339_ms(secs.saturating_mul(1000))
}

fn lock() -> std::sync::MutexGuard<'static, Option<Sink>> {
    sink().lock().unwrap_or_else(|poisoned| {
        DROPPED.fetch_add(1, Ordering::Relaxed);
        poisoned.into_inner()
    })
}

fn read_config(dir: &Path) -> Map<String, Value> {
    fs::read(dir.join("config.json"))
        .ok()
        .filter(|bytes| bytes.len() < 64 * 1024)
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| match value {
            Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default()
}

fn host_name() -> String {
    for key in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(name) = std::env::var(key)
            && !name.trim().is_empty()
        {
            return name.trim().to_owned();
        }
    }
    std::process::Command::new("hostname")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

fn write_line(sink: &mut Sink, bytes: &[u8]) -> std::io::Result<()> {
    let path = sink.dir.join(format!("{}.jsonl", sink.component));
    if sink.file.is_none() {
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        sink.written = file.metadata().map(|m| m.len()).unwrap_or(0);
        sink.file = Some(file);
    }
    if sink.written + bytes.len() as u64 > ROTATE_BYTES {
        sink.file = None;
        rotate(&sink.dir, &sink.component);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        sink.written = 0;
        sink.file = Some(file);
    }
    let Some(file) = sink.file.as_mut() else {
        return Err(std::io::Error::other("diagnostics file not open"));
    };
    // One write per record: appends from several processes stay whole lines.
    file.write_all(bytes)?;
    sink.written += bytes.len() as u64;
    Ok(())
}

fn rotate(dir: &Path, component: &str) {
    let name = |n: usize| {
        if n == 0 {
            dir.join(format!("{component}.jsonl"))
        } else {
            dir.join(format!("{component}.{n}.jsonl"))
        }
    };
    let _ = fs::remove_file(name(KEEP));
    for n in (0..KEEP).rev() {
        let _ = fs::rename(name(n), name(n + 1));
    }
}

fn clip(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        value.to_owned()
    } else {
        let mut out: String = value.chars().take(max).collect();
        out.push('…');
        out
    }
}

/// Clips strings and bounds nesting and array length, so one record stays small.
fn bound(value: Value, depth: usize) -> Value {
    match value {
        Value::String(s) => Value::String(clip(&s, MAX_TEXT)),
        Value::Array(items) if depth < 4 => Value::Array(
            items
                .into_iter()
                .take(64)
                .map(|item| bound(item, depth + 1))
                .collect(),
        ),
        Value::Object(map) if depth < 4 => Value::Object(
            map.into_iter()
                .take(64)
                .map(|(k, v)| (clip(&k, 64), bound(v, depth + 1)))
                .collect(),
        ),
        Value::Array(_) | Value::Object(_) => Value::String("…".into()),
        other => other,
    }
}

#[cfg(test)]
mod panic_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_is_utc_with_millis() {
        assert_eq!(rfc3339_ms(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(rfc3339_ms(1_796_057_568_123), "2026-11-30T16:52:48.123Z");
        assert_eq!(rfc3339_ms(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn key_and_text_are_bounded() {
        assert_eq!(key("f327b46292fc8886ea8f02d44ac37c19"), "f327b46292fc8886");
        assert_eq!(text("a\nb\tc"), "a b c");
        assert!(text(&"x".repeat(1000)).chars().count() <= MAX_TEXT + 1);
    }

    #[test]
    fn panic_messages_are_clipped_to_the_bound() {
        let kept = text_bounded(
            &format!("a\u{7}b{}", "z".repeat(500)),
            MAX_PANIC_MESSAGE - 1,
        );
        assert!(kept.starts_with("a b"));
        assert_eq!(kept.chars().count(), MAX_PANIC_MESSAGE);
        assert!(kept.ends_with('…'));
        assert_eq!(text_bounded("short", MAX_PANIC_MESSAGE - 1), "short");
    }

    #[test]
    fn trace_ids_are_checked() {
        assert_eq!(trace_id("8bbff5a5"), Some("8bbff5a5"));
        assert_eq!(trace_id("cli-19a2b-1f0-3"), Some("cli-19a2b-1f0-3"));
        assert_eq!(trace_id("a:b.c_d"), Some("a:b.c_d"));
        assert_eq!(trace_id(""), None);
        assert_eq!(trace_id("has space"), None);
        assert_eq!(trace_id("quote\""), None);
        assert_eq!(trace_id(&"x".repeat(97)), None);
    }

    #[test]
    fn levels_parse() {
        assert_eq!(Level::parse("off"), Some(None));
        assert_eq!(Level::parse("DEBUG"), Some(Some(Level::Debug)));
        assert_eq!(Level::parse("nope"), None);
    }

    #[test]
    fn records_are_one_json_line_each_and_rotate() {
        let dir = std::env::temp_dir().join(new_id("nosblox-diag-test"));
        fs::create_dir_all(&dir).unwrap();
        // SAFETY of the global: this is the only test that initialises the sink.
        init("unit", &dir);
        assert!(enabled(Level::Info));
        record(
            Level::Info,
            "test.event",
            Some("corr-1"),
            Some("op-1"),
            json!({"n": 1, "ts": "ignored", "long": "y".repeat(2000)}),
        );
        record(Level::Trace, "test.hidden", None, None, Value::Null);
        let text = fs::read_to_string(dir.join("diagnostics").join("unit.jsonl")).unwrap();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines.len(), 1, "trace is below the default info level");
        let line: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(line["ev"], "test.event");
        assert_eq!(line["corr"], "corr-1");
        assert_eq!(line["op"], "op-1");
        assert_eq!(line["n"], 1);
        set_op(Some("op-default"));
        info("test.default_op", None, Value::Null);
        record(
            Level::Info,
            "test.own_op",
            None,
            Some("op-own"),
            Value::Null,
        );
        set_op(None);
        let text = fs::read_to_string(dir.join("diagnostics").join("unit.jsonl")).unwrap();
        let ops: Vec<Value> = text
            .lines()
            .skip(1)
            .map(|line| serde_json::from_str::<Value>(line).unwrap()["op"].clone())
            .collect();
        assert_eq!(ops, vec![json!("op-default"), json!("op-own")]);
        assert_ne!(line["ts"], "ignored");
        assert!(line["long"].as_str().unwrap().chars().count() <= MAX_TEXT + 1);
        rotate(&dir.join("diagnostics"), "unit");
        assert!(dir.join("diagnostics").join("unit.1.jsonl").exists());
        close();
        assert!(!enabled(Level::Error));
        let _ = fs::remove_dir_all(&dir);
    }
}
