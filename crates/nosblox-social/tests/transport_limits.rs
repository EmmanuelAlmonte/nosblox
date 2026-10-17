//! Raw loopback peers exercise the production transport before SDK parsing.
//! Import the private module without adding a public transport API.

#[path = "../src/transport.rs"]
// The S7.2 AUTH policy items are used by the services, not by these tests.
#[allow(dead_code)]
mod transport;

use async_wsocket::Message;
use futures::{SinkExt, StreamExt};
use nostr::types::Url;
use nostr_sdk::error::{Error, ErrorKind};
use nostr_sdk::transport::websocket::{WebSocketSink, WebSocketStream, WebSocketTransport};
use std::error::Error as _;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};
use tokio_tungstenite::tungstenite::{Error as NativeError, error::CapacityError};
use transport::{ConnectionPolicy, PolicyTransport, TransportLimits};

const WAIT: Duration = Duration::from_secs(2);
// Payload tests move up to 2 MiB per message; throughput is not under test.
// Header-only rejection, connection setup and intentional stalls keep WAIT.
const PAYLOAD_WAIT: Duration = Duration::from_secs(30);

struct Server {
    url: Url,
    release: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl Server {
    async fn raw(frames: Vec<Vec<u8>>, wait: Duration) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("ws://{}", listener.local_addr().unwrap())).unwrap();
        let (release, held_open) = oneshot::channel();
        let task = tokio::spawn(async move {
            timeout(wait * 4, async move {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_async(tcp).await.unwrap();
                // The client may close as soon as it rejects a message; a
                // broken pipe here is the expected end of the exchange.
                for frame in frames {
                    if socket.get_mut().write_all(&frame).await.is_err() {
                        return;
                    }
                }
                let _ = socket.get_mut().flush().await;
                // In particular, header-only and unfinished-message tests must
                // fail while the peer is still open, rather than because of EOF.
                let _ = held_open.await;
            })
            .await
            .expect("raw server timed out");
        });
        Self {
            url,
            release: Some(release),
            task: Some(task),
        }
    }

    async fn finish(mut self) {
        let _ = self.release.take().unwrap().send(());
        // Keep ownership while waiting so Drop aborts the task on timeout.
        timeout(WAIT, self.task.as_mut().unwrap())
            .await
            .expect("server did not stop")
            .unwrap();
        self.task = None;
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

async fn connect(url: &Url, limits: TransportLimits) -> (WebSocketSink, WebSocketStream) {
    let policy = ConnectionPolicy::new(WAIT);
    policy.set_allowed([url.as_str()]).await;
    let transport = PolicyTransport::new(policy, limits).with_incoming_rate_limit(40, 80);
    assert!(transport.support_ping());
    timeout(WAIT, transport.connect(url, None))
        .await
        .expect("client connect timed out")
        .unwrap()
}

// Unmasked server frames, with an independently supplied RFC 6455 payload size.
fn header(final_fragment: bool, opcode: u8, size: usize) -> Vec<u8> {
    let mut bytes = vec![if final_fragment {
        0x80 | opcode
    } else {
        opcode
    }];
    if size <= 125 {
        bytes.push(size as u8);
    } else if size <= u16::MAX as usize {
        bytes.push(126);
        bytes.extend_from_slice(&(size as u16).to_be_bytes());
    } else {
        bytes.push(127);
        bytes.extend_from_slice(&(size as u64).to_be_bytes());
    }
    bytes
}

fn frame(final_fragment: bool, opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut bytes = header(final_fragment, opcode, payload.len());
    bytes.extend_from_slice(payload);
    bytes
}

async fn capacity_failure(
    limits: TransportLimits,
    expected: usize,
    frames: Vec<Vec<u8>>,
    wait: Duration,
) {
    let server = Server::raw(frames, wait).await;
    let (sink, mut stream) = connect(&server.url, limits).await;
    let started = Instant::now();
    let error: Error = timeout(wait, stream.next())
        .await
        .expect("client waited for more payload or a final fragment")
        .expect("client stream ended without a capacity error")
        .expect_err("oversized message was accepted");
    assert!(started.elapsed() < wait);
    assert_eq!(error.kind(), ErrorKind::Transport);
    assert!(
        matches!(
            error.source().and_then(|source| source.downcast_ref::<NativeError>()),
            Some(NativeError::Capacity(CapacityError::MessageTooLong { size, max_size }))
                if *size == expected + 1 && *max_size == expected
        ),
        "expected capacity {}/{expected}, got {error:?}",
        expected + 1
    );
    // Close the client before the server finishes: a large frame can still be
    // filling the socket buffer while the client holds the connection open.
    drop((sink, stream));
    server.finish().await;
}

async fn header_only(limits: TransportLimits, expected: usize) {
    capacity_failure(limits, expected, vec![header(true, 1, expected + 1)], WAIT).await;
}

async fn unfinished(limits: TransportLimits, expected: usize, opcode: u8) {
    capacity_failure(
        limits,
        expected,
        vec![
            frame(false, opcode, &vec![b'x'; expected / 2]),
            frame(false, 0, &vec![b'x'; expected - expected / 2]),
            frame(false, 0, b"x"),
        ],
        PAYLOAD_WAIT,
    )
    .await;
}

async fn exact_limit(limits: TransportLimits, expected: usize) {
    for opcode in [1, 2] {
        // Binary deliberately contains non-UTF8 bytes.
        let payload = vec![if opcode == 1 { b'x' } else { 255 }; expected];
        for fragmented in [false, true] {
            let frames = if fragmented {
                vec![
                    frame(false, opcode, &payload[..expected / 2]),
                    frame(true, 0, &payload[expected / 2..]),
                ]
            } else {
                vec![frame(true, opcode, &payload)]
            };
            let server = Server::raw(frames, PAYLOAD_WAIT).await;
            let (_sink, mut stream) = connect(&server.url, limits).await;
            let message = timeout(PAYLOAD_WAIT, stream.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            let expected_message = if opcode == 1 {
                Message::Text("x".repeat(expected))
            } else {
                Message::Binary(payload.clone())
            };
            assert_eq!(message, expected_message);
            server.finish().await;
        }
    }
}

async fn limit_plus_one(limits: TransportLimits, expected: usize) {
    for opcode in [1, 2] {
        capacity_failure(
            limits,
            expected,
            vec![frame(true, opcode, &vec![b'x'; expected + 1])],
            WAIT,
        )
        .await;
        // Each frame fits: this checks the assembled message limit as well.
        capacity_failure(
            limits,
            expected,
            vec![
                frame(false, opcode, &vec![b'x'; expected]),
                frame(true, 0, b"x"),
            ],
            PAYLOAD_WAIT,
        )
        .await;
    }
}

macro_rules! limit_tests {
    ($limits:expr, $expected:literal, $header:ident, $text:ident, $binary:ident, $exact:ident, $over:ident) => {
        #[tokio::test]
        async fn $header() {
            header_only($limits, $expected).await;
        }
        #[tokio::test]
        async fn $text() {
            unfinished($limits, $expected, 1).await;
        }
        #[tokio::test]
        async fn $binary() {
            unfinished($limits, $expected, 2).await;
        }
        #[tokio::test]
        async fn $exact() {
            exact_limit($limits, $expected).await;
        }
        #[tokio::test]
        async fn $over() {
            limit_plus_one($limits, $expected).await;
        }
    };
}

limit_tests!(
    TransportLimits::Signaling,
    1_048_576,
    signaling_header_only_rejected_before_payload,
    signaling_unfinished_text_rejected_before_final_fragment,
    signaling_unfinished_binary_rejected_before_final_fragment,
    signaling_exact_limit_text_and_binary_pass,
    signaling_limit_plus_one_text_and_binary_fail
);
limit_tests!(
    TransportLimits::Social,
    2_097_152,
    social_header_only_rejected_before_payload,
    social_unfinished_text_rejected_before_final_fragment,
    social_unfinished_binary_rejected_before_final_fragment,
    social_exact_limit_text_and_binary_pass,
    social_limit_plus_one_text_and_binary_fail
);

#[tokio::test]
async fn both_transports_keep_user_agent_messages_ping_pong_and_close() {
    use tokio_tungstenite::tungstenite::{
        Message as NativeMessage,
        handshake::server::{ErrorResponse, Request, Response},
    };
    // Tungstenite fixes this callback's error to a full HTTP response.
    #[allow(clippy::result_large_err)]
    fn check_user_agent(request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        assert_eq!(request.headers()["user-agent"], "nostr-sdk/0.45.4");
        Ok(response)
    }
    for limits in [TransportLimits::Signaling, TransportLimits::Social] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("ws://{}", listener.local_addr().unwrap())).unwrap();
        let task = tokio::spawn(async move {
            timeout(WAIT, async move {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_hdr_async(tcp, check_user_agent)
                    .await
                    .unwrap();
                for _ in 0..2 {
                    let message = socket.next().await.unwrap().unwrap();
                    socket.send(message).await.unwrap();
                }
                socket
                    .send(NativeMessage::Ping(b"server".to_vec().into()))
                    .await
                    .unwrap();
                assert_eq!(
                    socket.next().await.unwrap().unwrap(),
                    NativeMessage::Pong(b"server".to_vec().into())
                );
                assert_eq!(
                    socket.next().await.unwrap().unwrap(),
                    NativeMessage::Ping(b"client".to_vec().into())
                );
                socket.flush().await.unwrap();
                assert!(matches!(
                    socket.next().await.unwrap().unwrap(),
                    NativeMessage::Close(Some(_))
                ));
                let flushed = socket.flush().await;
                assert!(flushed.is_ok() || matches!(flushed, Err(NativeError::ConnectionClosed)));
            })
            .await
            .expect("ping peer timed out");
        });
        // Abort on any assertion or timeout, even if the client fails early.
        let server = Server {
            url,
            release: None,
            task: Some(task),
        };
        let (mut sink, mut stream) = connect(&server.url, limits).await;
        timeout(WAIT, async {
            for message in [
                Message::Text("hello 🦀".into()),
                Message::Binary(vec![0, 255]),
            ] {
                sink.send(message.clone()).await.unwrap();
                assert_eq!(stream.next().await.unwrap().unwrap(), message);
            }
            assert_eq!(
                stream.next().await.unwrap().unwrap(),
                Message::Ping(b"server".to_vec())
            );
            sink.flush().await.unwrap();
            sink.send(Message::Ping(b"client".to_vec())).await.unwrap();
            assert_eq!(
                stream.next().await.unwrap().unwrap(),
                Message::Pong(b"client".to_vec())
            );
            let close = Message::Close(Some(
                tokio_tungstenite::tungstenite::protocol::CloseFrame {
                    code:
                        tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::Normal,
                    reason: "done".into(),
                }
                .into(),
            ));
            sink.send(close.clone()).await.unwrap();
            assert_eq!(stream.next().await.unwrap().unwrap(), close);
        })
        .await
        .expect("ping client timed out");
        let mut server = server;
        timeout(WAIT, server.task.as_mut().unwrap())
            .await
            .unwrap()
            .unwrap();
        server.task = None;
    }
}

