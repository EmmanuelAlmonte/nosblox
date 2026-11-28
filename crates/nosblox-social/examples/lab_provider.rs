//! The regtest lab's LNURL-pay and NIP-57 provider
//! (docs/design/verification-and-tips.md 3.15; `lab/lightning/README.md`).
//!
//! Lab tooling only: it is never part of the library or the app. It serves
//! one fixed test account, `tips@pay.nosblox-lab.test`, on this PC:
//!
//! - HTTPS on `127.0.0.1:443` (8443 off Windows, see `HTTPS_PORT`), TLS 1.3
//!   only, with the lab's own certificate;
//! - a `LocalRelay` on `127.0.0.1:7447`, in memory;
//! - invoices from the lab's recipient LND node, reached with `docker exec`.
//!
//! Every invoice is a real regtest invoice made by LND; the provider refuses
//! to hand out anything that is not `lnbcrt`. It never pays: the lab's payer
//! node does that (`lab/lightning/pay.ps1`). When LND reports an invoice
//! settled and the request was a zap, the provider signs the kind 9735
//! receipt and publishes it to the loopback relays the zap request names.
//!
//! It binds loopback only, never dials anything that is not loopback, and
//! logs one line per request to stdout with no secret in it.

use bech32::{Bech32, Hrp};
use lightning_invoice::{Bolt11Invoice, Bolt11InvoiceDescriptionRef, Currency};
use nostr::event::{Event, EventBuilder, FinalizeEvent, Kind, Tag};
use nostr::key::{Keys, PublicKey};
use nostr::nips::nip19::ToBech32;
use nostr::types::Timestamp;
use nostr_sdk::client::Client;
use nostr_sdk::local_relay::LocalRelay;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_rustls::TlsAcceptor;

// ---- The fixed contract of the lab ------------------------------------------

/// `.test` is reserved (RFC 2606). The lab build of nosblox maps this one
/// name to 127.0.0.1 itself.
const LAB_HOST: &str = "pay.nosblox-lab.test";
const LAB_ADDRESS: &str = "tips@pay.nosblox-lab.test";
const PAY_PATH: &str = "/.well-known/lnurlp/tips";
const PAY_PREFIX: &str = "/.well-known/lnurlp/";
const CALLBACK_PATH: &str = "/lnurlp/tips/callback";
/// 443 on Windows; 8443 elsewhere, because macOS lets a program that is not
/// root listen below 1024 only on the wildcard address and the provider listens
/// on loopback alone. The same as `nosblox_social::zap_lab::LAB_HTTPS_PORT`
/// (a lab-build test checks that).
const HTTPS_PORT: u16 = if cfg!(windows) { 443 } else { 8443 };
const DEFAULT_RELAY_PORT: u16 = 7447;
const DEFAULT_CONTAINER: &str = "nosblox-lab-lnd-recipient";

const KEYS_FILE: &str = "keys.json";
const CERT_FILE: &str = "provider.cert.der";
const KEY_FILE: &str = "provider.key.der";
const RUN_DIR: &str = "run";
const PID_FILE: &str = "provider.pid";

/// Millisatoshi.
const MIN_SENDABLE: u64 = 1_000;
const MAX_SENDABLE: u64 = 1_000_000_000;
/// LUD-12, in characters: what nosblox accepts (`MAX_COMMENT_CHARS`).
const COMMENT_ALLOWED: usize = 280;
const INVOICE_EXPIRY_SECS: u64 = 600;

// ---- Bounds -----------------------------------------------------------------

/// The request line and headers. nosblox sends a request target of at most
/// 16 KiB (spec 3.3) and a few short headers.
const MAX_REQUEST_BYTES: usize = 24 * 1024;
/// The decoded `nostr` value: one small signed event.
const MAX_ZAP_REQUEST_BYTES: usize = 8 * 1024;
const MAX_QUERY_PAIRS: usize = 8;
const MAX_ZAP_RELAYS: usize = 10;
const MAX_CONNECTIONS: usize = 64;
/// Invoices watched at once. Each one costs a `docker exec` per poll.
const MAX_PENDING_INVOICES: usize = 8;
/// TLS handshake and request head.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// nosblox gives the whole callback 5 seconds, so the invoice must be made
/// in less.
const ADD_INVOICE_TIMEOUT: Duration = Duration::from_secs(4);
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(500);
const PUBLISH_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_COMMAND_OUTPUT: u64 = 256 * 1024;
const MAX_FILE_BYTES: u64 = 16 * 1024;

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// One line to stdout: Unix seconds, then the text. Never a secret.
fn log(line: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{} {line}", unix_now());
    let _ = stdout.flush();
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    bytes
        .chunks(2)
        .map(|pair| Some(hex_digit(pair[0])? << 4 | hex_digit(pair[1])?))
        .collect()
}

/// Standard base64 with padding, as `protojson` prints bytes.
fn unbase64(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for (index, group) in bytes.chunks(4).enumerate() {
        let last = index + 1 == bytes.len() / 4;
        let mut value = 0u32;
        let mut padding = 0usize;
        for &byte in group {
            let six = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' if last => {
                    padding += 1;
                    0
                }
                _ => return None,
            };
            if padding > 0 && byte != b'=' {
                return None;
            }
            value = value << 6 | u32::from(six);
        }
        if padding > 2 {
            return None;
        }
        let triple = value.to_be_bytes();
        out.extend_from_slice(&triple[1..4 - padding]);
    }
    Some(out)
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

// ---- Command line -----------------------------------------------------------

const USAGE: &str = "Usage:
  lab-provider init  --dir <lab folder>
  lab-provider serve --dir <lab folder> [--container <name>] [--relay-port <port>]";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    Init,
    Serve,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Options {
    action: Action,
    dir: PathBuf,
    container: String,
    relay_port: u16,
}

fn parse_args(args: &[String]) -> Result<Options, String> {
    let (action, rest) = match args.split_first() {
        Some((first, rest)) => match first.as_str() {
            "init" => (Action::Init, rest),
            "serve" => (Action::Serve, rest),
            _ => return Err(USAGE.to_owned()),
        },
        None => return Err(USAGE.to_owned()),
    };
    let mut dir = None;
    let mut container = None;
    let mut relay_port = None;
    // Every option is a flag and its value.
    let (pairs, unpaired) = rest.as_chunks::<2>();
    if !unpaired.is_empty() {
        return Err(USAGE.to_owned());
    }
    for [flag, value] in pairs {
        let (flag, value) = (flag.as_str(), value.as_str());
        let repeated = match flag {
            "--dir" => dir.replace(PathBuf::from(value)).is_some(),
            "--container" if action == Action::Serve => {
                container.replace(value.to_owned()).is_some()
            }
            "--relay-port" if action == Action::Serve => {
                let port: u16 = value
                    .parse()
                    .ok()
                    .filter(|port| *port != 0 && *port != HTTPS_PORT)
                    .ok_or("--relay-port must be a port from 1 to 65535, not 443.")?;
                relay_port.replace(port).is_some()
            }
            _ => return Err(USAGE.to_owned()),
        };
        if repeated {
            return Err(USAGE.to_owned());
        }
    }
    let dir = dir.ok_or_else(|| USAGE.to_owned())?;
    if !dir.is_absolute() {
        return Err("--dir must be an absolute path.".to_owned());
    }
    let container = container.unwrap_or_else(|| DEFAULT_CONTAINER.to_owned());
    if !valid_container(&container) {
        return Err("--container must be a Docker container name.".to_owned());
    }
    Ok(Options {
        action,
        dir,
        container,
        relay_port: relay_port.unwrap_or(DEFAULT_RELAY_PORT),
    })
}

/// Docker's own rule for names. It also keeps the value from being read as
/// an option.
fn valid_container(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 128
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(byte))
}

// ---- Lab keys ---------------------------------------------------------------

/// Two throwaway Nostr secret keys in hex. They guard nothing: the lab's
/// coins have no value and its relay runs on this PC only.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct KeysFile {
    /// Signs zap receipts: the pay request's `nostrPubkey`.
    provider: String,
    /// The test account that gets tips.
    recipient: String,
}

#[derive(Clone)]
struct LabKeys {
    provider: Keys,
    recipient: Keys,
}

fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(format!("{}: empty or too large", path.display()));
    }
    Ok(bytes)
}

fn load_keys(dir: &Path) -> Result<LabKeys, String> {
    let path = dir.join(KEYS_FILE);
    let file: KeysFile = serde_json::from_slice(&read_capped(&path)?)
        .map_err(|_| format!("{}: not a lab keys file", path.display()))?;
    let parse = |name: &str, value: &str| {
        if value.len() != 64 || unhex(value).is_none() {
            return Err(format!("{}: {name} is not a hex key", path.display()));
        }
        Keys::parse(value).map_err(|_| format!("{}: {name} is not a valid key", path.display()))
    };
    let keys = LabKeys {
        provider: parse("provider", &file.provider)?,
        recipient: parse("recipient", &file.recipient)?,
    };
    if keys.provider.public_key() == keys.recipient.public_key() {
        return Err(format!("{}: the two keys are the same", path.display()));
    }
    Ok(keys)
}

/// Makes `keys.json` when it is missing. An existing file is never
/// overwritten: `create_new` fails instead. Returns whether it was made.
fn init_keys(dir: &Path) -> Result<(LabKeys, bool), String> {
    let path = dir.join(KEYS_FILE);
    if path.exists() {
        return Ok((load_keys(dir)?, false));
    }
    std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let file = KeysFile {
        provider: Keys::generate().secret_key().to_secret_hex(),
        recipient: Keys::generate().secret_key().to_secret_hex(),
    };
    let mut text = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;
    text.push('\n');
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    out.write_all(text.as_bytes())
        .and_then(|()| out.sync_all())
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok((load_keys(dir)?, true))
}

fn npub(key: &PublicKey) -> String {
    key.to_bech32().unwrap_or_else(|_| key.to_hex())
}

// ---- HTTP: one bounded GET per connection ------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct Request {
    path: String,
    /// Decoded, in order. A repeated name is a parse error.
    query: Vec<(String, String)>,
}

/// A refusal before routing: the HTTP status to answer with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HttpRefusal(u16);

/// Decodes `%XX`. Strict: a bad escape or bytes that are not UTF-8 are an
/// error. `+` is a plus sign, not a space: nosblox encodes a space as `%20`.
fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_digit(*bytes.get(index + 1)?)?;
            let low = hex_digit(*bytes.get(index + 2)?)?;
            out.push(high << 4 | low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Splits a request target into its path and decoded query pairs.
fn parse_target(target: &str) -> Option<Request> {
    if !target.starts_with('/') || target.contains('#') || !target.is_ascii() {
        return None;
    }
    let (path, query_text) = match target.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (target, None),
    };
    // The paths served here need no escapes, so none is decoded.
    if path.contains('%') {
        return None;
    }
    let mut query: Vec<(String, String)> = Vec::new();
    for pair in query_text.into_iter().flat_map(|text| text.split('&')) {
        let (name, value) = pair.split_once('=')?;
        let name = percent_decode(name)?;
        let value = percent_decode(value)?;
        if name.is_empty()
            || query.len() == MAX_QUERY_PAIRS
            || query.iter().any(|(known, _)| *known == name)
        {
            return None;
        }
        query.push((name, value));
    }
    Some(Request {
        path: path.to_owned(),
        query,
    })
}

