//! Restores the tag order of a relay-delivered event when a relay returned the
//! event's tags in another order (LX6, 2026-11-29).
//!
//! An event id hashes the tags in their order (NIP-01), so a relay that stores
//! tags as unordered rows and returns them in database order breaks the id, and
//! nostr-sdk then drops the event as invalid before nosblox sees it. Emma's
//! relay (Netstr v2.0.1) did this for about two of three gift wraps
//! (`p`, `expiration` came back as `expiration`, `p`), so invites, join details
//! and revokes were lost at random although the relay had answered OK.
//!
//! This only reorders: it tries the other orders of a short tag list and keeps
//! one whose computed id equals the event's own id. Nothing else changes, and
//! nostr-sdk still verifies the signature over that id afterwards, so an event
//! that was not signed with exactly these tags is still refused.

use nostr::event::{Event, EventId, Tag, Tags};
use serde_json::Value;

/// Tag lists up to this length are tried in every order (4! = 24 hashes at
/// most). Gift wraps and presence wraps carry two or three tags.
const MAX_REORDER_TAGS: usize = 4;

/// For a relay `EVENT` message whose event id does not match its tags as sent,
/// the same message with the tags in the order that matches the id; None when
/// the message is not an EVENT, already matches, or no order matches.
pub(crate) fn restore_tag_order(text: &str) -> Option<String> {
    let Value::Array(mut parts) = serde_json::from_str::<Value>(text).ok()? else {
        return None;
    };
    if parts.len() != 3 || parts[0].as_str() != Some("EVENT") {
        return None;
    }
    let event: Event = serde_json::from_value(parts[2].clone()).ok()?;
    if event.verify_id() {
        return None;
    }
    let tags: Vec<Tag> = event.tags.iter().cloned().collect();
    if tags.len() < 2 || tags.len() > MAX_REORDER_TAGS {
        return None;
    }
    let mut order: Vec<usize> = (0..tags.len()).collect();
    while next_permutation(&mut order) {
        let candidate = Tags::from_list(order.iter().map(|&i| tags[i].clone()).collect());
        let id = EventId::compute(
            &event.pubkey,
            &event.created_at,
            &event.kind,
            &candidate,
            &event.content,
        );
        if id == event.id {
            let restored = Event::new(
                event.id,
                event.pubkey,
                event.created_at,
                event.kind,
                candidate.to_vec(),
                event.content.clone(),
                event.sig,
            );
            parts[2] = serde_json::to_value(&restored).ok()?;
            return serde_json::to_string(&Value::Array(parts)).ok();
        }
    }
    None
}

/// Lexicographic next permutation; false once the last one was reached. The
/// identity order (as received) is skipped because it failed already.
fn next_permutation(order: &mut [usize]) -> bool {
    let Some(i) = (1..order.len()).rev().find(|&i| order[i - 1] < order[i]) else {
        return false;
    };
    let j = (i..order.len())
        .rev()
        .find(|&j| order[j] > order[i - 1])
        .unwrap_or(i);
    order.swap(i - 1, j);
    order[i..].reverse();
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use nostr::event::{EventBuilder, FinalizeEvent, Kind};
    use nostr::key::Keys;
    use nostr::types::Timestamp;

    fn wrap(tags: Vec<Tag>) -> Event {
        let keys = Keys::generate();
        EventBuilder::new(Kind::GiftWrap, "sealed")
            .tags(tags)
            .custom_created_at(Timestamp::from_secs(1_796_000_000))
            .finalize(&keys)
            .unwrap()
    }

    fn reordered_message(event: &Event, order: &[usize]) -> String {
        let mut value: Value = serde_json::to_value(event).unwrap();
        let tags = value["tags"].as_array().unwrap().clone();
        value["tags"] = Value::Array(order.iter().map(|&i| tags[i].clone()).collect());
        serde_json::to_string(&serde_json::json!(["EVENT", "sub", value])).unwrap()
    }

    fn p_and_expiration() -> Vec<Tag> {
        vec![
            Tag::public_key(Keys::generate().public_key()),
            Tag::expiration(Timestamp::from_secs(1_796_259_200)),
        ]
    }

    #[test]
    fn swapped_wrap_tags_are_restored_and_the_signature_verifies() {
        let event = wrap(p_and_expiration());
        let swapped = reordered_message(&event, &[1, 0]);
        // The relay's order breaks the id: nostr-sdk would drop this event.
        let broken: Value = serde_json::from_str(&swapped).unwrap();
        assert!(
            serde_json::from_value::<Event>(broken[2].clone())
                .unwrap()
                .verify()
                .is_err()
        );

        let fixed = restore_tag_order(&swapped).expect("order restored");
        let value: Value = serde_json::from_str(&fixed).unwrap();
        assert_eq!(value[0], "EVENT");
        assert_eq!(value[1], "sub");
        let restored = serde_json::from_value::<Event>(value[2].clone()).unwrap();
        restored.verify().unwrap();
        assert_eq!(restored, event);
    }

    #[test]
    fn three_tags_in_any_relay_order_are_restored() {
        let mut tags = p_and_expiration();
        tags.push(Tag::parse(["x", "extra"]).unwrap());
        let event = wrap(tags);
        for order in [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            let fixed = restore_tag_order(&reordered_message(&event, &order)).unwrap();
            let value: Value = serde_json::from_str(&fixed).unwrap();
            let restored = serde_json::from_value::<Event>(value[2].clone()).unwrap();
            restored.verify().unwrap();
            assert_eq!(restored, event);
        }
    }

    #[test]
    fn intact_events_and_other_messages_are_left_alone() {
        let event = wrap(p_and_expiration());
        assert_eq!(restore_tag_order(&reordered_message(&event, &[0, 1])), None);
        assert_eq!(restore_tag_order(r#"["EOSE","sub"]"#), None);
        assert_eq!(restore_tag_order(r#"["OK","id",true,""]"#), None);
        assert_eq!(restore_tag_order("not json"), None);
    }

    #[test]
    fn a_changed_tag_is_never_made_to_verify() {
        let event = wrap(p_and_expiration());
        let mut value: Value = serde_json::to_value(event).unwrap();
        // Another recipient and the relay's order: no order matches the id.
        value["tags"] = serde_json::json!([
            ["expiration", "1796259200"],
            ["p", Keys::generate().public_key().to_hex()]
        ]);
        let text = serde_json::to_string(&serde_json::json!(["EVENT", "sub", value])).unwrap();
        assert_eq!(restore_tag_order(&text), None);
    }

    #[test]
    fn long_tag_lists_are_not_permuted() {
        let mut tags = p_and_expiration();
        for i in 0..3 {
            tags.push(Tag::parse(["x", &i.to_string()]).unwrap());
        }
        let event = wrap(tags);
        assert_eq!(
            restore_tag_order(&reordered_message(&event, &[1, 0, 2, 3, 4])),
            None
        );
    }
}
