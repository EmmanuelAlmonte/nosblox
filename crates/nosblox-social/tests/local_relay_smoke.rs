//! Proves the in-process test relay works on this machine. Later tests build on it.
use nostr::event::{EventBuilder, FinalizeEvent, Kind};
use nostr::filter::Filter;
use nostr::key::Keys;
use nostr_sdk::client::Client;
use nostr_sdk::local_relay::LocalRelay;
use std::time::Duration;

#[tokio::test]
async fn local_relay_round_trip() {
    let relay = LocalRelay::new();
    relay.run().await.unwrap();
    let url = relay.url().await;
    assert!(url.as_str().starts_with("ws://127.0.0.1:"), "{url}");

    let client = Client::default();
    client.add_relay(url.clone()).and_connect().await.unwrap();
    let keys = Keys::generate();
    let event = EventBuilder::new(Kind::TextNote, "hi")
        .finalize(&keys)
        .unwrap();
    client.send_event(&event).await.unwrap();
    let got = client
        .fetch_events(Filter::new().author(keys.public_key()))
        .timeout(Duration::from_secs(5))
        .await
        .unwrap();
    assert_eq!(got.len(), 1);
    client.shutdown().await;
}