/// Parses a complete request head: `GET`, HTTP/1.1, the lab host, no body.
fn parse_request(head: &[u8]) -> Result<Request, HttpRefusal> {
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut parsed = httparse::Request::new(&mut headers);
    match parsed.parse(head) {
        Ok(httparse::Status::Complete(_)) => {}
        _ => return Err(HttpRefusal(400)),
    }
    if parsed.method != Some("GET") {
        return Err(HttpRefusal(405));
    }
    if parsed.version != Some(1) {
        return Err(HttpRefusal(505));
    }
    let mut host = None;
    for header in parsed.headers.iter() {
        let value = std::str::from_utf8(header.value).map_err(|_| HttpRefusal(400))?;
        if header.name.eq_ignore_ascii_case("host") {
            if host.replace(value.trim()).is_some() {
                return Err(HttpRefusal(400));
            }
        } else if header.name.eq_ignore_ascii_case("transfer-encoding")
            || (header.name.eq_ignore_ascii_case("content-length") && value.trim() != "0")
        {
            return Err(HttpRefusal(400));
        }
    }
    let host = host.ok_or(HttpRefusal(400))?;
    if !host.eq_ignore_ascii_case(LAB_HOST)
        && !host.eq_ignore_ascii_case(&format!("{LAB_HOST}:{HTTPS_PORT}"))
    {
        return Err(HttpRefusal(400));
    }
    parsed.path.and_then(parse_target).ok_or(HttpRefusal(400))
}

/// Always JSON, always `Content-Length`, always `Connection: close`, never
/// compressed, never a redirect.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Response {
    status: u16,
    body: String,
}

impl Response {
    fn ok(body: &Value) -> Self {
        Self {
            status: 200,
            body: body.to_string(),
        }
    }

    /// A LUD-06 error. nosblox takes status 200 only, so an LNURL error is a
    /// 200 with `status: ERROR`; it shows the player a fixed message.
    fn lnurl_error(reason: &str) -> Self {
        Self::ok(&json!({"status": "ERROR", "reason": reason}))
    }

    fn refusal(status: u16) -> Self {
        Self {
            status,
            body: json!({"status": "ERROR", "reason": reason_phrase(status)}).to_string(),
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        format!(
            "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\nConnection: close\r\n\r\n{}",
            self.status,
            reason_phrase(self.status),
            self.body.len(),
            self.body,
        )
        .into_bytes()
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        431 => "Request Header Fields Too Large",
        505 => "HTTP Version Not Supported",
        _ => "Error",
    }
}

// ---- LNURL-pay and the zap request -------------------------------------------

/// The LUD-06 metadata string. Built once: the same bytes go into the pay
/// request and, for a plain payment, into the invoice's description hash.
fn metadata() -> String {
    json!([
        ["text/plain", "Tip for the nosblox lab test account"],
        ["text/identifier", LAB_ADDRESS],
    ])
    .to_string()
}

fn pay_url() -> String {
    format!("https://{LAB_HOST}{PAY_PATH}")
}

/// The pay URL in Bech32 with prefix `lnurl`, lower case: what a zap
/// request's `lnurl` tag must hold.
fn pay_lnurl() -> Option<String> {
    bech32::encode::<Bech32>(Hrp::parse_unchecked("lnurl"), pay_url().as_bytes()).ok()
}

/// The LUD-06 pay request, with the LUD-12 and NIP-57 fields.
fn pay_request_json(metadata: &str, provider: &PublicKey) -> Value {
    json!({
        "tag": "payRequest",
        "callback": format!("https://{LAB_HOST}{CALLBACK_PATH}"),
        "minSendable": MIN_SENDABLE,
        "maxSendable": MAX_SENDABLE,
        "metadata": metadata,
        "commentAllowed": COMMENT_ALLOWED,
        "allowsNostr": true,
        "nostrPubkey": provider.to_hex(),
    })
}

/// A zap request that passed NIP-57 Appendix D.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ZapRequest {
    /// The `nostr` value exactly as it arrived, percent-decoded. These bytes
    /// are hashed into the invoice and copied into the receipt.
    raw: String,
    event: Event,
    /// The values of its `relays` tag.
    relays: Vec<String>,
}

fn tags_named<'a>(event: &'a Event, name: &str) -> Vec<&'a [String]> {
    event
        .tags
        .iter()
        .map(|tag| tag.as_slice())
        .filter(|tag| tag.first().is_some_and(|first| first == name))
        .collect()
}

/// `<kind>:<64 hex pubkey>:<d>`: the form of an `a` tag value (NIP-01).
fn is_coordinate(value: &str) -> bool {
    let mut parts = value.splitn(3, ':');
    let (Some(kind), Some(pubkey), Some(_)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    kind.parse::<u16>().is_ok() && pubkey.len() == 64 && unhex(pubkey).is_some()
}

/// NIP-57 Appendix D, for the one recipient served here: a valid id and
/// signature, kind 9734, exactly one `p` equal to the recipient, at most one
/// `e`, at most one `a` (an event coordinate) and at most one `P`, one
/// `relays` tag with at least one relay, an `amount` tag equal to the query
/// amount when present, and an `lnurl` tag equal to this account's when
/// present. (A `P` tag is only counted: NIP-57 does not say clearly what it
/// must equal, and nosblox never sends one.)
fn validate_zap_request(
    raw: &str,
    amount_msat: u64,
    recipient: &PublicKey,
) -> Result<ZapRequest, &'static str> {
    if raw.len() > MAX_ZAP_REQUEST_BYTES {
        return Err("the zap request is too large");
    }
    let event = Event::from_json(raw).map_err(|_| "the zap request is not an event")?;
    if event.verify().is_err() {
        return Err("the zap request has a bad id or signature");
    }
    if event.kind != Kind::ZapRequest {
        return Err("the zap request is not kind 9734");
    }
    let recipient_hex = recipient.to_hex();
    match tags_named(&event, "p").as_slice() {
        [[_, value, ..]] if value.eq_ignore_ascii_case(&recipient_hex) => {}
        [_] => return Err("the zap request is for another recipient"),
        _ => return Err("the zap request must have exactly one p tag"),
    }
    if tags_named(&event, "e").len() > 1 || tags_named(&event, "P").len() > 1 {
        return Err("the zap request has more than one e or P tag");
    }
    match tags_named(&event, "a").as_slice() {
        [] => {}
        [[_, value, ..]] if is_coordinate(value) => {}
        _ => return Err("the zap request must have at most one a tag, an event coordinate"),
    }
    let relays: Vec<String> = match tags_named(&event, "relays").as_slice() {
        [[_, relays @ ..]] if !relays.is_empty() && relays.len() <= MAX_ZAP_RELAYS => {
            relays.to_vec()
        }
        _ => return Err("the zap request must have one relays tag"),
    };
    match tags_named(&event, "amount").as_slice() {
        [] => {}
        [[_, value, ..]] if value.parse::<u64>() == Ok(amount_msat) => {}
        _ => return Err("the zap request amount is not the requested amount"),
    }
    match tags_named(&event, "lnurl").as_slice() {
        [] => {}
        [[_, value, ..]] if pay_lnurl().is_some_and(|own| value.eq_ignore_ascii_case(&own)) => {}
        _ => return Err("the zap request lnurl is not this account's"),
    }
    Ok(ZapRequest {
        raw: raw.to_owned(),
        event,
        relays,
    })
}

/// What the invoice's `h` field commits to: the exact zap request bytes for
/// a zap (NIP-57), the metadata string for a plain payment (LUD-06).
fn description_hash(metadata: &str, zap: Option<&ZapRequest>) -> [u8; 32] {
    match zap {
        Some(zap) => sha256(zap.raw.as_bytes()),
        None => sha256(metadata.as_bytes()),
    }
}

/// A checked callback query.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Callback {
    amount_msat: u64,
    zap: Option<ZapRequest>,
}

/// `amount` is required: digits only, within the sendable range. `nostr` is
/// a zap request. `comment` is bounded by `commentAllowed`. `lnurl` is
/// accepted and not used. Any other name is refused.
fn parse_callback(
    query: &[(String, String)],
    recipient: &PublicKey,
) -> Result<Callback, &'static str> {
    let mut amount = None;
    let mut nostr = None;
    for (name, value) in query {
        match name.as_str() {
            "amount" => amount = Some(value.as_str()),
            "nostr" => nostr = Some(value.as_str()),
            "comment" => {
                if value.chars().count() > COMMENT_ALLOWED {
                    return Err("the comment is too long");
                }
            }
            "lnurl" => {}
            _ => return Err("unknown query parameter"),
        }
    }
    let amount = amount.ok_or("the amount is missing")?;
    if amount.is_empty() || amount.len() > 20 || !amount.bytes().all(|b| b.is_ascii_digit()) {
        return Err("the amount is not a whole number of millisatoshi");
    }
    let amount_msat: u64 = amount
        .parse()
        .map_err(|_| "the amount is not a whole number of millisatoshi")?;
    if !(MIN_SENDABLE..=MAX_SENDABLE).contains(&amount_msat) {
        return Err("the amount is outside the sendable range");
    }
    let zap = match nostr {
        Some(raw) => Some(validate_zap_request(raw, amount_msat, recipient)?),
        None => None,
    };
    Ok(Callback { amount_msat, zap })
}

// ---- Invoices: the lab's recipient LND node ----------------------------------

/// An invoice LND made, after this provider checked it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LabInvoice {
    /// Lower case.
    bolt11: String,
    /// 64 lower-case hex characters.
    payment_hash: String,
    /// Unix seconds.
    expires_at: u64,
}

/// Parses the invoice and refuses it unless it is a regtest invoice for
/// exactly this amount and description hash. So whatever the node behind
/// `docker exec` is, this provider never hands out an invoice for real coins.
fn check_lab_invoice(
    pr: &str,
    amount_msat: u64,
    description_hash: &[u8; 32],
) -> Result<LabInvoice, &'static str> {
    let text = pr.trim().to_ascii_lowercase();
    let invoice: Bolt11Invoice = text.parse().map_err(|_| "LND returned no valid invoice")?;
    if invoice.currency() != Currency::Regtest {
        return Err("LND returned an invoice that is not regtest");
    }
    if invoice.amount_milli_satoshis() != Some(amount_msat) {
        return Err("LND returned an invoice for another amount");
    }
    match invoice.description() {
        Bolt11InvoiceDescriptionRef::Hash(hash) => {
            let found: &[u8] = hash.0.as_ref();
            if found != description_hash.as_slice() {
                return Err("LND returned an invoice with another description hash");
            }
        }
        Bolt11InvoiceDescriptionRef::Direct(_) => {
            return Err("LND returned an invoice without a description hash");
        }
    }
    let payment_hash: &[u8] = invoice.payment_hash().as_ref();
    let timestamp = invoice.duration_since_epoch().as_secs();
    Ok(LabInvoice {
        payment_hash: hex(payment_hash),
        expires_at: timestamp.saturating_add(invoice.expiry_time().as_secs()),
        bolt11: text,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum InvoiceState {
    Open,
    Settled {
        /// 64 lower-case hex characters.
        preimage: String,
        /// Unix seconds.
        settle_date: u64,
    },
    Canceled,
}

/// The node that makes and reports invoices. Both calls block.
trait Lnd: Send + Sync + 'static {
    /// Returns the BOLT 11 string.
    fn add_invoice(&self, amount_msat: u64, description_hash: &[u8; 32]) -> Result<String, String>;
    fn lookup_invoice(&self, payment_hash: &str) -> Result<InvoiceState, String>;
}

/// `lncli addinvoice` prints `{"r_hash": .., "payment_request": .., ..}`.
fn parse_add_invoice(stdout: &str) -> Result<String, String> {
    let value: Value =
        serde_json::from_str(stdout).map_err(|_| "lncli addinvoice printed no JSON".to_owned())?;
    value
        .get("payment_request")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "lncli addinvoice printed no payment_request".to_owned())
}

/// A JSON integer that lncli prints as a string (int64) or as a number.
fn json_u64(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::String(text) => text.parse().ok(),
        other => other.as_u64(),
    }
}

