//! Test-cohort TURN credential service. Must run behind the one configured
//! HTTPS origin, with an explicit signer file and server-only coturn secret.
use base64::{Engine, engine::general_purpose::STANDARD};
use nostr::{
    event::{Event, Kind},
    key::PublicKey,
};
use ring::hmac;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    env,
    fs::File,
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;

const PATH: &str = "/v1/turn-credentials";
const AUTH_AGE: u64 = 30;
const AUTH_FUTURE_SKEW: u64 = 5;
const TTL: u64 = 300;
const MAX_ACTIVE: usize = 16;
const MAX_HEADER: usize = 8192;
const MAX_BODY: usize = 512;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    nonce: String,
    invite_id: String,
    session: String,
    slot: u8,
    seat_expires_at: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Issued {
    urls: [String; 1],
    username: String,
    credential: String,
    expires_at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deny {
    Bad,
    Auth,
    Forbidden,
    Used,
    Rate,
    Down,
}

struct Broker {
    // Fixed configured HTTPS authority, never inferred from a request or proxy header.
    origin: String,
    turn: String,
    cohort: HashSet<PublicKey>,
    cohort_expires_at: u64,
    secret: hmac::Key,
    started: u64,
    recent: Mutex<HashMap<(PublicKey, String), u64>>,
}

fn exact_hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Broker {
    fn issue(
        &self,
        method: &str,
        path: &str,
        host: &str,
        header: &str,
        body: &[u8],
        now: u64,
    ) -> Result<Issued, Deny> {
        if method != "POST" || path != PATH || host != self.origin || body.len() > MAX_BODY {
            return Err(Deny::Bad);
        }
        let encoded = header.strip_prefix("Nostr ").ok_or(Deny::Auth)?;
        if encoded.len() > 4096 {
            return Err(Deny::Auth);
        }
        let event: Event =
            serde_json::from_slice(&STANDARD.decode(encoded).map_err(|_| Deny::Auth)?)
                .map_err(|_| Deny::Auth)?;
        let stamped = event.created_at.as_secs();
        if event.kind != Kind::Custom(27235)
            || !event.content.is_empty()
            // Reject every timestamp that a previous process could have
            // accepted, including events within its small forward skew.
            || stamped <= self.started.saturating_add(AUTH_FUTURE_SKEW)
            || stamped > now.saturating_add(AUTH_FUTURE_SKEW)
            || now.saturating_sub(stamped) > AUTH_AGE
            || event.tags.len() != 3
            || event.verify().is_err()
        {
            return Err(Deny::Auth);
        }
        let target = format!("https://{}{PATH}", self.origin);
        let hash = format!("{:x}", Sha256::digest(body));
        for (name, exact) in [
            ("u", target.as_str()),
            ("method", "POST"),
            ("payload", hash.as_str()),
        ] {
            if event
                .tags
                .iter()
                .filter(|tag| {
                    let tag = tag.as_slice();
                    tag.len() == 2 && tag[0] == name && tag[1] == exact
                })
                .count()
                != 1
            {
                return Err(Deny::Auth);
            }
        }
        if now >= self.cohort_expires_at || !self.cohort.contains(&event.pubkey) {
            return Err(Deny::Forbidden);
        }
        let request: Request = serde_json::from_slice(body).map_err(|_| Deny::Bad)?;
        if !exact_hex(&request.nonce, 32)
            || !exact_hex(&request.invite_id, 32)
            || !exact_hex(&request.session, 32)
            || request.slot > 7
            || !(1..=900).contains(&request.seat_expires_at.saturating_sub(now))
        {
            return Err(Deny::Bad);
        }
        let mut recent = self.recent.lock().map_err(|_| Deny::Down)?;
        recent.retain(|_, stamp| now.saturating_sub(*stamp) < 60);
        let used = (event.pubkey, request.nonce);
        if recent.contains_key(&used) {
            return Err(Deny::Used);
        }
        if recent.len() >= 40
            || recent
                .keys()
                .filter(|(signer, _)| *signer == event.pubkey)
                .count()
                >= 3
        {
            return Err(Deny::Rate);
        }
        recent.insert(used, now);
        let expires_at = now
            .checked_add(TTL)
            .ok_or(Deny::Down)?
            .min(request.seat_expires_at)
            .min(self.cohort_expires_at);
        // Pseudorandom token identifier; no invite, pubkey or seat in relay user names.
        let token = format!("{:x}", Sha256::digest(event.id.to_hex()));
        let username = format!("{expires_at}:nosnet-{}", &token[..32]);
        let credential = STANDARD.encode(hmac::sign(&self.secret, username.as_bytes()).as_ref());
        Ok(Issued {
            urls: [self.turn.clone()],
            username,
            credential,
            expires_at,
        })
    }
}

fn fail() -> io::Error {
    io::Error::other("Broker configuration or request refused.")
}
fn unix_now() -> io::Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| fail())?
        .as_secs())
}