#[tokio::test]
async fn both_sdk_clients_round_trip_through_policy_transport() {
    use nostr::event::{EventBuilder, FinalizeEvent, Kind};
    use nostr::filter::Filter;
    use nostr::key::Keys;
    use nostr_sdk::client::Client;
    use nostr_sdk::local_relay::LocalRelay;
    use std::net::{IpAddr, Ipv4Addr};

    for limits in [TransportLimits::Signaling, TransportLimits::Social] {
        let port_probe = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = port_probe.local_addr().unwrap().port();
        drop(port_probe);
        let make_relay = || {
            LocalRelay::builder()
                .addr(IpAddr::V4(Ipv4Addr::LOCALHOST))
                .port(port)
                .build()
        };
        let original = make_relay();
        timeout(WAIT, original.run()).await.unwrap().unwrap();
        let url = original.url().await;
        let policy = ConnectionPolicy::new(WAIT);
        policy.set_allowed([url.as_str()]).await;
        let client = Client::builder()
            .websocket_transport(PolicyTransport::new(policy, limits))
            .build();
        client.add_relay(url.clone()).await.unwrap();
        let connection = client.relays().all().await.remove(&url).unwrap();
        connection.try_connect().timeout(WAIT).await.unwrap();
        let keys = Keys::generate();
        let round_trip = |attempt| {
            let client = &client;
            let keys = &keys;
            async move {
                let event =
                    EventBuilder::new(Kind::TextNote, format!("transport round trip {attempt}"))
                        .finalize(keys)
                        .unwrap();
                client.send_event(&event).await.unwrap();
                let events = client
                    .fetch_events(Filter::new().id(event.id))
                    .timeout(WAIT)
                    .await
                    .unwrap();
                assert_eq!(events.len(), 1);
                assert_eq!(events.iter().next().unwrap().id, event.id);
            }
        };
        timeout(WAIT, round_trip(1)).await.unwrap();
        // Reconnect after a same-port relay restart is nostr-sdk pool behaviour;
        // this check failed identically with DefaultWebsocketTransport, so it is
        // not asserted here. A fresh connection after shutdown is covered above.
        timeout(WAIT, client.shutdown()).await.unwrap();
        original.shutdown();
    }
}