/// `lncli lookupinvoice` prints the invoice: `state` (`OPEN`, `ACCEPTED`,
/// `SETTLED`, `CANCELED`), `settle_date` and `r_preimage`. The preimage is
/// taken as hex, or as base64 in case lncli prints bytes that way.
fn parse_lookup_invoice(stdout: &str) -> Result<InvoiceState, String> {
    let value: Value = serde_json::from_str(stdout)
        .map_err(|_| "lncli lookupinvoice printed no JSON".to_owned())?;
    let state = value.get("state").and_then(Value::as_str).unwrap_or("");
    let settled = value.get("settled").and_then(Value::as_bool) == Some(true);
    if state.eq_ignore_ascii_case("CANCELED") {
        return Ok(InvoiceState::Canceled);
    }
    if !state.eq_ignore_ascii_case("SETTLED") && !settled {
        return Ok(InvoiceState::Open);
    }
    let text = value
        .get("r_preimage")
        .and_then(Value::as_str)
        .ok_or_else(|| "the settled invoice has no r_preimage".to_owned())?;
    let preimage = match unhex(text).filter(|bytes| bytes.len() == 32) {
        Some(bytes) => bytes,
        None => unbase64(text)
            .filter(|bytes| bytes.len() == 32)
            .ok_or_else(|| "the settled invoice's r_preimage is not 32 bytes".to_owned())?,
    };
    Ok(InvoiceState::Settled {
        preimage: hex(&preimage),
        settle_date: json_u64(value.get("settle_date")).unwrap_or(0),
    })
}

/// The recipient node, reached with `docker exec <container> lncli ..`.
struct DockerLnd {
    container: String,
}

impl DockerLnd {
    fn lncli(&self, arguments: &[&str], timeout: Duration) -> Result<String, String> {
        let mut all = vec![
            "exec",
            self.container.as_str(),
            "lncli",
            "--network=regtest",
        ];
        all.extend_from_slice(arguments);
        run_command("docker", &all, timeout)
    }
}

impl Lnd for DockerLnd {
    fn add_invoice(&self, amount_msat: u64, description_hash: &[u8; 32]) -> Result<String, String> {
        let amount = amount_msat.to_string();
        let hash = hex(description_hash);
        let expiry = INVOICE_EXPIRY_SECS.to_string();
        let stdout = self.lncli(
            &[
                "addinvoice",
                "--amt_msat",
                &amount,
                "--description_hash",
                &hash,
                "--expiry",
                &expiry,
            ],
            ADD_INVOICE_TIMEOUT,
        )?;
        parse_add_invoice(&stdout)
    }

    fn lookup_invoice(&self, payment_hash: &str) -> Result<InvoiceState, String> {
        let stdout = self.lncli(&["lookupinvoice", payment_hash], LOOKUP_TIMEOUT)?;
        parse_lookup_invoice(&stdout)
    }
}

fn drain(mut pipe: impl Read) -> String {
    let mut bytes = Vec::new();
    let _ = (&mut pipe).take(MAX_COMMAND_OUTPUT).read_to_end(&mut bytes);
    // Keep reading so the child never blocks on a full pipe.
    let _ = std::io::copy(&mut pipe, &mut std::io::sink());
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Runs a program with no shell, no stdin and a deadline, and returns its
/// stdout. A non-zero exit is an error that carries the first stderr line.
/// tokio's `process` feature is off in this workspace, so this blocks: call
/// it inside `spawn_blocking`.
fn run_command(program: &str, arguments: &[&str], timeout: Duration) -> Result<String, String> {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: no console window flashes for each call.
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("{program} could not be started: {error}"))?;
    let stdout = child
        .stdout
        .take()
        .map(|pipe| std::thread::spawn(move || drain(pipe)));
    let stderr = child
        .stderr
        .take()
        .map(|pipe| std::thread::spawn(move || drain(pipe)));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} timed out"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(error) => return Err(format!("{program}: {error}")),
        }
    };
    let join = |handle: Option<std::thread::JoinHandle<String>>| {
        handle
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default()
    };
    let (stdout, stderr) = (join(stdout), join(stderr));
    if !status.success() {
        let first: String = stderr
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(200)
            .collect();
        return Err(format!("{program} failed ({status}): {first}"));
    }
    Ok(stdout)
}

// ---- The receipt ------------------------------------------------------------

/// The kind 9735 of NIP-57 Appendix E, signed by the provider key: `p` (the
/// recipient), `P` (the zap sender), the request's `e` and `a` when it has
/// them, `bolt11`, `description` (the zap request JSON exactly as received)
/// and `preimage`. `created_at` is the invoice's settle time. No content.
fn build_receipt(
    provider: &Keys,
    recipient: &PublicKey,
    zap: &ZapRequest,
    bolt11: &str,
    preimage: &str,
    settle_date: u64,
) -> Result<Event, String> {
    let mut tags: Vec<Vec<String>> = vec![
        vec!["p".to_owned(), recipient.to_hex()],
        vec!["P".to_owned(), zap.event.pubkey.to_hex()],
    ];
    for name in ["e", "a"] {
        tags.extend(
            tags_named(&zap.event, name)
                .into_iter()
                .map(<[String]>::to_vec),
        );
    }
    tags.push(vec!["bolt11".to_owned(), bolt11.to_owned()]);
    tags.push(vec!["description".to_owned(), zap.raw.clone()]);
    tags.push(vec!["preimage".to_owned(), preimage.to_owned()]);
    let tags = tags
        .into_iter()
        .map(|tag| Tag::parse(tag).map_err(|error| error.to_string()))
        .collect::<Result<Vec<Tag>, String>>()?;
    EventBuilder::new(Kind::ZapReceipt, "")
        .tags(tags)
        .custom_created_at(Timestamp::from_secs(settle_date))
        .finalize(provider)
        .map_err(|error| error.to_string())
}

/// The socket address of a relay URL when it is `ws://` to a loopback IP
/// literal, with nothing after the authority but an optional `/`. A name
/// (`localhost` included), `wss://` and every other address give `None`:
/// the provider dials nothing that is not loopback.
fn loopback_relay(url: &str) -> Option<SocketAddr> {
    let rest = url.strip_prefix("ws://")?;
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    if authority.contains(['/', '?', '#', '@']) {
        return None;
    }
    let address: SocketAddr = authority.parse().ok()?;
    (address.ip().is_loopback() && address.port() != 0).then_some(address)
}

// ---- The provider -----------------------------------------------------------

/// An invoice that was handed out and is watched until it is settled,
/// canceled or expired.
struct Pending {
    invoice: LabInvoice,
    zap: Option<ZapRequest>,
    /// Holds one of the `MAX_PENDING_INVOICES` places.
    _permit: OwnedSemaphorePermit,
}

struct Reply {
    response: Response,
    /// For the log line: what was served, no query text.
    label: String,
    pending: Option<Pending>,
}

impl Reply {
    fn plain(response: Response, label: &str) -> Self {
        Self {
            response,
            label: label.to_owned(),
            pending: None,
        }
    }
}

struct Provider {
    keys: LabKeys,
    metadata: String,
    lnd: Arc<dyn Lnd>,
    relay: LocalRelay,
    relay_address: SocketAddr,
    pending: Arc<Semaphore>,
}

impl Provider {
    fn new(keys: LabKeys, lnd: Arc<dyn Lnd>, relay: LocalRelay, relay_address: SocketAddr) -> Self {
        Self {
            keys,
            metadata: metadata(),
            lnd,
            relay,
            relay_address,
            pending: Arc::new(Semaphore::new(MAX_PENDING_INVOICES)),
        }
    }

    /// Publishes the test account's kind 0 (with its Lightning address) and
    /// kind 10002 (the lab relay) to the lab relay, signed with its key.
    async fn publish_profile(&self) -> Result<(), String> {
        let profile = json!({
            "name": "nosblox lab tips",
            "about": "Test account of the nosblox regtest lab. Its coins have no value.",
            "lud16": LAB_ADDRESS,
        });
        let relay_url = format!("ws://{}", self.relay_address);
        let relay_tag = Tag::parse(["r", relay_url.as_str()]).map_err(|error| error.to_string())?;
        let events = [
            EventBuilder::new(Kind::Metadata, profile.to_string()),
            EventBuilder::new(Kind::RelayList, "").tags([relay_tag]),
        ];
        for builder in events {
            let event = builder
                .finalize(&self.keys.recipient)
                .map_err(|error| error.to_string())?;
            let status = self
                .relay
                .add_event(event)
                .await
                .map_err(|error| error.to_string())?;
            if !status.is_success() {
                return Err("the lab relay did not keep the test account's profile".to_owned());
            }
        }
        Ok(())
    }

    async fn respond(&self, request: &Request) -> Reply {
        if request.path == PAY_PATH {
            if !request.query.is_empty() {
                return Reply::plain(
                    Response::lnurl_error("unexpected query"),
                    "pay-request refused",
                );
            }
            let body = pay_request_json(&self.metadata, &self.keys.provider.public_key());
            return Reply::plain(Response::ok(&body), "pay-request");
        }
        if request.path.starts_with(PAY_PREFIX) {
            // LUD-06: an unknown user is an LNURL error, not an HTTP error.
            return Reply::plain(Response::lnurl_error("unknown user"), "unknown user");
        }
        if request.path == CALLBACK_PATH {
            return self.callback(request).await;
        }
        Reply::plain(Response::refusal(404), "not found")
    }

    async fn callback(&self, request: &Request) -> Reply {
        let callback = match parse_callback(&request.query, &self.keys.recipient.public_key()) {
            Ok(callback) => callback,
            Err(reason) => {
                return Reply::plain(
                    Response::lnurl_error(reason),
                    &format!("callback refused: {reason}"),
                );
            }
        };
        let mode = if callback.zap.is_some() {
            "zap"
        } else {
            "plain"
        };
        let Ok(permit) = self.pending.clone().try_acquire_owned() else {
            return Reply::plain(
                Response::lnurl_error("too many unpaid invoices; try again later"),
                "callback refused: too many pending invoices",
            );
        };
        let hash = description_hash(&self.metadata, callback.zap.as_ref());
        let lnd = self.lnd.clone();
        let amount_msat = callback.amount_msat;
        let made = tokio::time::timeout(
            ADD_INVOICE_TIMEOUT,
            tokio::task::spawn_blocking(move || lnd.add_invoice(amount_msat, &hash)),
        )
        .await;
        let invoice = match made {
            Ok(Ok(Ok(pr))) => check_lab_invoice(&pr, amount_msat, &hash).map_err(str::to_owned),
            Ok(Ok(Err(error))) => Err(error),
            Ok(Err(_)) => Err("the invoice task failed".to_owned()),
            Err(_) => Err("LND did not answer in time".to_owned()),
        };
        match invoice {
            Ok(invoice) => {
                let label = format!(
                    "invoice {mode} amount_msat={amount_msat} payment_hash={}",
                    invoice.payment_hash
                );
                Reply {
                    response: Response::ok(&json!({"pr": invoice.bolt11, "routes": []})),
                    label,
                    pending: Some(Pending {
                        invoice,
                        zap: callback.zap,
                        _permit: permit,
                    }),
                }
            }
            Err(error) => Reply::plain(
                Response::lnurl_error("the lab Lightning node made no invoice"),
                &format!("callback failed ({mode} amount_msat={amount_msat}): {error}"),
            ),
        }
    }

    async fn lookup(&self, payment_hash: &str) -> Result<InvoiceState, String> {
        let lnd = self.lnd.clone();
        let payment_hash = payment_hash.to_owned();
        match tokio::task::spawn_blocking(move || lnd.lookup_invoice(&payment_hash)).await {
            Ok(result) => result,
            Err(_) => Err("the lookup task failed".to_owned()),
        }
    }