fn read_bounded_file(path: &str, max: usize, secret: bool) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(fail());
    }
    #[cfg(unix)]
    if secret {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(fail());
        }
    }
    #[cfg(not(unix))]
    if secret {
        return Err(fail());
    }
    let mut bytes = Vec::new();
    file.take((max + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > max {
        return Err(fail());
    }
    Ok(bytes)
}

fn valid_host(name: &str) -> bool {
    name.len() <= 253
        && name.split('.').count() >= 2
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn https_authority(host: &str, port: Option<&str>) -> io::Result<String> {
    let Some(port) = port else {
        return Ok(host.to_owned());
    };
    let number: u16 = port.parse().map_err(|_| fail())?;
    // HTTPS default is implicit. Reject noncanonical spellings and privileged
    // alternate ports rather than accepting multiple aliases for one audience.
    if number < 1024 || number.to_string() != port {
        return Err(fail());
    }
    Ok(format!("{host}:{number}"))
}

fn load() -> io::Result<(Broker, u16)> {
    let var = |name| env::var(name).map_err(|_| fail());
    let origin = var("NOSNET_BROKER_HOST")?;
    let relay = var("NOSNET_TURN_HOST")?;
    let port: u16 = var("NOSNET_BROKER_LOOPBACK_PORT")?
        .parse()
        .map_err(|_| fail())?;
    // DNS is the default. A specifically verified public Elastic IP can be
    // opted in for this expiring cohort, with no change to HTTPS verification.
    let valid_origin = if let Ok(ip) = origin.parse::<Ipv4Addr>() {
        let [a, b, _, _] = ip.octets();
        ip.to_string() == origin
            && env::var("NOSNET_BROKER_APPROVED_EIP").as_deref() == Ok(origin.as_str())
            && !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_documentation()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_broadcast()
                || a == 0
                || a >= 240
                || (a == 100 && (64..=127).contains(&b)))
    } else {
        valid_host(&origin)
    };
    if !valid_origin || !valid_host(&relay) || port < 1024 {
        return Err(fail());
    }
    let https_port = match env::var("NOSNET_BROKER_HTTPS_PORT") {
        Ok(value) => Some(value),
        Err(env::VarError::NotPresent) => None,
        Err(env::VarError::NotUnicode(_)) => return Err(fail()),
    };
    let origin = https_authority(&origin, https_port.as_deref())?;
    let mut cohort = HashSet::new();
    let names = read_bounded_file(&var("NOSNET_BROKER_COHORT_FILE")?, 4096, false)?;
    for line in std::str::from_utf8(&names).map_err(|_| fail())?.lines() {
        if !exact_hex(line, 64) || !cohort.insert(PublicKey::from_hex(line).map_err(|_| fail())?) {
            return Err(fail());
        }
    }
    let started = unix_now()?;
    let cohort_expires_at: u64 = var("NOSNET_BROKER_COHORT_EXPIRES")?
        .parse()
        .map_err(|_| fail())?;
    if cohort.is_empty()
        || cohort.len() > 16
        || !(1..=3600).contains(&cohort_expires_at.saturating_sub(started))
    {
        return Err(fail());
    }
    let secret = Zeroizing::new(read_bounded_file(
        &var("NOSNET_BROKER_SECRET_FILE")?,
        256,
        true,
    )?);
    let secret = secret.strip_suffix(b"\n").unwrap_or(&secret);
    if secret.len() < 20 || !secret.iter().all(u8::is_ascii_graphic) {
        return Err(fail());
    }
    Ok((
        Broker {
            origin,
            turn: format!("turn:{relay}:3478?transport=udp"),
            cohort,
            secret: hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret),
            started,
            cohort_expires_at,
            recent: Mutex::new(HashMap::new()),
        },
        port,
    ))
}

fn respond(stream: &mut TcpStream, status: &str, bytes: &[u8]) -> io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        bytes.len()
    )?;
    stream.write_all(bytes)
}

