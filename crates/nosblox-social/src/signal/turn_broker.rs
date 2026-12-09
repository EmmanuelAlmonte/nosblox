//! Opt-in, authenticated HTTPS issuer client for one already verified seat.
use super::{InternetRoute, InternetSeat};
use crate::{ErrorCode, Result, SocialError, signal::InviteBook, util::unix_now};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use nostr::{
    event::{EventBuilder, FinalizeEvent, FinalizeUnsignedEvent, Kind, Tag},
    key::{Keys, SecretKey},
    types::Timestamp,
};
use rustls::pki_types::ServerName;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use zeroize::Zeroizing;

const PATH: &str = "/v1/turn-credentials";
const HTTPS_PORT: u16 = 443;
const BUDGET: Duration = Duration::from_secs(6);
const HEADER_LIMIT: usize = 8192;
const BODY_LIMIT: usize = 2048;

fn unavailable() -> SocialError {
    SocialError::new(
        ErrorCode::Internal,
        "The authorized internet relay did not issue credentials.",
    )
}

/// Set only by the trusted local controller, never by an incoming invitation.
pub struct BrokerEndpoint {
    host: String,
    port: u16,
    relay: String,
}

fn public_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 253
        && value.contains('.')
        && value.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 63
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

impl BrokerEndpoint {
    pub fn new(host: String, relay: String) -> Result<Self> {
        Self::with_port(host, relay, HTTPS_PORT)
    }

    /// Optional HTTPS ingress selected by the trusted local controller.
    pub fn with_port(host: String, relay: String, port: u16) -> Result<Self> {
        if !public_name(&host) || port == 0 {
            return Err(unavailable());
        }
        let relay_ip = relay.parse::<IpAddr>().map_err(|_| unavailable())?;
        crate::zap_policy::check_addresses(&[relay_ip]).map_err(|_| unavailable())?;
        if !relay_ip.is_ipv4() {
            return Err(unavailable());
        }
        Ok(Self { host, port, relay })
    }

    fn tls_server_name(&self) -> Result<ServerName<'static>> {
        ServerName::try_from(self.host.clone()).map_err(|_| unavailable())
    }

    fn request_head(&self, keys: &Keys, body: &[u8], now: u64) -> Result<Zeroizing<String>> {
        let authority = if self.port == HTTPS_PORT {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        };
        let signed = authorization(keys, &authority, body, now)?;
        Ok(Zeroizing::new(format!(
            "POST {PATH} HTTP/1.1\r\nHost: {authority}\r\nAuthorization: Nostr {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            signed.as_str(),
            body.len()
        )))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    nonce: &'a str,
    invite_id: &'a str,
    session: &'a str,
    slot: u8,
    seat_expires_at: u64,
}

/// Intentionally not printable or serializable. Only the private controller may read it.
pub struct TurnCredentials {
    urls: Vec<String>,
    username: Zeroizing<String>,
    credential: Zeroizing<String>,
    expires_at: u64,
}