    /// Polls LND until the invoice is settled, canceled or expired. A settled
    /// zap gets its receipt.
    async fn watch(&self, pending: Pending) {
        let hash = pending.invoice.payment_hash.clone();
        let mut failures = 0u32;
        loop {
            tokio::time::sleep(POLL_INTERVAL).await;
            match self.lookup(&hash).await {
                Ok(InvoiceState::Settled {
                    preimage,
                    settle_date,
                }) => {
                    self.settled(&pending, &preimage, settle_date).await;
                    return;
                }
                Ok(InvoiceState::Canceled) => {
                    log(&format!("invoice canceled payment_hash={hash}"));
                    return;
                }
                Ok(InvoiceState::Open) => failures = 0,
                Err(error) => {
                    failures += 1;
                    if failures == 1 || failures.is_multiple_of(20) {
                        log(&format!("lookup failed payment_hash={hash}: {error}"));
                    }
                }
            }
            // Checked after the lookup, so a payment in the last moment is
            // still seen.
            if unix_now() > pending.invoice.expires_at.saturating_add(2) {
                log(&format!("invoice expired unpaid payment_hash={hash}"));
                return;
            }
        }
    }

    async fn settled(&self, pending: &Pending, preimage: &str, settle_date: u64) {
        let hash = &pending.invoice.payment_hash;
        let matches = unhex(preimage).is_some_and(|bytes| hex(&sha256(&bytes)) == *hash);
        if !matches {
            log(&format!(
                "invoice settled payment_hash={hash}, but its preimage does not match; no receipt"
            ));
            return;
        }
        let Some(zap) = &pending.zap else {
            log(&format!(
                "invoice settled payment_hash={hash} (plain payment, no receipt)"
            ));
            return;
        };
        let settle_date = if settle_date == 0 {
            unix_now()
        } else {
            settle_date
        };
        let receipt = build_receipt(
            &self.keys.provider,
            &self.keys.recipient.public_key(),
            zap,
            &pending.invoice.bolt11,
            preimage,
            settle_date,
        );
        match receipt {
            Ok(receipt) => {
                let published = self.publish(&receipt, &zap.relays).await;
                log(&format!(
                    "invoice settled payment_hash={hash} receipt={} relays={published}",
                    receipt.id
                ));
            }
            Err(error) => log(&format!(
                "invoice settled payment_hash={hash}, but the receipt could not be made: {error}"
            )),
        }
    }

    /// Publishes to every loopback relay in the list; returns how many took
    /// it. The lab relay is in this process and gets the event directly.
    async fn publish(&self, event: &Event, relays: &[String]) -> usize {
        let mut done: Vec<SocketAddr> = Vec::new();
        let mut published = 0;
        for url in relays {
            let Some(address) = loopback_relay(url) else {
                log("receipt: a relay that is not ws:// to a loopback address was skipped");
                continue;
            };
            if done.contains(&address) {
                continue;
            }
            done.push(address);
            let result = if address == self.relay_address {
                match self.relay.add_event(event.clone()).await {
                    Ok(status) if status.is_success() => Ok(()),
                    Ok(_) => Err("the lab relay did not keep it".to_owned()),
                    Err(error) => Err(error.to_string()),
                }
            } else {
                send_to_relay(address, event).await
            };
            match result {
                Ok(()) => published += 1,
                Err(error) => log(&format!("receipt: ws://{address} failed: {error}")),
            }
        }
        published
    }
}

/// Sends one event to another relay on this PC. `address` is loopback: the
/// caller got it from `loopback_relay`.
async fn send_to_relay(address: SocketAddr, event: &Event) -> Result<(), String> {
    let url = format!("ws://{address}");
    let client = Client::default();
    let sent = tokio::time::timeout(PUBLISH_TIMEOUT, async {
        client
            .add_relay(url.as_str())
            .and_connect()
            .await
            .map_err(|error| error.to_string())?;
        let output = client
            .send_event(event)
            .to([url.as_str()])
            .ok_timeout(PUBLISH_TIMEOUT)
            .await
            .map_err(|error| error.to_string())?;
        if output.success.is_empty() {
            return Err("the relay did not accept it".to_owned());
        }
        Ok(())
    })
    .await;
    client.shutdown().await;
    sent.unwrap_or_else(|_| Err("timed out".to_owned()))
}

// ---- The HTTPS server -------------------------------------------------------

/// TLS 1.3 only, the `ring` provider, HTTP/1.1 by ALPN, no client
/// certificate, no session tickets.
fn tls_server_config(dir: &Path) -> Result<Arc<rustls::ServerConfig>, String> {
    let certificate = CertificateDer::from(read_capped(&dir.join(CERT_FILE))?);
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(read_capped(&dir.join(KEY_FILE))?));
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|error| error.to_string())?
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .map_err(|error| format!("the lab certificate or key was refused: {error}"))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    config.send_tls13_tickets = 0;
    Ok(Arc::new(config))
}

fn head_end(buffer: &[u8]) -> Option<usize> {
    buffer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|position| position + 4)
}

/// Reads one request head, at most `MAX_REQUEST_BYTES`.
async fn read_head<S: AsyncRead + Unpin>(stream: &mut S) -> Result<Vec<u8>, HttpRefusal> {
    let mut buffer = Vec::with_capacity(2048);
    let mut chunk = [0u8; 2048];
    loop {
        if let Some(end) = head_end(&buffer) {
            buffer.truncate(end);
            return Ok(buffer);
        }
        if buffer.len() >= MAX_REQUEST_BYTES {
            return Err(HttpRefusal(431));
        }
        let room = (MAX_REQUEST_BYTES - buffer.len()).min(chunk.len());
        match stream.read(&mut chunk[..room]).await {
            Ok(0) | Err(_) => return Err(HttpRefusal(400)),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
        }
    }
}

/// One request, one response, then the connection is closed. Returns the
/// invoice to watch when one was handed out and the reply was delivered: an
/// invoice nobody received is not watched.
async fn serve_connection<S>(provider: &Provider, mut stream: S) -> Option<Pending>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let request = match tokio::time::timeout(REQUEST_TIMEOUT, read_head(&mut stream)).await {
        Ok(Ok(head)) => parse_request(&head),
        Ok(Err(refusal)) => Err(refusal),
        Err(_) => Err(HttpRefusal(408)),
    };
    // The log names the path only: a query can hold a comment.
    let (what, reply) = match request {
        Ok(request) => {
            let reply = provider.respond(&request).await;
            (format!("GET {}", request.path), reply)
        }
        Err(HttpRefusal(status)) => (
            "request".to_owned(),
            Reply::plain(Response::refusal(status), "refused"),
        ),
    };
    let written = async {
        stream.write_all(&reply.response.to_bytes()).await?;
        stream.flush().await?;
        stream.shutdown().await
    }
    .await;
    log(&format!(
        "{what} {} {}{}",
        reply.response.status,
        reply.label,
        if written.is_ok() {
            ""
        } else {
            " (reply not delivered)"
        },
    ));
    reply.pending.filter(|_| written.is_ok())
}

async fn serve(options: &Options) -> Result<(), String> {
    let keys = load_keys(&options.dir)?;
    let tls = TlsAcceptor::from(tls_server_config(&options.dir)?);

    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let relay_address = SocketAddr::new(loopback, options.relay_port);
    let relay = LocalRelay::builder()
        .addr(loopback)
        .port(options.relay_port)
        .build();
    relay
        .run()
        .await
        .map_err(|error| format!("the lab relay could not listen on {relay_address}: {error}"))?;

    let https_address = SocketAddr::new(loopback, HTTPS_PORT);
    let listener = TcpListener::bind(https_address)
        .await
        .map_err(|error| format!("could not listen on {https_address}: {error}"))?;

    let lnd = Arc::new(DockerLnd {
        container: options.container.clone(),
    });
    let provider = Arc::new(Provider::new(keys.clone(), lnd, relay, relay_address));
    provider.publish_profile().await?;

    // Written only now, with both ports held: the pid in it is the server's.
    let run_dir = options.dir.join(RUN_DIR);
    std::fs::create_dir_all(&run_dir)
        .and_then(|()| std::fs::write(run_dir.join(PID_FILE), std::process::id().to_string()))
        .map_err(|error| format!("{}: {error}", run_dir.display()))?;

    log(&format!(
        "READY recipient={} address={LAB_ADDRESS} https={https_address} relay=ws://{relay_address} provider={} lnd={}",
        npub(&keys.recipient.public_key()),
        keys.provider.public_key().to_hex(),
        options.container,
    ));

    // Runs until the process is stopped (Ctrl+C, or `down.ps1`).
    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let (tcp, _) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(error) => {
                log(&format!("accept failed: {error}"));
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            continue;
        };
        let (tls, provider) = (tls.clone(), provider.clone());
        tokio::spawn(async move {
            let _ = tcp.set_nodelay(true);
            let pending = match tokio::time::timeout(REQUEST_TIMEOUT, tls.accept(tcp)).await {
                Ok(Ok(stream)) => serve_connection(&provider, stream).await,
                _ => None,
            };
            // The connection is over. The watch that may follow runs for the
            // invoice's whole life and holds its own place, not this one.
            drop(permit);
            if let Some(pending) = pending {
                provider.watch(pending).await;
            }
        });
    }
}

fn init(options: &Options) -> Result<(), String> {
    let (keys, created) = init_keys(&options.dir)?;
    println!("keys={}", if created { "created" } else { "kept" });
    println!("recipient_npub={}", npub(&keys.recipient.public_key()));
    println!("recipient_pubkey={}", keys.recipient.public_key().to_hex());
    println!("provider_pubkey={}", keys.provider.public_key().to_hex());
    println!("lightning_address={LAB_ADDRESS}");
    Ok(())
}

