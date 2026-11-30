//! NIP-46 connection setup (task S1). Contract fixed by the coordinator.

use crate::relays::validate_relay_url;
use crate::{ErrorCode, MAX_SIGNER_RELAYS, RemoteIdentity, Result, SocialConfig, SocialError};
use nostr::key::{AsyncGetPublicKey, Keys};
use nostr::nips::nip46::NostrConnectUri;
use nostr::types::{RelayUrl, Url};
use nostr_connect::client::{AuthUrlHandler, NostrConnect};
use nostr_connect::error::{Error, ErrorKind};
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Receives approval URLs (`auth_url`) the signer asks the player to open.
/// Implementations must not open the URL themselves; they only surface it.
pub trait AuthUrlSink: Send + Sync {
    fn auth_url(&self, url: String);
}

/// Parses `uri` (trimmed; `bunker://` only, else `INVALID_SIGNER_URI`), validates
/// its relays with `relays::validate_relay_url(url, config.allow_loopback_ws)`
/// (1..=MAX_SIGNER_RELAYS valid relays, else `INVALID_SIGNER_URI`), generates
/// fresh client keys, connects with `config.signer_timeout`, forwards https `auth_url`s
/// to `auth` (others are dropped), and asks the signer for the user's public key.
/// Errors: timeout/unreachable → `REMOTE_SIGNER_UNREACHABLE`; refusal →
/// `REMOTE_SIGNER_REJECTED`. Returns the connect secret for protected storage;
/// never logs it or includes it in errors.
pub async fn connect(
    uri: &str,
    config: &SocialConfig,
    auth: Option<Arc<dyn AuthUrlSink>>,
) -> Result<RemoteIdentity> {
    let uri = NostrConnectUri::parse(uri.trim()).map_err(|_| invalid_uri())?;
    let NostrConnectUri::Bunker {
        remote_signer_public_key,
        relays,
        secret,
    } = uri
    else {
        return Err(invalid_uri());
    };
    let (relays, normalized) = validated_relays(relays.iter().map(RelayUrl::as_str), config)?;
    let client_keys = Keys::generate();
    let mut client = NostrConnect::new(
        NostrConnectUri::Bunker {
            remote_signer_public_key,
            relays,
            secret: secret.clone(),
        },
        client_keys.clone(),
        config.signer_timeout,
        None,
    )
    .map_err(map_error)?;
    client.auth_url_handler(AuthHandler(auth));
    let started = std::time::Instant::now();
    // Bootstrap and relay publication also count toward the connection deadline.
    let user = tokio::time::timeout(config.signer_timeout, client.get_public_key_async())
        .await
        .map_err(|_| unreachable())
        .and_then(|result| result.map_err(map_error));
    log_signer(&client, "connect", started, user.as_ref().err()).await;
    client.shutdown().await;
    Ok(RemoteIdentity {
        user: user?,
        signer: remote_signer_public_key,
        relays: normalized,
        client_keys,
        connect_secret: secret,
    })
}

/// `signer.request` for one NIP-46 call: method, duration, outcome. On a
/// failure, each signer relay's connection status too (`relay.status`,
/// client `signer`): the NIP-46 client's own relay pool is private, so no
/// relay logger can attach to it. Never the URI, its secret or an auth URL.
pub(crate) async fn log_signer(
    client: &NostrConnect,
    method: &str,
    started: std::time::Instant,
    error: Option<&SocialError>,
) {
    use nosblox_diag::Level;
    let relays: Vec<String> = client
        .relays()
        .iter()
        .map(|url| crate::diag::url(url.as_str()))
        .collect();
    match error {
        None => crate::diag::rec(
            Level::Info,
            "signer.request",
            None,
            serde_json::json!({"method": method, "ok": true, "relays": relays,
                               "ms": crate::diag::ms(started)}),
        ),
        Some(error) => {
            crate::diag::rec(
                Level::Warn,
                "signer.request",
                None,
                serde_json::json!({
                    "method": method, "ok": false, "code": error.code,
                    "error": nosblox_diag::text(&error.to_string()), "relays": relays,
                    "ms": crate::diag::ms(started),
                }),
            );
            if nosblox_diag::enabled(Level::Info) {
                for (url, status) in client.status().await {
                    crate::diag::rec(
                        Level::Info,
                        "relay.status",
                        None,
                        serde_json::json!({
                            "url": crate::diag::url(url.as_str()), "client": "signer",
                            "status": status.to_string().to_ascii_lowercase(),
                        }),
                    );
                }
            }
        }
    }
}