impl TurnCredentials {
    pub fn with_controller<T>(&self, handle: impl FnOnce(&[String], &str, &str, u64) -> T) -> T {
        handle(
            &self.urls,
            &self.username,
            &self.credential,
            self.expires_at,
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reply {
    urls: Vec<String>,
    username: String,
    credential: String,
    expires_at: u64,
}

fn authorization(keys: &Keys, authority: &str, body: &[u8], now: u64) -> Result<Zeroizing<String>> {
    let url = format!("https://{authority}{PATH}");
    let payload = format!("{:x}", Sha256::digest(body));
    let tags = [
        ["u", url.as_str()],
        ["method", "POST"],
        ["payload", payload.as_str()],
    ]
    .into_iter()
    .map(Tag::parse)
    .collect::<std::result::Result<Vec<_>, _>>()
    .map_err(|_| unavailable())?;
    let auth = EventBuilder::new(Kind::Custom(27235), "")
        .tags(tags)
        .custom_created_at(Timestamp::from_secs(now))
        .finalize_unsigned(keys.public_key())
        .finalize(keys)
        .map_err(|_| unavailable())?;
    Ok(Zeroizing::new(STANDARD.encode(
        serde_json::to_vec(&auth).map_err(|_| unavailable())?,
    )))
}

impl InternetRoute {
    /// Use the request only while this device holds the verified, current granted seat.
    pub(in crate::signal) async fn request_turn(
        &self,
        book: &InviteBook,
        keys: &Keys,
        endpoint: &BrokerEndpoint,
    ) -> Result<TurnCredentials> {
        let now = unix_now();
        if !self.grant_consumed() || !self.allowed(book, keys.public_key(), now) {
            return Err(unavailable());
        }
        tokio::time::timeout(BUDGET, endpoint.request(keys, &self.seat, now))
            .await
            .map_err(|_| unavailable())?
    }
}

impl BrokerEndpoint {
    async fn request(&self, keys: &Keys, seat: &InternetSeat, now: u64) -> Result<TurnCredentials> {
        let nonce = Zeroizing::new(SecretKey::generate().to_secret_hex());
        let body = serde_json::to_vec(&Request {
            nonce: &nonce[..32],
            invite_id: &seat.invite_id,
            session: &seat.session,
            slot: seat.slot,
            seat_expires_at: seat.expires_at,
        })
        .map_err(|_| unavailable())?;
        let head = self.request_head(keys, &body, now)?;
        let addresses: Vec<SocketAddr> = tokio::net::lookup_host((&*self.host, self.port))
            .await
            .map_err(|_| unavailable())?
            .take(17)
            .collect();
        if addresses.is_empty() || addresses.len() > 16 {
            return Err(unavailable());
        }
        crate::zap_policy::check_addresses(
            &addresses.iter().map(SocketAddr::ip).collect::<Vec<_>>(),
        )
        .map_err(|_| unavailable())?;
        let tcp = tokio::net::TcpStream::connect(addresses[0])
            .await
            .map_err(|_| unavailable())?;
        let tls = crate::zap_http::tls_client_config(
            webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect(),
        )
        .map_err(|_| unavailable())?;
        let mut stream = tokio_rustls::TlsConnector::from(tls)
            .connect(self.tls_server_name()?, tcp)
            .await
            .map_err(|_| unavailable())?;
        stream
            .write_all(head.as_bytes())
            .await
            .map_err(|_| unavailable())?;
        stream.write_all(&body).await.map_err(|_| unavailable())?;
        stream.flush().await.map_err(|_| unavailable())?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(1024));
        let (start, length) = loop {
            if let Some(start) = bytes
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .map(|i| i + 4)
            {
                if start > HEADER_LIMIT {
                    return Err(unavailable());
                }
                break (start, response_length(&bytes[..start])?);
            }
            if bytes.len() >= HEADER_LIMIT {
                return Err(unavailable());
            }
            let mut chunk = Zeroizing::new([0u8; 1024]);
            let n = stream
                .read(&mut chunk[..])
                .await
                .map_err(|_| unavailable())?;
            if n == 0 {
                return Err(unavailable());
            }
            bytes.extend_from_slice(&chunk[..n]);
        };
        if bytes.len() > start + length {
            return Err(unavailable());
        }
        let mut remaining = Zeroizing::new(vec![0u8; start + length - bytes.len()]);
        stream
            .read_exact(&mut remaining[..])
            .await
            .map_err(|_| unavailable())?;
        bytes.extend_from_slice(&remaining);
        let Reply {
            urls,
            username,
            credential,
            expires_at,
        } = serde_json::from_slice(&bytes[start..]).map_err(|_| unavailable())?;
        let username = Zeroizing::new(username);
        let credential = Zeroizing::new(credential);
        let current = unix_now();
        if urls != [format!("turn:{}:3478?transport=udp", self.relay)]
            || expires_at <= current
            || expires_at > seat.expires_at
            || expires_at > current + 300
            || !username.starts_with(&format!("{expires_at}:nosnet-"))
            || username.len() > 96
            || !username
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b':' || b == b'-')
            || credential.len() != 28
            || !STANDARD
                .decode(&*credential)
                .map(|value| Zeroizing::new(value).len() == 20)
                .unwrap_or(false)
        {
            return Err(unavailable());
        }
        Ok(TurnCredentials {
            urls,
            username,
            credential,
            expires_at,
        })
    }
}

fn response_length(header: &[u8]) -> Result<usize> {
    let mut headers = [httparse::EMPTY_HEADER; 32];
    let mut reply = httparse::Response::new(&mut headers);
    if !matches!(reply.parse(header), Ok(httparse::Status::Complete(_)))
        || reply.code != Some(200)
        || reply.version != Some(1)
    {
        return Err(unavailable());
    }
    let mut length = None;
    let mut no_store = false;
    for field in reply.headers {
        if field.name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(unavailable());
        }
        if field.name.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(unavailable());
            }
            length = std::str::from_utf8(field.value)
                .ok()
                .and_then(|v| v.parse::<usize>().ok());
            if length.is_none() {
                return Err(unavailable());
            }
        }
        if field.name.eq_ignore_ascii_case("cache-control")
            && field.value.eq_ignore_ascii_case(b"no-store")
        {
            no_store = true;
        }
    }
    length
        .filter(|n| no_store && (1..=BODY_LIMIT).contains(n))
        .ok_or_else(unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::event::Event;

    #[test]
    fn signed_body_and_http_host_use_the_same_canonical_https_authority() {
        let keys = Keys::generate();
        let wire = br#"{"nonce":"0123456789abcdef0123456789abcdef"}"#;
        for (host, port, authority) in [
            ("turn.example.test", None, "turn.example.test"),
            ("turn.example.test", Some(443), "turn.example.test"),
            ("turn.example.test", Some(8443), "turn.example.test:8443"),
            ("1.1.1.1", Some(8443), "1.1.1.1:8443"),
        ] {
            let relay = "1.0.0.1".into();
            let endpoint = match port {
                None => BrokerEndpoint::new(host.into(), relay),
                Some(port) => BrokerEndpoint::with_port(host.into(), relay, port),
            }
            .unwrap();
            assert_eq!(endpoint.port, port.unwrap_or(443));
            assert_eq!(endpoint.tls_server_name().unwrap().to_str(), host);
            let head = endpoint.request_head(&keys, wire, 1_800_000_000).unwrap();
            assert_eq!(
                head.lines().nth(1),
                Some(format!("Host: {authority}").as_str())
            );
            let signed = head
                .lines()
                .nth(2)
                .unwrap()
                .strip_prefix("Authorization: Nostr ")
                .unwrap();
            let signed: Event = serde_json::from_slice(&STANDARD.decode(signed).unwrap()).unwrap();
            assert!(signed.verify().is_ok());
            assert_eq!(signed.pubkey, keys.public_key());
            assert_eq!(signed.kind, Kind::Custom(27235));
            assert_eq!(signed.created_at.as_secs(), 1_800_000_000);
            assert!(signed.content.is_empty());
            assert_eq!(
                serde_json::to_value(signed).unwrap()["tags"],
                serde_json::json!([
                    ["u", format!("https://{authority}/v1/turn-credentials")],
                    ["method", "POST"],
                    ["payload", format!("{:x}", Sha256::digest(wire))]
                ])
            );
        }
        assert!(
            BrokerEndpoint::with_port("turn.example.test".into(), "1.1.1.1".into(), 0).is_err()
        );
        assert!(
            BrokerEndpoint::with_port("turn.example.test:8443".into(), "1.1.1.1".into(), 8443)
                .is_err()
        );
        assert!(
            BrokerEndpoint::with_port("turn.example.test".into(), "127.0.0.1".into(), 8443)
                .is_err()
        );
    }

    #[test]
    fn credential_reply_must_be_bounded_and_noncacheable() {
        assert_eq!(
            response_length(
                b"HTTP/1.1 200 OK\r\nContent-Length: 95\r\nCache-Control: no-store\r\n\r\n"
            )
            .unwrap(),
            95
        );
        assert!(
            response_length(
                b"HTTP/1.1 301 Moved\r\nContent-Length: 7\r\nCache-Control: no-store\r\n\r\n"
            )
            .is_err()
        );
        assert!(response_length(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 1\r\nCache-Control: no-store\r\n\r\n").is_err());
        assert!(response_length(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n").is_err());
    }
}