fn serve(stream: &mut TcpStream, broker: &Broker) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(3);
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut data = Vec::with_capacity(1024);
    let mut buffer = [0u8; 1024];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(fail());
        }
        stream.set_read_timeout(Some(left))?;
        let n = stream.read(&mut buffer)?;
        if n == 0 || data.len() + n > MAX_HEADER + MAX_BODY {
            return Err(fail());
        }
        data.extend_from_slice(&buffer[..n]);
        let mut headers = [httparse::EMPTY_HEADER; 24];
        let mut req = httparse::Request::new(&mut headers);
        if let httparse::Status::Complete(offset) = req.parse(&data).map_err(|_| fail())? {
            let get = |name: &str| {
                let mut values = req
                    .headers
                    .iter()
                    .filter(|h| h.name.eq_ignore_ascii_case(name));
                let value = values.next()?;
                if values.next().is_some() {
                    return None;
                }
                std::str::from_utf8(value.value).ok()
            };
            if offset > MAX_HEADER
                || req.version != Some(1)
                || req
                    .headers
                    .iter()
                    .any(|h| h.name.eq_ignore_ascii_case("transfer-encoding"))
            {
                return respond(stream, "400 Bad Request", b"{}");
            }
            let length = get("content-length")
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|n| *n <= MAX_BODY);
            let Some(length) = length else {
                return respond(stream, "400 Bad Request", b"{}");
            };
            if data.len() < offset + length {
                continue;
            }
            if data.len() != offset + length {
                return respond(stream, "400 Bad Request", b"{}");
            }
            let outcome = broker.issue(
                req.method.unwrap_or(""),
                req.path.unwrap_or(""),
                get("host").unwrap_or(""),
                get("authorization").unwrap_or(""),
                &data[offset..],
                unix_now()?,
            );
            return match outcome {
                Ok(issued) => {
                    let bytes = Zeroizing::new(serde_json::to_vec(&issued).map_err(|_| fail())?);
                    respond(stream, "200 OK", &bytes)
                }
                Err(deny) => respond(
                    stream,
                    match deny {
                        Deny::Bad => "400 Bad Request",
                        Deny::Auth => "401 Unauthorized",
                        Deny::Forbidden => "403 Forbidden",
                        Deny::Used => "409 Conflict",
                        Deny::Rate => "429 Too Many Requests",
                        Deny::Down => "503 Service Unavailable",
                    },
                    b"{}",
                ),
            };
        }
        if data.len() > MAX_HEADER {
            return Err(fail());
        }
    }
}

fn run() -> io::Result<()> {
    let (broker, port) = load()?;
    let broker = Arc::new(broker);
    let active = Arc::new(AtomicUsize::new(0));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else {
            continue;
        };
        if active.fetch_add(1, Ordering::Relaxed) >= MAX_ACTIVE {
            active.fetch_sub(1, Ordering::Relaxed);
            continue;
        }
        let broker = Arc::clone(&broker);
        let counter = Arc::clone(&active);
        if std::thread::Builder::new()
            .spawn(move || {
                let _ = serve(&mut stream, &broker);
                counter.fetch_sub(1, Ordering::Relaxed);
            })
            .is_err()
        {
            active.fetch_sub(1, Ordering::Relaxed);
        }
    }
    Ok(())
}