#[tokio::main]
async fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = match parse_args(&arguments) {
        Ok(options) => match options.action {
            Action::Init => init(&options),
            Action::Serve => serve(&options).await,
        },
        Err(usage) => Err(usage),
    };
    if let Err(error) = result {
        // To stdout as well, so the one log file the lab keeps has it.
        log(&format!("ERROR {error}"));
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    /// The provider listens where a lab build dials.
    #[cfg(feature = "zap-lab")]
    #[test]
    fn https_port_is_the_lab_clients_port() {
        assert_eq!(super::HTTPS_PORT, nosblox_social::zap_lab::LAB_HTTPS_PORT);
        assert_eq!(super::HTTPS_PORT, if cfg!(windows) { 443 } else { 8443 });
    }

    use super::*;
    use lightning_invoice::{InvoiceBuilder, PayeePubKey, PaymentSecret};
    use nosblox_social::zap_invoice::{InvoiceBinding, ZapNetwork, check_invoice};
    use nosblox_social::zap_lnurl::{
        PayAddress, PayRequest, parse_invoice_reply, parse_lud16, parse_pay_request,
    };
    use nosblox_social::zap_receipt::ReceiptExpectation;
    use nosblox_social::zap_request::{SignedZapRequest, ZapRequestParts, anonymous_zap_request};
    use std::collections::HashMap;
    use std::ops::Deref;
    use std::sync::Mutex;

    // ---- Fixtures -----------------------------------------------------------

    /// `bitcoin::secp256k1::PublicKey`, named through a public projection
    /// because `bitcoin` is not a direct dependency of this crate.
    type NodePublicKey = <PayeePubKey as Deref>::Target;

    /// The private key of the published BOLT 11 examples: a synthetic test
    /// key. It guards nothing and only signs fixture invoices here.
    const NODE_SECRET_HEX: &str =
        "e126f68f7eafcc8b74f54d269fe206be715000f94dac067d1c04a8ca3b2db734";

    /// Stands in for the LND node in tests: it signs invoices itself and is
    /// told when one is paid. The real node is `DockerLnd`.
    struct FakeLnd {
        currency: Currency,
        /// Payment hash -> (preimage, settle time).
        invoices: Mutex<HashMap<String, (String, Option<u64>)>>,
    }

    impl FakeLnd {
        fn new(currency: Currency) -> Arc<Self> {
            Arc::new(Self {
                currency,
                invoices: Mutex::new(HashMap::new()),
            })
        }

        fn settle(&self, payment_hash: &str, at: u64) {
            let mut invoices = self.invoices.lock().unwrap();
            invoices.get_mut(payment_hash).unwrap().1 = Some(at);
        }
    }

    impl Lnd for FakeLnd {
        fn add_invoice(
            &self,
            amount_msat: u64,
            description_hash: &[u8; 32],
        ) -> Result<String, String> {
            let mut invoices = self.invoices.lock().unwrap();
            let preimage = sha256(format!("fixture preimage {}", invoices.len()).as_bytes());
            let payment_hash = hex(&sha256(&preimage));
            let secp = Default::default();
            let secret = NODE_SECRET_HEX.parse().unwrap();
            let _node: NodePublicKey = NodePublicKey::from_secret_key(&secp, &secret);
            let invoice = InvoiceBuilder::new(self.currency.clone())
                .amount_milli_satoshis(amount_msat)
                .description_hash(hex(description_hash).parse().unwrap())
                .payment_hash(payment_hash.parse().unwrap())
                .payment_secret(PaymentSecret([7; 32]))
                .duration_since_epoch(Duration::from_secs(unix_now()))
                .expiry_time(Duration::from_secs(INVOICE_EXPIRY_SECS))
                .min_final_cltv_expiry_delta(144)
                .build_signed(|hash| secp.sign_ecdsa_recoverable(hash, &secret))
                .unwrap()
                .to_string();
            invoices.insert(payment_hash, (hex(&preimage), None));
            Ok(invoice)
        }

        fn lookup_invoice(&self, payment_hash: &str) -> Result<InvoiceState, String> {
            let invoices = self.invoices.lock().unwrap();
            match invoices.get(payment_hash) {
                Some((preimage, Some(settle_date))) => Ok(InvoiceState::Settled {
                    preimage: preimage.clone(),
                    settle_date: *settle_date,
                }),
                Some((_, None)) => Ok(InvoiceState::Open),
                None => Err("unknown invoice".to_owned()),
            }
        }
    }

    fn lab_keys() -> LabKeys {
        LabKeys {
            provider: Keys::generate(),
            recipient: Keys::generate(),
        }
    }

    /// A provider over a real in-process relay on a free loopback port.
    async fn provider(lnd: Arc<FakeLnd>) -> Provider {
        let relay = LocalRelay::new();
        relay.run().await.unwrap();
        let address = loopback_relay(relay.url().await.as_str()).unwrap();
        Provider::new(lab_keys(), lnd, relay, address)
    }

    fn request(target: &str) -> Request {
        parse_target(target).unwrap()
    }

    /// The pay request as nosblox's own client reads it.
    async fn client_pay_request(provider: &Provider) -> (PayAddress, PayRequest) {
        let address = parse_lud16(LAB_ADDRESS).unwrap();
        assert_eq!(address.url.as_str(), pay_url());
        let reply = provider.respond(&request(address.url.target())).await;
        assert_eq!(reply.response.status, 200);
        assert!(reply.pending.is_none());
        let pay = parse_pay_request(reply.response.body.as_bytes()).unwrap();
        (address, pay)
    }

    fn client_zap(
        provider: &Provider,
        address: &PayAddress,
        relays: &[String],
        amount_sat: u64,
    ) -> SignedZapRequest {
        anonymous_zap_request(&ZapRequestParts {
            recipient: provider.keys.recipient.public_key(),
            relays,
            amount_sat,
            address,
            comment: "thanks & <more> \u{fc}n\u{ef}code \"quoted\"",
            created_at: unix_now(),
        })
        .unwrap()
    }

    async fn fetch_from(relay: SocketAddr, filter: nostr::filter::Filter) -> Vec<Event> {
        let url = format!("ws://{relay}");
        let client = Client::default();
        client.add_relay(url.as_str()).and_connect().await.unwrap();
        let events = client
            .fetch_events(filter)
            .timeout(Duration::from_secs(5))
            .await
            .unwrap();
        client.shutdown().await;
        events.iter().cloned().collect()
    }

    async fn receipts(provider: &Provider) -> Vec<Event> {
        fetch_from(
            provider.relay_address,
            nostr::filter::Filter::new().kind(Kind::ZapReceipt),
        )
        .await
    }

    /// A signed event with the given kind and tags, as JSON.
    fn zap_json(keys: &Keys, kind: Kind, tags: &[&[&str]]) -> String {
        let tags: Vec<Tag> = tags
            .iter()
            .map(|tag| Tag::parse(tag.iter().copied()).unwrap())
            .collect();
        EventBuilder::new(kind, "hi")
            .tags(tags)
            .finalize(keys)
            .unwrap()
            .as_json()
    }

    fn error_reason(response: &Response) -> String {
        let value: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(value["status"], "ERROR");
        value["reason"].as_str().unwrap().to_owned()
    }

    fn tag_lists(event: &Event) -> Vec<Vec<String>> {
        event
            .tags
            .iter()
            .map(|tag| tag.as_slice().to_vec())
            .collect()
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "nosblox-lab-provider-{}-{name}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn head(first_line: &str, headers: &[&str]) -> Vec<u8> {
        let mut text = format!("{first_line}\r\n");
        for header in headers {
            text.push_str(header);
            text.push_str("\r\n");
        }
        text.push_str("\r\n");
        text.into_bytes()
    }

    fn arguments(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    // ---- Request line, query and percent-decoding ------------------------------

    #[test]
    fn percent_decoding_is_strict() {
        assert_eq!(
            percent_decode("%7B%22a%22%3A1%7D").as_deref(),
            Some("{\"a\":1}")
        );
        assert_eq!(percent_decode("%C3%BC%20x").as_deref(), Some("\u{fc} x"));
        assert_eq!(percent_decode("%c3%bc").as_deref(), Some("\u{fc}"));
        // A plus sign stays a plus sign.
        assert_eq!(percent_decode("a+b").as_deref(), Some("a+b"));
        assert_eq!(percent_decode("").as_deref(), Some(""));
        for bad in ["%", "%4", "%zz", "%4g", "abc%", "%ff", "%C3"] {
            assert_eq!(percent_decode(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_target_is_split_into_a_path_and_decoded_pairs() {
        assert_eq!(
            parse_target("/.well-known/lnurlp/tips"),
            Some(Request {
                path: PAY_PATH.to_owned(),
                query: vec![],
            })
        );
        let parsed = parse_target("/lnurlp/tips/callback?amount=21000&comment=a%20b%26c").unwrap();
        assert_eq!(parsed.path, CALLBACK_PATH);
        assert_eq!(
            parsed.query,
            vec![
                ("amount".to_owned(), "21000".to_owned()),
                ("comment".to_owned(), "a b&c".to_owned()),
            ]
        );
        // An empty value is a value.
        assert_eq!(
            parse_target("/x?comment=").unwrap().query,
            vec![("comment".to_owned(), String::new())]
        );
        for bad in [
            "",
            "lnurlp/tips",
            "https://pay.nosblox-lab.test/x",
            "/x?amount",
            "/x?=1",
            "/x?amount=1&amount=2",
            "/x?amount=1&",
            "/x?amount=%zz",
            "/x#fragment",
            "/x?a=1#f",
            "/%2e%2e/x",
            "/x?a=\u{fc}",
            "/x?a=1&b=2&c=3&d=4&e=5&f=6&g=7&h=8&i=9",
        ] {
            assert_eq!(parse_target(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_a_get_over_http_1_1_for_the_lab_host_is_parsed() {
        let host = "Host: pay.nosblox-lab.test";
        // Exactly what nosblox sends.
        let good = head(
            "GET /.well-known/lnurlp/tips HTTP/1.1",
            &[
                host,
                "User-Agent: lnurl-pay-client",
                "Accept: application/json",
                "Connection: close",
            ],
        );
        assert_eq!(parse_request(&good).unwrap().path, PAY_PATH);
        let with_port = format!("host: PAY.nosblox-lab.test:{HTTPS_PORT}");
        let with_port = head("GET /x HTTP/1.1", &[with_port.as_str()]);
        assert_eq!(parse_request(&with_port).unwrap().path, "/x");

        let other_port = "Host: pay.nosblox-lab.test:9443";
        let cases: [(Vec<u8>, u16); 10] = [
            (head("POST /x HTTP/1.1", &[host]), 405),
            (head("HEAD /x HTTP/1.1", &[host]), 405),
            (head("GET /x HTTP/1.0", &[host]), 505),
            (head("GET /x HTTP/1.1", &[]), 400),
            (head("GET /x HTTP/1.1", &["Host: example.test"]), 400),
            (head("GET /x HTTP/1.1", &[other_port]), 400),
            (head("GET /x HTTP/1.1", &[host, host]), 400),
            (head("GET /x HTTP/1.1", &[host, "Content-Length: 5"]), 400),
            (
                head("GET /x HTTP/1.1", &[host, "Transfer-Encoding: chunked"]),
                400,
            ),
            (head("GET /x?a HTTP/1.1", &[host]), 400),
        ];
        for (bytes, status) in cases {
            assert_eq!(
                parse_request(&bytes),
                Err(HttpRefusal(status)),
                "{}",
                String::from_utf8_lossy(&bytes)
            );
        }
        assert_eq!(
            parse_request(b"GET /x HTTP/1.1\r\nHost"),
            Err(HttpRefusal(400))
        );
        assert_eq!(
            parse_request(b"\x16\x03\x01\r\n\r\n"),
            Err(HttpRefusal(400))
        );
    }

    #[test]
    fn a_response_always_has_a_length_and_closes() {
        let response = Response::ok(&json!({"pr": "lnbcrt1", "routes": []}));
        let bytes = response.to_bytes();
        let mut headers = [httparse::EMPTY_HEADER; 16];
        let mut parsed = httparse::Response::new(&mut headers);
        let httparse::Status::Complete(body_start) = parsed.parse(&bytes).unwrap() else {
            panic!("incomplete response");
        };
        assert_eq!(parsed.code, Some(200));
        assert_eq!(parsed.version, Some(1));
        let header = |name: &str| -> Vec<String> {
            parsed
                .headers
                .iter()
                .filter(|header| header.name.eq_ignore_ascii_case(name))
                .map(|header| String::from_utf8_lossy(header.value).into_owned())
                .collect()
        };
        let body = &bytes[body_start..];
        assert_eq!(header("content-length"), vec![body.len().to_string()]);
        assert_eq!(header("content-type"), vec!["application/json"]);
        assert_eq!(header("connection"), vec!["close"]);
        // What nosblox refuses: a second framing, compression, a redirect.
        for absent in [
            "transfer-encoding",
            "content-encoding",
            "location",
            "set-cookie",
        ] {
            assert!(header(absent).is_empty(), "{absent}");
        }
        assert_eq!(
            serde_json::from_slice::<Value>(body).unwrap(),
            json!({"pr": "lnbcrt1", "routes": []})
        );
        // A non-ASCII body is counted in bytes.
        let bytes = Response::lnurl_error("\u{fc}").to_bytes();
        let split = head_end(&bytes).unwrap();
        let text = String::from_utf8_lossy(&bytes[..split]).into_owned();
        assert!(text.contains(&format!("Content-Length: {}\r\n", bytes.len() - split)));
    }

    // ---- Pay request ----------------------------------------------------------

    #[test]
    fn the_pay_request_has_the_lud_06_lud_12_and_nip_57_fields() {
        let keys = lab_keys();
        let metadata = metadata();
        let value = pay_request_json(&metadata, &keys.provider.public_key());
        let object = value.as_object().unwrap();
        let mut names: Vec<&str> = object.keys().map(String::as_str).collect();
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "allowsNostr",
                "callback",
                "commentAllowed",
                "maxSendable",
                "metadata",
                "minSendable",
                "nostrPubkey",
                "tag",
            ]
        );
        assert_eq!(value["tag"], "payRequest");
        assert_eq!(
            value["callback"],
            "https://pay.nosblox-lab.test/lnurlp/tips/callback"
        );
        assert_eq!(value["minSendable"], json!(1_000));
        assert_eq!(value["maxSendable"], json!(1_000_000_000u64));
        assert_eq!(value["commentAllowed"], json!(280));
        assert_eq!(value["allowsNostr"], json!(true));
        assert_eq!(value["nostrPubkey"], keys.provider.public_key().to_hex());
        // `metadata` is a string that holds a JSON array of pairs.
        let pairs: Vec<(String, String)> =
            serde_json::from_str(value["metadata"].as_str().unwrap()).unwrap();
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].0, "text/plain");
        assert_eq!(
            pairs[1],
            ("text/identifier".to_owned(), LAB_ADDRESS.to_owned())
        );
        // nosblox's own parser takes it, with zaps on.
        let pay = parse_pay_request(value.to_string().as_bytes()).unwrap();
        assert_eq!(pay.nostr_pubkey, Some(keys.provider.public_key()));
        assert_eq!((pay.min_sat, pay.max_sat), (1, 1_000_000));
        assert_eq!(pay.comment_max(), 280);
        assert_eq!(pay.callback_domain(), LAB_HOST);
    }

    // ---- Zap request validation -------------------------------------------------

    #[test]
    fn a_zap_request_must_pass_nip_57_appendix_d() {
        let sender = Keys::generate();
        let recipient = Keys::generate().public_key();
        let p = recipient.to_hex();
        let other_p = Keys::generate().public_key().to_hex();
        let lnurl = pay_lnurl().unwrap();
        let relays: &[&str] = &["relays", "ws://127.0.0.1:7447", "ws://127.0.0.1:7448"];
        let check = |json: &str| validate_zap_request(json, 21_000, &recipient);
        let zap = |tags: &[&[&str]]| zap_json(&sender, Kind::ZapRequest, tags);

        // Good: what nosblox sends.
        let good = zap(&[relays, &["amount", "21000"], &["lnurl", &lnurl], &["p", &p]]);
        let parsed = check(&good).unwrap();
        assert_eq!(parsed.raw, good);
        assert_eq!(parsed.event.pubkey, sender.public_key());
        assert_eq!(
            parsed.relays,
            ["ws://127.0.0.1:7447", "ws://127.0.0.1:7448"]
        );
        // Good: no amount and no lnurl tag, one e and one a.
        let event_id = "11".repeat(32);
        let second_id = "22".repeat(32);
        let coordinate = format!("30023:{other_p}:x");
        assert!(
            check(&zap(&[
                relays,
                &["p", &p],
                &["e", &event_id],
                &["a", &coordinate]
            ]))
            .is_ok()
        );

        let refused: Vec<(String, &str)> = vec![
            // Wrong p.
            (
                zap(&[relays, &["p", &other_p]]),
                "the zap request is for another recipient",
            ),
            // Two p tags, the right one included.
            (
                zap(&[relays, &["p", &p], &["p", &other_p]]),
                "the zap request must have exactly one p tag",
            ),
            // No p tag.
            (
                zap(&[relays]),
                "the zap request must have exactly one p tag",
            ),
            // Amount mismatch.
            (
                zap(&[relays, &["amount", "21001"], &["p", &p]]),
                "the zap request amount is not the requested amount",
            ),
            // An amount that is not a number.
            (
                zap(&[relays, &["amount", "21000 "], &["p", &p]]),
                "the zap request amount is not the requested amount",
            ),
            // Missing relays.
            (
                zap(&[&["amount", "21000"], &["p", &p]]),
                "the zap request must have one relays tag",
            ),
            // A relays tag with no relay.
            (
                zap(&[&["relays"], &["p", &p]]),
                "the zap request must have one relays tag",
            ),
            // Two e tags.
            (
                zap(&[relays, &["p", &p], &["e", &event_id], &["e", &second_id]]),
                "the zap request has more than one e or P tag",
            ),
            // Two P tags.
            (
                zap(&[relays, &["p", &p], &["P", &other_p], &["P", &p]]),
                "the zap request has more than one e or P tag",
            ),
            // Two a tags, and an a tag that is not a coordinate.
            (
                zap(&[relays, &["p", &p], &["a", &coordinate], &["a", &coordinate]]),
                "the zap request must have at most one a tag, an event coordinate",
            ),
            (
                zap(&[relays, &["p", &p], &["a", "30023:nobody:x"]]),
                "the zap request must have at most one a tag, an event coordinate",
            ),
            // Another account's lnurl.
            (
                zap(&[relays, &["lnurl", "lnurl1xyz"], &["p", &p]]),
                "the zap request lnurl is not this account's",
            ),
            // Not kind 9734.
            (
                zap_json(&sender, Kind::TextNote, &[relays, &["p", &p]]),
                "the zap request is not kind 9734",
            ),
            ("{}".to_owned(), "the zap request is not an event"),
            ("not json".to_owned(), "the zap request is not an event"),
        ];
        for (json, reason) in &refused {
            assert_eq!(check(json).unwrap_err(), *reason, "{json}");
        }

        // A bad signature: one hex digit of `sig` changed.
        let mut value: Value = serde_json::from_str(&good).unwrap();
        let sig = value["sig"].as_str().unwrap().to_owned();
        let flipped = if sig.starts_with('0') { "1" } else { "0" };
        value["sig"] = json!(format!("{flipped}{}", &sig[1..]));
        assert_eq!(
            check(&value.to_string()).unwrap_err(),
            "the zap request has a bad id or signature"
        );
        // A bad id: the content changed after signing.
        let mut value: Value = serde_json::from_str(&good).unwrap();
        value["content"] = json!("changed");
        assert_eq!(
            check(&value.to_string()).unwrap_err(),
            "the zap request has a bad id or signature"
        );
        // Too large.
        let padded = format!("{good}{}", " ".repeat(MAX_ZAP_REQUEST_BYTES));
        assert_eq!(check(&padded).unwrap_err(), "the zap request is too large");
    }

    #[test]
    fn the_description_hash_is_the_zap_request_or_the_metadata() {
        let sender = Keys::generate();
        let recipient = Keys::generate().public_key();
        let metadata = metadata();
        assert_eq!(
            description_hash(&metadata, None),
            sha256(metadata.as_bytes())
        );
        let raw = zap_json(
            &sender,
            Kind::ZapRequest,
            &[
                &["relays", "ws://127.0.0.1:7447"],
                &["p", &recipient.to_hex()],
            ],
        );
        // Spaces around the JSON are part of what was sent, so of the hash.
        let spaced = format!(" {raw} ");
        let zap = validate_zap_request(&spaced, 21_000, &recipient).unwrap();
        assert_eq!(
            description_hash(&metadata, Some(&zap)),
            sha256(spaced.as_bytes())
        );
        assert_ne!(
            description_hash(&metadata, Some(&zap)),
            sha256(raw.as_bytes())
        );
    }

    #[test]
    fn a_callback_needs_an_amount_in_range_and_known_names() {
        let recipient = Keys::generate().public_key();
        let query = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect()
        };
        let parsed = parse_callback(&query(&[("amount", "1000")]), &recipient).unwrap();
        assert_eq!((parsed.amount_msat, parsed.zap), (1_000, None));
        let comment = "c".repeat(COMMENT_ALLOWED);
        let largest = query(&[
            ("amount", "1000000000"),
            ("comment", &comment),
            ("lnurl", "x"),
        ]);
        assert!(parse_callback(&largest, &recipient).is_ok());
        let long = "c".repeat(COMMENT_ALLOWED + 1);
        let not_a_number = "the amount is not a whole number of millisatoshi";
        let out_of_range = "the amount is outside the sendable range";
        for (pairs, reason) in [
            (query(&[]), "the amount is missing"),
            (query(&[("comment", "hi")]), "the amount is missing"),
            (query(&[("amount", "")]), not_a_number),
            (query(&[("amount", "+21000")]), not_a_number),
            (query(&[("amount", "21.5")]), not_a_number),
            (query(&[("amount", "99999999999999999999")]), not_a_number),
            (query(&[("amount", "999")]), out_of_range),
            (query(&[("amount", "1000000001")]), out_of_range),
            (
                query(&[("amount", "1000"), ("comment", &long)]),
                "the comment is too long",
            ),
            (
                query(&[("amount", "1000"), ("redirect", "x")]),
                "unknown query parameter",
            ),
            (
                query(&[("amount", "1000"), ("nostr", "{}")]),
                "the zap request is not an event",
            ),
        ] {
            assert_eq!(parse_callback(&pairs, &recipient).unwrap_err(), reason);
        }
    }

    // ---- lncli output and invoices ----------------------------------------------

    fn base64(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let mut triple = [0u8; 3];
            triple[..chunk.len()].copy_from_slice(chunk);
            let value = u32::from_be_bytes([0, triple[0], triple[1], triple[2]]);
            for index in 0..4 {
                if index <= chunk.len() {
                    let six = (value >> (18 - 6 * index)) & 0x3f;
                    out.push(char::from(TABLE[six as usize]));
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    #[test]
    fn lncli_output_is_parsed_with_hex_or_base64_bytes() {
        let added = json!({
            "r_hash": "aa", "payment_request": "lnbcrt1x", "add_index": "1", "payment_addr": "bb",
        });
        assert_eq!(parse_add_invoice(&added.to_string()).unwrap(), "lnbcrt1x");
        assert!(parse_add_invoice("{}").is_err());
        assert!(parse_add_invoice("[lncli] rpc error").is_err());

        let open = json!({"state": "OPEN", "settled": false, "settle_date": "0", "r_preimage": ""});
        assert_eq!(
            parse_lookup_invoice(&open.to_string()).unwrap(),
            InvoiceState::Open
        );
        let accepted = json!({"state": "ACCEPTED", "settled": false});
        assert_eq!(
            parse_lookup_invoice(&accepted.to_string()).unwrap(),
            InvoiceState::Open
        );
        let canceled = json!({"state": "CANCELED", "settled": false});
        assert_eq!(
            parse_lookup_invoice(&canceled.to_string()).unwrap(),
            InvoiceState::Canceled
        );

        let preimage = sha256(b"fixture");
        let expected = InvoiceState::Settled {
            preimage: hex(&preimage),
            settle_date: 1_800_000_000,
        };
        // Bytes as hex and int64 as a string: what lncli is expected to print.
        let settled_hex = json!({
            "state": "SETTLED", "settled": true, "settle_date": "1800000000",
            "r_preimage": hex(&preimage),
        });
        assert_eq!(
            parse_lookup_invoice(&settled_hex.to_string()).unwrap(),
            expected
        );
        // Bytes as base64 and a JSON number: plain protojson.
        let settled_base64 = json!({
            "state": "SETTLED", "settle_date": 1_800_000_000u64, "r_preimage": base64(&preimage),
        });
        assert_eq!(
            parse_lookup_invoice(&settled_base64.to_string()).unwrap(),
            expected
        );
        // Settled with no usable preimage is an error, not a receipt.
        assert!(parse_lookup_invoice(r#"{"state": "SETTLED"}"#).is_err());
        assert!(parse_lookup_invoice(r#"{"state": "SETTLED", "r_preimage": "abcd"}"#).is_err());
        assert!(parse_lookup_invoice("").is_err());
    }

    #[test]
    fn base64_and_hex_decoding() {
        assert_eq!(unbase64("TWFu").as_deref(), Some(b"Man".as_slice()));
        assert_eq!(unbase64("TWE=").as_deref(), Some(b"Ma".as_slice()));
        assert_eq!(unbase64("TQ==").as_deref(), Some(b"M".as_slice()));
        assert_eq!(unbase64("TWFuTQ==").as_deref(), Some(b"ManM".as_slice()));
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(unbase64(&base64(&bytes)), Some(bytes));
        for bad in ["", "TWF", "T===", "TQ==TWFu", "TW=u", "TW-u", "TWFu\n"] {
            assert_eq!(unbase64(bad), None, "{bad:?}");
        }
        assert_eq!(unhex("00ffA1").as_deref(), Some([0u8, 255, 161].as_slice()));
        assert_eq!(unhex("0"), None);
        assert_eq!(unhex("zz"), None);
        assert_eq!(hex(&[0, 255, 161]), "00ffa1");
    }

    #[test]
    fn only_a_regtest_invoice_for_the_amount_and_hash_is_handed_out() {
        let hash = sha256(b"description");
        let regtest = FakeLnd::new(Currency::Regtest);
        let pr = regtest.add_invoice(21_000, &hash).unwrap();
        assert!(pr.starts_with("lnbcrt"));
        let invoice = check_lab_invoice(&pr, 21_000, &hash).unwrap();
        assert_eq!(invoice.bolt11, pr);
        assert!(
            regtest
                .invoices
                .lock()
                .unwrap()
                .contains_key(&invoice.payment_hash)
        );
        assert!(invoice.expires_at >= unix_now() + INVOICE_EXPIRY_SECS - 5);
        assert_eq!(
            check_lab_invoice(&pr, 21_001, &hash),
            Err("LND returned an invoice for another amount")
        );
        assert_eq!(
            check_lab_invoice(&pr, 21_000, &sha256(b"other")),
            Err("LND returned an invoice with another description hash")
        );
        assert_eq!(
            check_lab_invoice("lnbcrt1notaninvoice", 21_000, &hash),
            Err("LND returned no valid invoice")
        );
        for currency in [
            Currency::Bitcoin,
            Currency::BitcoinTestnet,
            Currency::Signet,
        ] {
            let other = FakeLnd::new(currency).add_invoice(21_000, &hash).unwrap();
            assert_eq!(
                check_lab_invoice(&other, 21_000, &hash),
                Err("LND returned an invoice that is not regtest")
            );
        }
    }

    // ---- Receipt --------------------------------------------------------------

    #[test]
    fn the_receipt_has_the_appendix_e_tags() {
        let keys = lab_keys();
        let sender = Keys::generate();
        let recipient = keys.recipient.public_key();
        let event_id = "11".repeat(32);
        let coordinate = format!("30023:{}:x", recipient.to_hex());
        let raw = zap_json(
            &sender,
            Kind::ZapRequest,
            &[
                &["relays", "ws://127.0.0.1:7447"],
                &["amount", "21000"],
                &["p", &recipient.to_hex()],
                &["e", &event_id],
                &["a", &coordinate],
            ],
        );
        let zap = validate_zap_request(&raw, 21_000, &recipient).unwrap();
        let preimage = "22".repeat(32);
        let receipt = build_receipt(
            &keys.provider,
            &recipient,
            &zap,
            "lnbcrt210n1fixture",
            &preimage,
            1_800_000_123,
        )
        .unwrap();
        assert_eq!(receipt.kind, Kind::ZapReceipt);
        assert_eq!(receipt.pubkey, keys.provider.public_key());
        assert_eq!(receipt.created_at.as_secs(), 1_800_000_123);
        assert_eq!(receipt.content, "");
        assert!(receipt.verify().is_ok());
        assert_eq!(
            tag_lists(&receipt),
            vec![
                vec!["p".to_owned(), recipient.to_hex()],
                vec!["P".to_owned(), sender.public_key().to_hex()],
                vec!["e".to_owned(), event_id],
                vec!["a".to_owned(), coordinate],
                vec!["bolt11".to_owned(), "lnbcrt210n1fixture".to_owned()],
                // The zap request exactly as it was received.
                vec!["description".to_owned(), raw],
                vec!["preimage".to_owned(), preimage],
            ]
        );
    }

    #[test]
    fn only_a_loopback_ip_relay_is_dialled() {
        let address = |text: &str| -> Option<SocketAddr> { Some(text.parse().unwrap()) };
        assert_eq!(
            loopback_relay("ws://127.0.0.1:7447"),
            address("127.0.0.1:7447")
        );
        assert_eq!(
            loopback_relay("ws://127.0.0.1:7447/"),
            address("127.0.0.1:7447")
        );
        assert_eq!(loopback_relay("ws://127.9.9.9:1"), address("127.9.9.9:1"));
        assert_eq!(loopback_relay("ws://[::1]:7447"), address("[::1]:7447"));
        for refused in [
            "wss://127.0.0.1:7447",
            "ws://localhost:7447",
            "ws://relay.example.test",
            "wss://relay.example.test",
            "ws://192.168.1.20:7447",
            "ws://10.0.0.1:7447",
            "ws://8.8.8.8:7447",
            "ws://0.0.0.0:7447",
            "ws://127.0.0.1",
            "ws://127.0.0.1:0",
            "ws://127.0.0.1:7447/path",
            "ws://127.0.0.1:7447?x=1",
            "ws://user@127.0.0.1:7447",
            "ws://127.0.0.1:7447@relay.example.test",
            "ws://[::ffff:8.8.8.8]:7447",
            "http://127.0.0.1:7447",
            "127.0.0.1:7447",
            "",
        ] {
            assert_eq!(loopback_relay(refused), None, "{refused}");
        }
    }

    // ---- Command line and keys --------------------------------------------------

    #[test]
    fn the_command_line_is_closed() {
        let dir = std::env::temp_dir().join("lab");
        let dir_text = dir.to_str().unwrap();
        let https_port = HTTPS_PORT.to_string();
        let serve = parse_args(&arguments(&["serve", "--dir", dir_text])).unwrap();
        assert_eq!(serve.action, Action::Serve);
        assert_eq!(serve.dir, dir);
        assert_eq!(serve.container, "nosblox-lab-lnd-recipient");
        assert_eq!(serve.relay_port, 7447);
        let custom = parse_args(&arguments(&[
            "serve",
            "--relay-port",
            "7448",
            "--container",
            "other_lnd.1",
            "--dir",
            dir_text,
        ]))
        .unwrap();
        assert_eq!(
            (custom.container.as_str(), custom.relay_port),
            ("other_lnd.1", 7448)
        );
        let init = parse_args(&arguments(&["init", "--dir", dir_text])).unwrap();
        assert_eq!(init.action, Action::Init);
        for bad in [
            vec![],
            vec!["serve"],
            vec!["run", "--dir", dir_text],
            vec!["serve", "--dir"],
            vec!["serve", "--dir", "relative/lab"],
            vec!["serve", "--dir", dir_text, "--dir", dir_text],
            vec!["serve", "--dir", dir_text, "--bind", "0.0.0.0"],
            vec!["serve", "--dir", dir_text, "--relay-port", "0"],
            vec![
                "serve",
                "--dir",
                dir_text,
                "--relay-port",
                https_port.as_str(),
            ],
            vec!["serve", "--dir", dir_text, "--relay-port", "65536"],
            vec!["serve", "--dir", dir_text, "--container", "-it"],
            vec!["serve", "--dir", dir_text, "--container", "a b"],
            vec!["serve", "--dir", dir_text, "--container", ""],
            vec!["serve", "--dir", dir_text, "--amount", "21"],
            vec!["init", "--dir", dir_text, "--container", "x"],
            vec!["init", "--dir", dir_text, "--relay-port", "7447"],
            vec!["check", "--dir", dir_text],
            vec!["pay", "--dir", dir_text],
        ] {
            assert!(parse_args(&arguments(&bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn init_makes_the_keys_once_and_never_overwrites_them() {
        let dir = TempDir::new("keys");
        let lab = dir.0.join("lab");
        let keys_path = lab.join(KEYS_FILE);
        let (first, created) = init_keys(&lab).unwrap();
        assert!(created);
        let text = std::fs::read_to_string(&keys_path).unwrap();
        let file: KeysFile = serde_json::from_str(&text).unwrap();
        assert_eq!(file.provider.len(), 64);
        assert_eq!(file.recipient.len(), 64);
        assert_ne!(file.provider, file.recipient);
        // A second init keeps the file byte for byte.
        let (second, created) = init_keys(&lab).unwrap();
        assert!(!created);
        assert_eq!(std::fs::read_to_string(&keys_path).unwrap(), text);
        assert_eq!(first.recipient.public_key(), second.recipient.public_key());
        assert_eq!(first.provider.public_key(), second.provider.public_key());
        // A damaged file is an error and is left alone.
        for damaged in [
            "{}".to_owned(),
            "not json".to_owned(),
            json!({"provider": file.provider, "recipient": "zz"}).to_string(),
            json!({"provider": file.provider, "recipient": file.provider}).to_string(),
            json!({"provider": file.provider, "recipient": file.recipient, "x": 1}).to_string(),
        ] {
            std::fs::write(&keys_path, &damaged).unwrap();
            assert!(init_keys(&lab).is_err(), "{damaged}");
            assert_eq!(std::fs::read_to_string(&keys_path).unwrap(), damaged);
        }
    }

    // ---- The whole exchange, against nosblox's own client code -------------------

    #[tokio::test]
    async fn a_zap_ends_in_a_receipt_that_nosblox_accepts() {
        let lnd = FakeLnd::new(Currency::Regtest);
        let provider = provider(lnd.clone()).await;
        let (address, pay) = client_pay_request(&provider).await;
        assert_eq!(pay.nostr_pubkey, Some(provider.keys.provider.public_key()));

        // The request, the callback URL and every check are the app's own.
        // A second relay on this PC, outside the provider's process.
        let second = LocalRelay::new();
        second.run().await.unwrap();
        let second_address = loopback_relay(second.url().await.as_str()).unwrap();
        let relays = [
            format!("ws://{}", provider.relay_address),
            // Never dialled: not loopback.
            "wss://relay.example.test".to_owned(),
            format!("ws://{second_address}"),
        ];
        let zap = client_zap(&provider, &address, &relays, 21);
        let callback = pay.zap_callback(&zap).unwrap();
        let reply = provider.respond(&request(callback.target())).await;
        assert_eq!(reply.response.status, 200);
        let pr = parse_invoice_reply(reply.response.body.as_bytes()).unwrap();
        let binding = InvoiceBinding::ZapRequest(zap.sha256());
        let invoice = check_invoice(&pr, 21_000, binding, unix_now(), ZapNetwork::Regtest).unwrap();
        // A production client (mainnet) refuses the same invoice.
        assert!(check_invoice(&pr, 21_000, binding, unix_now(), ZapNetwork::Mainnet).is_err());
        let pending = reply.pending.unwrap();
        assert_eq!(pending.invoice.payment_hash, invoice.payment_hash());
        assert_eq!(pending.zap.as_ref().unwrap().raw, zap.json());
        let expectation = ReceiptExpectation::new(&pay, &address, &zap, &invoice).unwrap();

        // Nothing is published before the node reports the payment.
        assert!(receipts(&provider).await.is_empty());
        let settled_at = unix_now();
        lnd.settle(invoice.payment_hash(), settled_at);
        provider.watch(pending).await;

        let found = receipts(&provider).await;
        assert_eq!(found.len(), 1);
        let receipt = &found[0];
        assert!(expectation.matches_filter(receipt));
        assert_eq!(expectation.check(receipt), Ok(()));
        assert_eq!(receipt.created_at.as_secs(), settled_at);
        // The other loopback relay named in the request has the same receipt.
        let filter = nostr::filter::Filter::new().kind(Kind::ZapReceipt);
        let elsewhere = fetch_from(second_address, filter).await;
        assert_eq!(elsewhere.len(), 1);
        assert_eq!(elsewhere[0].id, receipt.id);
        // The place among the pending invoices is free again.
        assert_eq!(provider.pending.available_permits(), MAX_PENDING_INVOICES);
    }

    #[tokio::test]
    async fn a_plain_payment_commits_to_the_metadata_and_gets_no_receipt() {
        let lnd = FakeLnd::new(Currency::Regtest);
        let provider = provider(lnd.clone()).await;
        let (_, pay) = client_pay_request(&provider).await;
        let callback = pay
            .private_callback(21, "a comment, with: punctuation")
            .unwrap();
        let reply = provider.respond(&request(callback.target())).await;
        let pr = parse_invoice_reply(reply.response.body.as_bytes()).unwrap();
        let binding = InvoiceBinding::PrivateTip;
        let invoice = check_invoice(&pr, 21_000, binding, unix_now(), ZapNetwork::Regtest).unwrap();
        // LUD-06: the description hash is SHA-256 of the metadata string that
        // the pay request carried.
        let pay_reply = provider.respond(&request(PAY_PATH)).await;
        let pay_json: Value = serde_json::from_str(&pay_reply.response.body).unwrap();
        let metadata = pay_json["metadata"].as_str().unwrap();
        assert!(check_lab_invoice(&pr, 21_000, &sha256(metadata.as_bytes())).is_ok());
        let pending = reply.pending.unwrap();
        assert!(pending.zap.is_none());
        lnd.settle(invoice.payment_hash(), unix_now());
        provider.watch(pending).await;
        assert!(receipts(&provider).await.is_empty());
    }

    #[tokio::test]
    async fn the_test_account_profile_is_on_the_lab_relay() {
        let provider = provider(FakeLnd::new(Currency::Regtest)).await;
        provider.publish_profile().await.unwrap();
        let recipient = provider.keys.recipient.public_key();
        let events = fetch_from(
            provider.relay_address,
            nostr::filter::Filter::new().author(recipient),
        )
        .await;
        let profile = events
            .iter()
            .find(|event| event.kind == Kind::Metadata)
            .unwrap();
        let content: Value = serde_json::from_str(&profile.content).unwrap();
        assert_eq!(content["lud16"], LAB_ADDRESS);
        assert!(content["name"].is_string());
        // nosblox's own selection takes it and resolves the lab address.
        let selected =
            nosblox_social::zap_lnurl::select_tip_profile(&recipient, &events, None).unwrap();
        assert_eq!(selected.address.address, LAB_ADDRESS);
        assert_eq!(selected.address.url.as_str(), pay_url());
        let list = events
            .iter()
            .find(|event| event.kind == Kind::RelayList)
            .unwrap();
        let url = format!("ws://{}", provider.relay_address);
        assert_eq!(tag_lists(list), vec![vec!["r".to_owned(), url]]);
    }

    #[tokio::test]
    async fn refusals_are_lnurl_errors_with_status_200() {
        let lnd = FakeLnd::new(Currency::Regtest);
        let provider = provider(lnd.clone()).await;
        let (address, pay) = client_pay_request(&provider).await;

        // Another user: an LNURL error that nosblox reports as a provider error.
        let reply = provider.respond(&request("/.well-known/lnurlp/bob")).await;
        assert_eq!(reply.response.status, 200);
        assert_eq!(error_reason(&reply.response), "unknown user");
        let error = parse_pay_request(reply.response.body.as_bytes()).unwrap_err();
        assert!(
            error.to_string().starts_with("ZAP_PROVIDER_ERROR"),
            "{error}"
        );

        for target in [
            "/lnurlp/tips/callback",
            "/lnurlp/tips/callback?amount=999",
            "/lnurlp/tips/callback?amount=21000&nostr=%7B%7D",
            "/lnurlp/tips/callback?amount=21000&pay=now",
            "/.well-known/lnurlp/tips?amount=21000",
        ] {
            let reply = provider.respond(&request(target)).await;
            assert_eq!(reply.response.status, 200, "{target}");
            assert!(!error_reason(&reply.response).is_empty(), "{target}");
            assert!(reply.pending.is_none(), "{target}");
        }
        // A zap for the recipient with another amount in the query.
        let relays = [format!("ws://{}", provider.relay_address)];
        let zap = client_zap(&provider, &address, &relays, 21);
        let callback = pay.zap_callback(&zap).unwrap();
        let wrong = callback
            .target()
            .replacen("amount=21000", "amount=22000", 1);
        assert_ne!(wrong, callback.target());
        let reply = provider.respond(&request(&wrong)).await;
        assert_eq!(
            error_reason(&reply.response),
            "the zap request amount is not the requested amount"
        );
        // No invoice was made for any of them.
        assert!(lnd.invoices.lock().unwrap().is_empty());

        // Other paths are plain 404s.
        for target in [
            "/",
            "/lnurlp/bob/callback?amount=21000",
            "/.well-known/nostr.json",
        ] {
            let reply = provider.respond(&request(target)).await;
            assert_eq!(reply.response.status, 404, "{target}");
        }
    }

    #[tokio::test]
    async fn an_invoice_that_is_not_regtest_is_never_handed_out() {
        let provider = provider(FakeLnd::new(Currency::Bitcoin)).await;
        let reply = provider
            .respond(&request("/lnurlp/tips/callback?amount=21000"))
            .await;
        assert_eq!(reply.response.status, 200);
        assert_eq!(
            error_reason(&reply.response),
            "the lab Lightning node made no invoice"
        );
        assert!(!reply.response.body.contains("lnbc"));
        assert!(reply.pending.is_none());
        assert!(reply.label.contains("not regtest"), "{}", reply.label);
        let error = parse_invoice_reply(reply.response.body.as_bytes()).unwrap_err();
        assert!(
            error.to_string().starts_with("ZAP_PROVIDER_ERROR"),
            "{error}"
        );
        assert_eq!(provider.pending.available_permits(), MAX_PENDING_INVOICES);
    }

    #[tokio::test]
    async fn unpaid_invoices_are_capped() {
        let provider = provider(FakeLnd::new(Currency::Regtest)).await;
        let target = "/lnurlp/tips/callback?amount=21000";
        let mut held = Vec::new();
        for _ in 0..MAX_PENDING_INVOICES {
            held.push(provider.respond(&request(target)).await.pending.unwrap());
        }
        let reply = provider.respond(&request(target)).await;
        assert!(reply.pending.is_none());
        assert_eq!(
            error_reason(&reply.response),
            "too many unpaid invoices; try again later"
        );
        held.pop();
        assert!(provider.respond(&request(target)).await.pending.is_some());
    }

    // ---- One connection ---------------------------------------------------------

    /// Sends `bytes` over an in-memory stream and returns the whole reply.
    async fn exchange(provider: &Provider, bytes: &[u8]) -> (String, Option<Pending>) {
        let (mut client, server) = tokio::io::duplex(4 * MAX_REQUEST_BYTES);
        client.write_all(bytes).await.unwrap();
        let pending = serve_connection(provider, server).await;
        let mut reply = Vec::new();
        client.read_to_end(&mut reply).await.unwrap();
        (String::from_utf8(reply).unwrap(), pending)
    }

    #[tokio::test]
    async fn one_connection_gets_one_reply_and_is_closed() {
        let provider = provider(FakeLnd::new(Currency::Regtest)).await;
        let get = |target: &str| {
            head(
                &format!("GET {target} HTTP/1.1"),
                &["Host: pay.nosblox-lab.test", "Connection: close"],
            )
        };
        let (reply, pending) = exchange(&provider, &get(PAY_PATH)).await;
        assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
        assert!(pending.is_none());
        let body = &reply[head_end(reply.as_bytes()).unwrap()..];
        assert!(parse_pay_request(body.as_bytes()).is_ok());

        // A second request on the same connection is not answered.
        let mut two = get(PAY_PATH);
        two.extend_from_slice(&get(PAY_PATH));
        let (reply, _) = exchange(&provider, &two).await;
        assert_eq!(reply.matches("HTTP/1.1").count(), 1);

        let callback = get("/lnurlp/tips/callback?amount=21000");
        let (reply, pending) = exchange(&provider, &callback).await;
        assert!(reply.starts_with("HTTP/1.1 200 OK\r\n"), "{reply}");
        assert!(reply.contains("\"pr\":\"lnbcrt"));
        assert!(pending.is_some());

        let (reply, _) = exchange(&provider, &get("/nothing")).await;
        assert!(reply.starts_with("HTTP/1.1 404 Not Found\r\n"), "{reply}");
        let post = b"POST / HTTP/1.1\r\nHost: pay.nosblox-lab.test\r\n\r\n";
        let (reply, _) = exchange(&provider, post).await;
        assert!(reply.starts_with("HTTP/1.1 405 "), "{reply}");

        // A request head over the cap is refused without being parsed.
        let huge = get(&format!("/x?comment={}", "a".repeat(MAX_REQUEST_BYTES)));
        let (reply, pending) = exchange(&provider, &huge).await;
        assert!(reply.starts_with("HTTP/1.1 431 "), "{reply}");
        assert!(pending.is_none());

        // The largest target nosblox sends (16 KiB) fits.
        let largest = get(&format!("/x?comment={}", "a".repeat(16 * 1024 - 11)));
        assert!(largest.len() < MAX_REQUEST_BYTES);
        let (reply, _) = exchange(&provider, &largest).await;
        assert!(reply.starts_with("HTTP/1.1 404 "), "{reply}");
    }

    // ---- Live check of a running lab ----------------------------------------------

    /// Not a fixture test: it talks to the lab that `up.ps1` started, and is
    /// run only by `lab/lightning/check.ps1` (it is ignored otherwise and
    /// exists only in a `zap-lab` build).
    ///
    /// It does what the lab build of the app does, without the app: the pay
    /// request through `ZapClient::lab` (the lab CA in `NOSBLOX_LAB_DIR`, the
    /// one name, 127.0.0.1). With `NOSBLOX_LAB_CHECK_SATS` it also asks for an
    /// anonymous zap invoice, checks it as the app does, prints it, and waits
    /// up to `NOSBLOX_LAB_CHECK_WAIT` seconds for a receipt the app would
    /// accept, while `check.ps1` pays the invoice from the payer node. The
    /// test itself pays nothing.
    #[cfg(feature = "zap-lab")]
    #[tokio::test]
    #[ignore = "needs the running lab; run lab/lightning/check.ps1"]
    async fn live_lab_check() {
        use nosblox_social::zap_http::ZapClient;

        let variable = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        let dir = PathBuf::from(variable("NOSBLOX_LAB_DIR").expect("NOSBLOX_LAB_DIR is not set"));
        assert!(dir.is_absolute(), "NOSBLOX_LAB_DIR must be absolute");
        let keys = load_keys(&dir).unwrap();
        let client = ZapClient::lab(nosblox_social::zap_lab::roots_from_dir(&dir));
        let address = parse_lud16(LAB_ADDRESS).unwrap();
        let pay = match client.pay_request(&address).await {
            Ok(pay) => pay,
            Err(error) => panic!("pay request: {error}"),
        };
        assert_eq!(pay.nostr_pubkey, Some(keys.provider.public_key()));
        println!(
            "pay request ok: {} to {} sat, zaps on, comment up to {} characters",
            pay.min_sat,
            pay.max_sat,
            pay.comment_max(),
        );
        let Some(sats) = variable("NOSBLOX_LAB_CHECK_SATS") else {
            return;
        };
        let amount_sat: u64 = sats
            .parse()
            .expect("NOSBLOX_LAB_CHECK_SATS is not a number");
        let wait_secs: u64 = variable("NOSBLOX_LAB_CHECK_WAIT")
            .map_or(120, |wait| wait.parse().expect("NOSBLOX_LAB_CHECK_WAIT"));

        let relay_address = SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_RELAY_PORT));
        let relays = [format!("ws://{relay_address}")];
        let zap = anonymous_zap_request(&ZapRequestParts {
            recipient: keys.recipient.public_key(),
            relays: &relays,
            amount_sat,
            address: &address,
            comment: "lab check",
            created_at: client.now(),
        })
        .unwrap();
        let callback = pay.zap_callback(&zap).unwrap();
        let binding = InvoiceBinding::ZapRequest(zap.sha256());
        let invoice = match client.invoice(&callback, zap.amount_msat(), binding).await {
            Ok(invoice) => invoice,
            Err(error) => panic!("invoice: {error}"),
        };
        println!("invoice ok: {}", invoice.as_str());
        let expectation = ReceiptExpectation::new(&pay, &address, &zap, &invoice).unwrap();

        let deadline = Instant::now() + Duration::from_secs(wait_secs);
        loop {
            let events = fetch_from(relay_address, expectation.filter()).await;
            if events.iter().any(|event| expectation.check(event).is_ok()) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "no valid receipt arrived in {wait_secs} s"
            );
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        println!("receipt ok");
    }
}