/// Builds a client for an already-connected signer, using its connect secret
/// only when `with_secret` is true. Sets the
/// stored user key only after the signer confirms it: the first call to
/// `get_public_key` must equal `remote.user`, else `REMOTE_SIGNER_MISMATCH`.
pub fn session(
    remote: &RemoteIdentity,
    config: &SocialConfig,
    auth: Option<Arc<dyn AuthUrlSink>>,
    with_secret: bool,
) -> Result<NostrConnect> {
    let (relays, _) = validated_relays(remote.relays.iter().map(String::as_str), config)?;
    let mut client = NostrConnect::new(
        NostrConnectUri::Bunker {
            remote_signer_public_key: remote.signer,
            relays,
            secret: if with_secret {
                remote.connect_secret.clone()
            } else {
                None
            },
        },
        remote.client_keys.clone(),
        config.signer_timeout,
        None,
    )
    .map_err(map_error)?;
    client.auth_url_handler(AuthHandler(auth));
    Ok(client)
}

fn validated_relays<'a>(
    urls: impl Iterator<Item = &'a str>,
    config: &SocialConfig,
) -> Result<(Vec<RelayUrl>, Vec<String>)> {
    let normalized = urls
        .map(|url| validate_relay_url(url, config.allow_loopback_ws).map_err(|_| invalid_uri()))
        .collect::<Result<Vec<_>>>()?;
    if normalized.is_empty() || normalized.len() > MAX_SIGNER_RELAYS {
        return Err(invalid_uri());
    }
    // The signer client dials with the SDK's own transport, so a regtest lab
    // build (spec 3.15) refuses a signer relay that is not on this PC here.
    #[cfg(feature = "zap-lab")]
    if !normalized
        .iter()
        .all(|url| crate::transport::lab_relay(url))
    {
        return Err(invalid_uri());
    }
    let relays = normalized
        .iter()
        .map(|url| RelayUrl::parse(url).map_err(|_| invalid_uri()))
        .collect::<Result<Vec<_>>>()?;
    Ok((relays, normalized))
}

fn invalid_uri() -> SocialError {
    SocialError::new(
        ErrorCode::InvalidSignerUri,
        "Enter a bunker connection string with 1 to 4 allowed relay URLs.",
    )
}

pub(crate) fn unreachable() -> SocialError {
    SocialError::new(
        ErrorCode::RemoteSignerUnreachable,
        "The signer could not be reached. Check your signer app and try again.",
    )
}

pub(crate) fn map_error(error: Error) -> SocialError {
    match error.kind() {
        ErrorKind::Rejected => SocialError::new(
            ErrorCode::RemoteSignerRejected,
            "The signer refused the request.",
        ),
        _ => unreachable(),
    }
}

struct AuthHandler(Option<Arc<dyn AuthUrlSink>>);

impl fmt::Debug for AuthHandler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AuthHandler")
    }
}

impl AuthUrlHandler for AuthHandler {
    fn on_auth_url(
        &self,
        url: Url,
    ) -> Pin<Box<dyn Future<Output = std::result::Result<(), Error>> + Send + '_>> {
        Box::pin(async move {
            if url.scheme() == "https"
                && let Some(sink) = &self.0
            {
                sink.auth_url(url.to_string());
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Sink(Mutex<Vec<String>>);

    impl AuthUrlSink for Sink {
        fn auth_url(&self, url: String) {
            self.0.lock().unwrap().push(url);
        }
    }

    #[tokio::test]
    async fn auth_handler_forwards_only_https() {
        let sink = Arc::new(Sink::default());
        let handler = AuthHandler(Some(sink.clone()));
        for url in ["https://example.com/approve", "http://example.com/approve"] {
            handler.on_auth_url(Url::parse(url).unwrap()).await.unwrap();
        }
        assert_eq!(*sink.0.lock().unwrap(), ["https://example.com/approve"]);
    }

    #[test]
    fn error_mapping_discards_remote_messages() {
        for kind in [
            ErrorKind::Protocol,
            ErrorKind::Sdk,
            ErrorKind::Invalid,
            ErrorKind::Timeout,
            ErrorKind::NotFound,
            ErrorKind::State,
            ErrorKind::Other,
            ErrorKind::Rejected,
        ] {
            let error = map_error(Error::with_static_message(kind, "sensitive-response"));
            assert!(!error.to_string().contains("sensitive-response"));
            assert_eq!(
                error.code,
                if kind == ErrorKind::Rejected {
                    ErrorCode::RemoteSignerRejected
                } else {
                    ErrorCode::RemoteSignerUnreachable
                }
            );
        }
    }
}