fn main() -> std::process::ExitCode {
    if run().is_err() {
        eprintln!("NosNet test-cohort broker could not start.");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::{
        event::{EventBuilder, FinalizeEvent, Tag},
        key::Keys,
        types::Timestamp,
    };

    fn fixture(allowed: &Keys, started: u64) -> Broker {
        Broker {
            origin: "broker.example.test".into(),
            turn: "turn:192.0.2.22:3478?transport=udp".into(),
            cohort: HashSet::from([allowed.public_key()]),
            cohort_expires_at: started + 1800,
            secret: hmac::Key::new(
                hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
                b"synthetic-coturn-secret",
            ),
            started,
            recent: Mutex::new(HashMap::new()),
        }
    }

    fn body(nonce: u8, deadline: u64) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "nonce": format!("{nonce:032x}"),
            "inviteId": "17".repeat(16),
            "session": "ab".repeat(16),
            "slot": 2,
            "seatExpiresAt": deadline,
        }))
        .unwrap()
    }

    fn authorization(keys: &Keys, url: &str, method: &str, body: &[u8], created: u64) -> String {
        let hash = format!("{:x}", Sha256::digest(body));
        let event = EventBuilder::new(Kind::Custom(27235), "")
            .tags([
                Tag::parse(["u", url]).unwrap(),
                Tag::parse(["method", method]).unwrap(),
                Tag::parse(["payload", hash.as_str()]).unwrap(),
            ])
            .custom_created_at(Timestamp::from_secs(created))
            .finalize(keys)
            .unwrap();
        format!(
            "Nostr {}",
            STANDARD.encode(serde_json::to_vec(&event).unwrap())
        )
    }

    #[test]
    fn signs_exact_body_and_url_then_refuses_replay_wrong_signer_staleness_and_quota() {
        let (member, outsider) = (Keys::generate(), Keys::generate());
        let broker = fixture(&member, 900);
        let target = format!("https://{}{PATH}", broker.origin);
        let issue = |auth: &str, bytes: &[u8]| {
            broker.issue("POST", PATH, &broker.origin, auth, bytes, 1000)
        };
        let first = body(1, 1600);
        let auth = authorization(&member, &target, "POST", &first, 999);
        assert_eq!(issue("", &first).err(), Some(Deny::Auth));
        assert_eq!(issue(&auth, &body(2, 1600)).err(), Some(Deny::Auth));
        assert_eq!(
            issue(
                &authorization(&outsider, &target, "POST", &first, 999),
                &first
            )
            .err(),
            Some(Deny::Forbidden)
        );
        assert_eq!(
            issue(
                &authorization(
                    &member,
                    "https://wrong.example.test/v1/turn-credentials",
                    "POST",
                    &first,
                    999
                ),
                &first
            )
            .err(),
            Some(Deny::Auth)
        );
        assert_eq!(
            issue(&authorization(&member, &target, "GET", &first, 999), &first).err(),
            Some(Deny::Auth)
        );
        assert_eq!(
            issue(
                &authorization(&member, &target, "POST", &first, 969),
                &first
            )
            .err(),
            Some(Deny::Auth)
        );
        assert_eq!(
            issue(
                &authorization(&member, &target, "POST", &first, 1006),
                &first
            )
            .err(),
            Some(Deny::Auth)
        );
        let ended = body(10, 1000);
        assert_eq!(
            issue(
                &authorization(&member, &target, "POST", &ended, 999),
                &ended
            )
            .err(),
            Some(Deny::Bad)
        );
        let validated = issue(&auth, &first).unwrap();
        assert_eq!(validated.expires_at, 1300);
        assert!(validated.username.starts_with("1300:nosnet-"));
        assert!(
            hmac::verify(
                &broker.secret,
                validated.username.as_bytes(),
                &STANDARD.decode(validated.credential).unwrap()
            )
            .is_ok()
        );
        assert_eq!(issue(&auth, &first).err(), Some(Deny::Used));
        assert_eq!(
            issue(
                &authorization(&member, &target, "POST", &first, 1000),
                &first
            )
            .err(),
            Some(Deny::Used)
        );
        for nonce in [2, 3] {
            let bytes = body(nonce, 1600);
            assert!(
                issue(
                    &authorization(&member, &target, "POST", &bytes, 999),
                    &bytes
                )
                .is_ok()
            );
        }
        let fourth = body(4, 1600);
        assert_eq!(
            issue(
                &authorization(&member, &target, "POST", &fourth, 999),
                &fourth
            )
            .err(),
            Some(Deny::Rate)
        );
        let mut expired_cohort = fixture(&member, 900);
        expired_cohort.cohort_expires_at = 1000;
        assert_eq!(
            expired_cohort
                .issue("POST", PATH, &expired_cohort.origin, &auth, &first, 1000)
                .err(),
            Some(Deny::Forbidden)
        );
        let restarted = fixture(&member, 999);
        assert_eq!(
            restarted
                .issue("POST", PATH, &restarted.origin, &auth, &first, 1000)
                .err(),
            Some(Deny::Auth)
        );
    }

    #[test]
    fn tolerates_small_forward_clock_skew_without_admitting_a_pre_restart_event() {
        let member = Keys::generate();
        let existing = fixture(&member, 900);
        let target = format!("https://{}{PATH}", existing.origin);
        for (nonce, created) in [(5, 1002), (6, 1005)] {
            let bytes = body(nonce, 1600);
            assert!(
                existing
                    .issue(
                        "POST",
                        PATH,
                        &existing.origin,
                        &authorization(&member, &target, "POST", &bytes, created),
                        &bytes,
                        1000,
                    )
                    .is_ok()
            );
        }
        let restarted = fixture(&member, 1000);
        let bytes = body(6, 1600);
        assert_eq!(
            restarted
                .issue(
                    "POST",
                    PATH,
                    &restarted.origin,
                    &authorization(&member, &target, "POST", &bytes, 1005),
                    &bytes,
                    1006,
                )
                .err(),
            Some(Deny::Auth)
        );
        assert!(
            restarted
                .issue(
                    "POST",
                    PATH,
                    &restarted.origin,
                    &authorization(&member, &target, "POST", &bytes, 1006),
                    &bytes,
                    1006,
                )
                .is_ok()
        );
    }

    #[test]
    fn dedicated_https_authority_is_canonical_and_cannot_cross_audiences() {
        let (member, outsider) = (Keys::generate(), Keys::generate());
        let mut dedicated = fixture(&member, 900);
        let default = fixture(&member, 900);
        let host = "broker.example.test";
        assert_eq!(https_authority(host, None).unwrap(), host);
        dedicated.origin = https_authority(host, Some("8443")).unwrap();
        assert_eq!(dedicated.origin, "broker.example.test:8443");
        for bad in ["", "443", "0", "65536", "+8443", "08443", "8443 ", ":8443"] {
            assert!(https_authority(host, Some(bad)).is_err());
        }
        let body = body(9, 1100);
        let target = format!("https://{}{PATH}", dedicated.origin);
        let old_target = format!("https://{}{PATH}", default.origin);
        let signed = authorization(&member, &target, "POST", &body, 999);
        let old = authorization(&member, &old_target, "POST", &body, 999);
        let wrong = authorization(&outsider, &target, "POST", &body, 999);
        let issue =
            |broker: &Broker, host, auth| broker.issue("POST", PATH, host, auth, &body, 1000);
        assert_eq!(issue(&dedicated, host, &signed).err(), Some(Deny::Bad));
        assert_eq!(
            issue(&dedicated, &dedicated.origin, &old).err(),
            Some(Deny::Auth)
        );
        assert_eq!(
            issue(&default, &default.origin, &signed).err(),
            Some(Deny::Auth)
        );
        assert_eq!(
            issue(&dedicated, &dedicated.origin, &wrong).err(),
            Some(Deny::Forbidden)
        );
        assert_eq!(
            issue(&dedicated, &dedicated.origin, &signed)
                .unwrap()
                .expires_at,
            1100
        );
        assert_eq!(
            issue(&dedicated, &dedicated.origin, &signed).err(),
            Some(Deny::Used)
        );
        assert!(issue(&default, &default.origin, &old).is_ok());
    }

    #[test]
    fn loopback_http_returns_no_store_credentials_on_a_signed_post_only() {
        let member = Keys::generate();
        let now = unix_now().unwrap();
        let broker = fixture(&member, now - 10);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let bytes = body(9, now + 120);
        let auth = authorization(
            &member,
            &format!("https://{}{PATH}", broker.origin),
            "POST",
            &bytes,
            now - 1,
        );
        let message = format!(
            "POST {PATH} HTTP/1.1\r\nHost: {}\r\nAuthorization: {auth}\r\nContent-Length: {}\r\n\r\n",
            broker.origin,
            bytes.len()
        );
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut client, _) = listener.accept().unwrap();
                serve(&mut client, &broker).unwrap();
            }
        });
        let call = |wire: &[u8]| {
            let mut conn = TcpStream::connect(address).unwrap();
            conn.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            conn.write_all(wire).unwrap();
            let mut reply = String::new();
            conn.read_to_string(&mut reply).unwrap();
            reply
        };
        let plain = call(b"POST /v1/turn-credentials HTTP/1.1\r\nHost: broker.example.test\r\nContent-Length: 0\r\n\r\n");
        assert!(plain.starts_with("HTTP/1.1 401 Unauthorized\r\n"));
        let signed = call(&[message.as_bytes(), &bytes].concat());
        assert!(signed.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(signed.contains("Cache-Control: no-store\r\n"));
        let (_, payload) = signed.split_once("\r\n\r\n").unwrap();
        let data: serde_json::Value = serde_json::from_str(payload).unwrap();
        assert_eq!(data["urls"][0], "turn:192.0.2.22:3478?transport=udp");
        assert_eq!(data["credential"].as_str().unwrap().len(), 28);
        assert_eq!(data["expiresAt"], now + 120);
        server.join().unwrap();
    }
}