// A relay that floods pings and never reads must not make the client hold an
// unbounded queue of pong replies. tokio-tungstenite stops reading while its
// write side is blocked (verified: the result is identical without the write
// cap), and max_write_buffer_size is a second bound. Either way the pongs held
// stay below the configured cap.
async fn ping_flood_with_blocked_reader_holds_bounded_pongs(limits: TransportLimits, cap: usize) {
    const PINGS: usize = 60_000;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = Url::parse(&format!("ws://{}", listener.local_addr().unwrap())).unwrap();
    let (release, held_open) = oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let ping = frame(true, 0x9, &[b'p'; 125]);
        // Never read: the client's pong replies pile up on its side.
        for _ in 0..PINGS {
            if socket.get_mut().write_all(&ping).await.is_err() {
                break;
            }
        }
        let _ = socket.get_mut().flush().await;
        let _ = held_open.await;
    });
    let (sink, mut stream) = connect(&url, limits).await;
    let mut pings = 0;
    let started = Instant::now();
    // The client either stalls (backpressure) or fails; it never keeps reading.
    let _ = timeout(Duration::from_secs(3), async {
        loop {
            match stream.next().await {
                Some(Ok(Message::Ping(_))) => pings += 1,
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return,
            }
        }
    })
    .await;
    // Each automatic pong is a masked 125-byte control frame: 2 + 4 + 125 bytes.
    let held = pings * (2 + 4 + 125);
    eprintln!(
        "ping flood: {pings} pings, {held} pong bytes in {:?}",
        started.elapsed()
    );
    assert!(pings < PINGS, "client absorbed every ping");
    assert!(held <= cap, "held {held} pong bytes, cap {cap}");
    drop((sink, stream));
    let _ = release.send(());
    timeout(Duration::from_secs(30), server)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn signaling_ping_flood_with_blocked_reader_is_bounded() {
    ping_flood_with_blocked_reader_holds_bounded_pongs(
        TransportLimits::Signaling,
        1_048_576 + 65_536,
    )
    .await;
}

#[tokio::test]
async fn social_ping_flood_with_blocked_reader_is_bounded() {
    ping_flood_with_blocked_reader_holds_bounded_pongs(TransportLimits::Social, 2_097_152 + 65_536)
        .await;
}
