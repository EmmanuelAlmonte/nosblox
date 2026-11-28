//! Offline cross-check of core's deterministic vectors against nostr 0.45.5.
use nostr_sdk::prelude::{Event, EventId};
use serde_json::Value;
#[test]
fn va35_core_vectors_agree_with_nostr_0455() {
    let data: Value = serde_json::from_str(include_str!("data/curator-vectors.json")).unwrap();
    assert_eq!(data["valid"].as_array().unwrap().len(), 12);
    assert_eq!(data["invalid"].as_array().unwrap().len(), 4);
    for v in data["valid"].as_array().unwrap() {
        let e = Event::from_json(serde_json::to_vec(v).unwrap()).unwrap();
        e.verify().unwrap();
        assert_eq!(
            e.id,
            EventId::compute(&e.pubkey, &e.created_at, &e.kind, &e.tags, &e.content)
        );
    }
    for v in data["invalid"].as_array().unwrap() {
        let e = Event::from_json(serde_json::to_vec(v).unwrap()).unwrap();
        assert!(e.verify().is_err());
    }
}
