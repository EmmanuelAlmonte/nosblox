//! The JSON shape the desktop UI receives must match the TypeScript mirror in
//! `apps/desktop/src/api/types.ts` exactly. A renamed field here breaks the UI
//! silently, so every key is pinned.
use nosblox_social::{
    Contact, IdentityKind, IdentitySummary, ProfileEdit, ProfileView, PublishReport, RelayEntry,
    RelayFailure, SocialSnapshot, SyncReport,
};
use serde_json::{Value, json};

fn keys(v: &Value) -> Vec<String> {
    let mut k: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

fn sorted(names: &[&str]) -> Vec<String> {
    let mut k: Vec<_> = names.iter().map(|s| s.to_string()).collect();
    k.sort();
    k
}

fn snapshot() -> SocialSnapshot {
    SocialSnapshot {
        owner: "00".repeat(32),
        own_profile: Some(ProfileView::default()),
        contacts: vec![Contact {
            pubkey: "11".repeat(32),
            npub: "npub1x".into(),
            petname: None,
            relay_hint: None,
            profile: Some(ProfileView::default()),
            follows_me: true,
        }],
        followers: vec![],
        relays: vec![RelayEntry::public("wss://r", true, false)],
        synced_at: None,
        relay_list_published: false,
        private_only: false,
    }
}

#[test]
fn ui_contract_field_names() {
    let id = serde_json::to_value(IdentitySummary {
        kind: IdentityKind::ReadOnly,
        pubkey: String::new(),
        npub: String::new(),
    })
    .unwrap();
    assert_eq!(keys(&id), sorted(&["kind", "pubkey", "npub"]));
    assert_eq!(id["kind"], json!("read-only"));
    assert_eq!(
        serde_json::to_value(IdentityKind::Local).unwrap(),
        json!("local")
    );

    let snap = serde_json::to_value(snapshot()).unwrap();
    assert_eq!(
        keys(&snap),
        sorted(&[
            "owner",
            "ownProfile",
            "contacts",
            "followers",
            "relays",
            "syncedAt",
            "relayListPublished",
            "privateOnly"
        ])
    );
    assert_eq!(snap["syncedAt"], Value::Null);
    assert_eq!(
        keys(&snap["contacts"][0]),
        sorted(&[
            "pubkey",
            "npub",
            "petname",
            "relayHint",
            "profile",
            "followsMe"
        ])
    );
    assert_eq!(
        keys(&snap["ownProfile"]),
        sorted(&["name", "displayName", "about", "nip05"])
    );
    assert_eq!(
        keys(&snap["relays"][0]),
        sorted(&["url", "read", "write", "private", "plaintextConfirmed"])
    );

    let failure = RelayFailure {
        url: "wss://r".into(),
        error: "e".into(),
    };
    let sync = serde_json::to_value(SyncReport {
        snapshot: snapshot(),
        answered: vec![],
        failed: vec![failure.clone()],
    })
    .unwrap();
    assert_eq!(keys(&sync), sorted(&["snapshot", "answered", "failed"]));
    assert_eq!(keys(&sync["failed"][0]), sorted(&["url", "error"]));

    let publish = serde_json::to_value(PublishReport {
        snapshot: snapshot(),
        accepted_by: vec![],
        rejected_by: vec![failure],
    })
    .unwrap();
    assert_eq!(
        keys(&publish),
        sorted(&["snapshot", "acceptedBy", "rejectedBy"])
    );
}

#[test]
fn ui_profile_edit_input() {
    // The UI sends only changed fields, camelCase; '' clears a field.
    let edit: ProfileEdit = serde_json::from_value(json!({ "displayName": "" })).unwrap();
    assert_eq!(edit.display_name.as_deref(), Some(""));
    assert_eq!(edit.name, None);
    assert_eq!(edit.about, None);
    let relays: Vec<RelayEntry> =
        serde_json::from_value(json!([{ "url": "wss://r", "read": true, "write": true }])).unwrap();
    assert_eq!(relays.len(), 1);
}
