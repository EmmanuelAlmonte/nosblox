mod curator_support;
use curator_support::*;
use nosblox_core::{
    curator::{self, Event},
    deploy::Engine,
    hub, util,
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

#[test]
fn va34_envelopes_profiles_and_individual_negative_controls() {
    let f = Fixture::new();
    for label in [
        "reviewed",
        "revoked",
        "build-provenance",
        "rebuilt-and-matched",
    ] {
        let e = f.event(label);
        assert_eq!(f.outcome(&e).outcome, "accepted", "{label}");
    }
    let file = signed(
        3,
        1063,
        vec![
            vec!["url".into(), f.url.clone()],
            vec!["m".into(), "application/zip".into()],
            vec!["x".into(), f.hash.clone()],
        ],
        "fixture file",
        NOW,
    );
    let report = signed(
        1,
        1984,
        vec![
            vec!["x".into(), f.hash.clone(), "malware".into()],
            vec!["e".into(), file.id.clone(), "malware".into()],
            vec!["p".into(), file.pubkey.clone()],
        ],
        "Dated observation.",
        NOW,
    );
    assert_eq!(
        curator::evaluate(
            &report,
            0,
            &[file.clone(), report.clone()],
            Some(&f.load()),
            NOW
        )
        .outcome,
        "accepted"
    );
    file.verify().unwrap();
    let e = f.event("reviewed");
    for change in 0..4 {
        let mut bad = e.clone();
        match change {
            0 => bad.tags[2][1].push('x'),
            1 => bad.content.push('x'),
            2 => bad.sig = "a".repeat(128),
            _ => bad.id = bad.id.to_uppercase(),
        };
        assert!(bad.verify().is_err(), "integrity control {change}");
    }
    // The lower-case spelling really is pinned, and the valid spelling passes.
    assert!(!f.load().pin_urls(&f.hash).is_empty());
    assert_eq!(f.outcome(&e).outcome, "accepted");
    for hash in [
        f.hash[..63].to_owned(),
        f.hash.to_uppercase(),
        "z".repeat(64),
    ] {
        let mut bad = e.clone();
        bad.tags[3][1] = hash;
        assert_eq!(f.outcome(&resign(&bad)).reason.as_deref(), Some("profile"));
    }
    let unpinned = signed(3, e.kind, e.tags.clone(), &e.content, NOW);
    assert_eq!(f.outcome(&unpinned).reason.as_deref(), Some("unknown-key"));
    let wrong = signed(1, 1, e.tags.clone(), &e.content, NOW);
    assert_eq!(f.outcome(&wrong).reason.as_deref(), Some("unsupported"));
    let bytes = serde_json::to_string(&e).unwrap();
    for bad in [
        bytes.replacen("{", "{\"extra\":1,", 1),
        bytes.replacen("{", "{\"kind\":1985,", 1),
        bytes.replace(&format!("\"created_at\":{NOW}"), "\"created_at\":1.5"),
    ] {
        assert!(serde_json::from_str::<Event>(&bad).is_err());
    }
}
#[test]
fn va35_vectors_regenerate_identical_bytes() {
    let texts = [
        "unicode é",
        "quotes \"",
        "backslash \\",
        "slash /",
        "emoji 😀",
        "non-BMP 𐀀",
        "",
        "a",
        "日本語",
        "e\u{301}",
        "<&>",
        "line separators \u{2028}\u{2029}",
    ];
    let good: Vec<_> = texts
        .iter()
        .map(|s| signed(1, 1985, vec![vec!["r".into(), "".into()]], s, NOW))
        .collect();
    let mut bad = good[..4].to_vec();
    bad[0].content.push('x');
    bad[1].sig = "0".repeat(128);
    bad[2].id = "0".repeat(64);
    bad[3].tags[0][1].push('x');
    let vectors = serde_json::to_vec_pretty(&json!({"valid":good,"invalid":bad})).unwrap();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../nosblox-social/tests/data/curator-vectors.json");
    assert_eq!(vectors, fs::read(path).unwrap());
    for e in good {
        e.verify().unwrap();
    }
    for e in bad {
        assert!(e.verify().is_err());
    }
}
#[test]
fn va36_trust_root_defects_roles_retirement_and_repository_keys() {
    let f = Fixture::new();
    let base = serde_json::to_value(root()).unwrap();
    let defects: Vec<fn(&mut Value)> = vec![
        (|v| v["extra"] = true.into()),
        (|v| v["schema"] = "wrong".into()),
        (|v| v["curators"][0]["pubkey"] = "A".repeat(64).into()),
        (|v| v["curators"][0]["pubkey"] = "f".repeat(64).into()),
        (|v| v["curators"][0]["extra"] = true.into()),
        (|v| v["curators"][1]["name"] = v["curators"][0]["name"].clone()),
        (|v| v["curators"][1]["pubkey"] = v["curators"][0]["pubkey"].clone()),
        (|v| v["curators"][0]["status"] = "other".into()),
        (|v| v["curators"][0]["retired_reason"] = Value::Null),
        (|v| {
            v["curators"][2]
                .as_object_mut()
                .unwrap()
                .remove("retired_reason");
        }),
        (|v| v["curators"][2]["retired_on"] = "bad".into()),
        (|v| v["curators"][0]["evidence"] = "UNRESOLVED".into()),
        (|v| v["curators"][0]["name"] = "\u{202e}".into()),
        (|v| v["curators"][0]["roles"] = json!([])),
        (|v| v["curators"][0]["roles"] = json!(["curator", "curator"])),
        (|v| v["curators"][0]["roles"] = json!(["owner"])),
        (|v| v["curators"][0]["name"] = "safe".into()),
        (|v| v["curators"][0]["added_on"] = "bad".into()),
        (|v| v["curators"][0]["status"] = "retired".into()),
        (|v| v["curators"][0]["retired_on"] = "2026-11-20".into()),
        (|v| v["curators"][1] = v["curators"][0].clone()),
        (|v| v["curators"] = json!(vec![v["curators"][0].clone(); 17])),
    ];
    for edit in defects {
        let mut v = base.clone();
        edit(&mut v);
        f.write("registry/catalog/curators.json", &v);
        assert_eq!(
            hub::Catalog::load(&f.catalog).unwrap_err().code,
            "INVALID_CATALOG"
        );
    }
    f.write("registry/catalog/curators.json", &base);
    for (n, label, reason) in [
        (2, "revoked", Some("role")),
        (4, "reviewed", Some("retired-key")),
        (4, "revoked", None),
        (3, "revoked", Some("unknown-key")),
        (2, "build-provenance", None),
        (2, "rebuilt-and-matched", None),
    ] {
        let e = f.event(label);
        let e = signed(n, e.kind, e.tags, &e.content, NOW);
        assert_eq!(f.outcome(&e).reason.as_deref(), reason);
    }
    fs::remove_file(f.catalog.join("registry/catalog/curators.json")).unwrap();
    assert_eq!(
        f.outcome(&f.event("revoked")).reason.as_deref(),
        Some("unknown-key")
    );
    let shipped = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../registry/catalog");
    for name in ["curators.json", "records.json"] {
        if let Ok(bytes) = fs::read(shipped.join(name)) {
            let text = String::from_utf8(bytes).unwrap();
            for n in 1..=4 {
                assert!(
                    !text.contains(&key(n).x_only_public_key().0.to_string()),
                    "fixture key {n} shipped"
                );
            }
        }
    }
}
#[test]
fn va37_positive_policy_each_rejection_and_boundary() {
    let f = Fixture::new();
    let e = f.event("reviewed");
    for (case, reason) in [
        (0, "not-in-catalog"),
        (1, "profile"),
        (2, "verdict-word"),
        (3, "profile"),
        (4, "unsupported"),
        (5, "future"),
        (6, "expired"),
        (7, "too-old"),
    ] {
        let mut bad = e.clone();
        match case {
            0 => bad.tags[3][1] = "a".repeat(64),
            1 => bad.tags[2][1].push('x'),
            2 => bad.content = "Safe".into(),
            3 => bad.tags.push(vec!["trusted".into(), "true".into()]),
            4 => bad.tags[1][1] = "safe".into(),
            5 => bad.created_at = (NOW + 601) as u32,
            6 => bad.tags.push(vec!["expiration".into(), NOW.to_string()]),
            _ => bad.created_at = (curator::FORMAT_EPOCH - 1) as u32,
        };
        assert_eq!(
            f.outcome(&resign(&bad)).reason.as_deref(),
            Some(reason),
            "case {case}"
        );
    }
    let mut boundary = e;
    boundary.created_at = (NOW + 600) as u32;
    assert_eq!(f.outcome(&resign(&boundary)).outcome, "accepted");
}
#[test]
fn va38_import_dedupe_order_replacement_and_ties() {
    let f = Fixture::new();
    let engine = Engine::with_steam_roots(&f.data, Vec::new()).unwrap();
    let c = f.load();
    let old = f.event("reviewed");
    let newer = signed(1, old.kind, old.tags.clone(), "New observation", NOW + 1);
    let tied = signed(1, old.kind, old.tags.clone(), "Other observation", NOW + 1);
    let input = records(vec![old.clone(), newer.clone(), tied.clone()]);
    curator::import(&engine, &c, &input, NOW + 2).unwrap();
    let before = fs::read(f.data.join(curator::STORE)).unwrap();
    let out = curator::import(&engine, &c, &input, NOW + 2).unwrap();
    assert!(out.iter().all(|o| o.outcome == "duplicate"));
    assert_eq!(before, fs::read(f.data.join(curator::STORE)).unwrap());
    assert_eq!(
        curator::read(&f.data.join(curator::STORE))
            .unwrap()
            .unwrap()
            .events
            .len(),
        3
    );
    let view = hub::show_view_with_records(&f.catalog, "skycraft", Some(&f.data), NOW + 2).unwrap();
    let (views, _) = curator::views(&c, Some(&f.data), NOW + 2);
    assert_eq!(
        views[&f.hash]["reviews"][0]["event_id"],
        std::cmp::min(newer.id, tied.id)
    );
    fs::remove_file(f.data.join(curator::STORE)).unwrap();
    curator::import(
        &engine,
        &c,
        &records(input.events.into_iter().rev().collect()),
        NOW + 2,
    )
    .unwrap();
    assert_eq!(
        view,
        hub::show_view_with_records(&f.catalog, "skycraft", Some(&f.data), NOW + 2).unwrap()
    );
}
#[test]
fn va39_revocations_warnings_bad_hash_atomic_failure_and_tamper() {
    let f = Fixture::new();
    let engine = Engine::with_steam_roots(&f.data, Vec::new()).unwrap();
    let c = f.load();
    let mut e = f.event("revoked");
    e.tags.push(vec!["expiration".into(), "1".into()]);
    e.tags.push(vec!["extra".into(), "value".into()]);
    e.content = String::new();
    e = resign(&e);
    let o = f.outcome(&e);
    assert_eq!(o.outcome, "accepted");
    for w in [
        "expiration-ignored",
        "extra-tags-ignored",
        "reason-not-shown",
    ] {
        assert!(o.warnings.contains(&w.into()));
    }
    curator::import(&engine, &c, &records(vec![e.clone()]), NOW).unwrap();
    assert_eq!(
        curator::check_gate(Some(&f.catalog), &f.data, std::slice::from_ref(&f.hash))
            .unwrap_err()
            .code,
        "REVOKED_HASH"
    );
    let before = fs::read(f.data.join(curator::STORE)).unwrap();
    let mut bad = e.clone();
    bad.tags[3][1] = "bad".into();
    bad = resign(&bad);
    assert_eq!(
        curator::import(&engine, &c, &records(vec![bad]), NOW)
            .unwrap_err()
            .code,
        "INVALID_CURATOR_RECORDS"
    );
    let mut tampered = f.event("reviewed");
    tampered.content.push('x');
    assert!(
        curator::import(
            &engine,
            &c,
            &records(vec![f.event("reviewed"), tampered]),
            NOW
        )
        .is_err()
    );
    assert_eq!(before, fs::read(f.data.join(curator::STORE)).unwrap());
    let mut forged = f.event("reviewed");
    forged.content.push('x');
    fs::write(
        f.data.join(curator::STORE),
        serde_json::to_vec(&records(vec![e, forged])).unwrap(),
    )
    .unwrap();
    let unreadable = curator::read(&f.data.join(curator::STORE)).unwrap_err();
    assert_eq!(unreadable.code, "INVALID_CURATOR_RECORDS");
    assert!(unreadable.message.contains("event 1"));
    assert_eq!(
        hub::show_view_with_records(&f.catalog, "skycraft", Some(&f.data), NOW).unwrap()["records_state"]
            ["imported"],
        "unreadable"
    );
    fs::write(f.data.join(curator::STORE), b"damaged store").unwrap();
    assert_eq!(
        curator::check_gate(None, &f.data, &[]).unwrap_err().code,
        "INVALID_CURATOR_RECORDS"
    );
    assert_eq!(
        hub::show_view_with_records(&f.catalog, "skycraft", Some(&f.data), NOW).unwrap()["records_state"]
            ["imported"],
        "unreadable"
    );
}
#[test]
fn va43_bundle_coherence_strictness_and_no_shipped_fixtures() {
    let f = Fixture::new();
    let e = f.event("revoked");
    f.write(
        "registry/catalog/records.json",
        &serde_json::to_value(records(vec![e.clone()])).unwrap(),
    );
    assert_eq!(
        hub::Catalog::load(&f.catalog).unwrap_err().code,
        "INVALID_CATALOG"
    );
    let path = f.catalog.join("registry/catalog/skycraft/entry.json");
    let mut v: Value = util::read_json(&path).unwrap();
    v["current"] = Value::Null;
    v["releases"][0]["state"] = "revoked".into();
    v["releases"][0]["revocation"] =
        json!({"reason":"Withdrawn.","on":"2026-11-28","by":"Fixture"});
    f.write("registry/catalog/skycraft/entry.json", &v);
    assert!(hub::Catalog::load(&f.catalog).is_ok());
    v["releases"][0]["revocation"] = Value::Null;
    f.write("registry/catalog/skycraft/entry.json", &v);
    assert!(hub::Catalog::load(&f.catalog).is_ok());
    for events in [
        vec![e.clone(), e.clone()],
        vec![signed(3, e.kind, e.tags.clone(), &e.content, NOW)],
        vec![signed(1, 1, e.tags.clone(), &e.content, NOW)],
    ] {
        f.write(
            "registry/catalog/records.json",
            &serde_json::to_value(records(events)).unwrap(),
        );
        assert_eq!(
            hub::Catalog::load(&f.catalog).unwrap_err().code,
            "INVALID_CATALOG"
        );
    }
}
#[test]
fn va42_recorded_outcomes_do_not_raise_level_and_text_table_va17() {
    let f = Fixture::new();
    let mut c = f.load();
    let hashes: Vec<_> = c
        .entry("skycraft")
        .unwrap()
        .current()
        .unwrap()
        .artifacts
        .iter()
        .map(|a| a.sha256.clone())
        .collect();
    let mut events = Vec::new();
    for hash in hashes {
        for label in ["reviewed", "rebuilt-and-matched"] {
            let mut e = f.event(label);
            e.tags[3][1] = hash.clone();
            e.tags[2][1] = c.pin_urls(&hash)[0].into();
            events.push(resign(&e));
        }
    }
    c.records = records(events);
    assert_eq!(
        hub::record_outcomes(Some(&c), &f.data, "skycraft", NOW),
        (true, true)
    );
    assert_eq!(
        hub::record_outcomes(Some(&c), &f.data, "missing", NOW),
        (false, false)
    );
    for text in curator::FIXED_TEXTS {
        for word in [
            "safe", "clean", "clear", "verified", "trusted", "malware", "virus",
        ] {
            assert!(
                !text
                    .to_lowercase()
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| w == word)
            );
        }
    }
    assert!(hub::RESERVED_IDS.contains(&"check-records"));
    assert!(hub::RESERVED_IDS.contains(&"import-records"));
}
#[test]
fn va34_core_curator_is_public_key_only_and_socket_free() {
    let production = include_str!("../src/curator.rs");
    for needle in [
        "SecretKey",
        "Keypair",
        "sign_schnorr",
        "TcpStream",
        "UdpSocket",
        "reqwest",
        "nostr_sdk",
        "std::net",
        "Command::",
    ] {
        assert!(!production.contains(needle), "{needle}");
    }
    let manifest = include_str!("../Cargo.toml");
    assert!(manifest.contains("default-features = false, features = [\"alloc\"]"));
}

// BIP-340 vectors from secp256k1-sys 0.10.1, depend/secp256k1/src/modules/
// schnorrsig/tests_impl.h. libsecp256k1, Copyright (c) 2019-2022 Pieter Wuille,
// Jonas Nick, Tim Ruffing; MIT license, upstream COPYING retained in the crate.
#[test]
fn va35_bip340_cached_vectors_zero_through_three_and_failure() {
    use secp256k1::{Keypair, Secp256k1, XOnlyPublicKey, schnorr::Signature};
    let decode = |s: &str| {
        s.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect::<Vec<_>>()
    };
    {
        let pk = decode("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9");
        let msg = decode("0000000000000000000000000000000000000000000000000000000000000000");
        let sig = decode(
            "e907831f80848d1069a5371b402410364bdf1c5f8307b0084c55f1ce2dca821525f66a4a85ea8b71e482a74f382d2ce5ebeee8fdb2172f477df4900d310536c0",
        );
        assert!(
            Secp256k1::verification_only()
                .verify_schnorr(
                    &Signature::from_slice(&sig).unwrap(),
                    &msg,
                    &XOnlyPublicKey::from_slice(&pk).unwrap()
                )
                .is_ok()
        );
        let kp = Keypair::from_seckey_slice(
            &Secp256k1::new(),
            &decode("0000000000000000000000000000000000000000000000000000000000000003"),
        )
        .unwrap();
        let aux: [u8; 32] =
            decode("0000000000000000000000000000000000000000000000000000000000000000")
                .try_into()
                .unwrap();
        assert_eq!(
            Secp256k1::new()
                .sign_schnorr_with_aux_rand(&msg, &kp, &aux)
                .as_ref()
                .as_slice(),
            sig.as_slice()
        );
    }
    {
        let pk = decode("dff1d77f2a671c5f36183726db2341be58feae1da2deced843240f7b502ba659");
        let msg = decode("243f6a8885a308d313198a2e03707344a4093822299f31d0082efa98ec4e6c89");
        let sig = decode(
            "6896bd60eeae296db48a229ff71dfe071bde413e6d43f917dc8dcf8c78de33418906d11ac976abccb20b091292bff4ea897efcb639ea871cfa95f6de339e4b0a",
        );
        assert!(
            Secp256k1::verification_only()
                .verify_schnorr(
                    &Signature::from_slice(&sig).unwrap(),
                    &msg,
                    &XOnlyPublicKey::from_slice(&pk).unwrap()
                )
                .is_ok()
        );
        let kp = Keypair::from_seckey_slice(
            &Secp256k1::new(),
            &decode("b7e151628aed2a6abf7158809cf4f3c762e7160f38b4da56a784d9045190cfef"),
        )
        .unwrap();
        let aux: [u8; 32] =
            decode("0000000000000000000000000000000000000000000000000000000000000001")
                .try_into()
                .unwrap();
        assert_eq!(
            Secp256k1::new()
                .sign_schnorr_with_aux_rand(&msg, &kp, &aux)
                .as_ref()
                .as_slice(),
            sig.as_slice()
        );
    }
    {
        let pk = decode("dd308afec5777e13121fa72b9cc1b7cc0139715309b086c960e18fd969774eb8");
        let msg = decode("7e2d58d8b3bcdf1abadec7829054f90dda9805aab56c77333024b9d0a508b75c");
        let sig = decode(
            "5831aaeed7b44bb74e5eab94ba9d4294c49bcf2a60728d8b4c200f50dd313c1bab745879a5ad954a72c45a91c3a51d3c7adea98d82f8481e0e1e03674a6f3fb7",
        );
        assert!(
            Secp256k1::verification_only()
                .verify_schnorr(
                    &Signature::from_slice(&sig).unwrap(),
                    &msg,
                    &XOnlyPublicKey::from_slice(&pk).unwrap()
                )
                .is_ok()
        );
        let kp = Keypair::from_seckey_slice(
            &Secp256k1::new(),
            &decode("c90fdaa22168c234c4c6628b80dc1cd129024e088a67cc74020bbea63b14e5c9"),
        )
        .unwrap();
        let aux: [u8; 32] =
            decode("c87aa53824b4d7ae2eb035a2b5bbbccc080e76cdc6d1692c4b0b62d798e6d906")
                .try_into()
                .unwrap();
        assert_eq!(
            Secp256k1::new()
                .sign_schnorr_with_aux_rand(&msg, &kp, &aux)
                .as_ref()
                .as_slice(),
            sig.as_slice()
        );
    }
    {
        let pk = decode("25d1dff95105f5253c4022f628a996ad3a0d95fbf21d468a1b33f8c160d8f517");
        let msg = decode("ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff");
        let sig = decode(
            "7eb0509757e246f19449885651611cb965ecc1a187dd51b64fda1edc9637d5ec97582b9cb13db3933705b32ba982af5af25fd78881ebb32771fc5922efc66ea3",
        );
        assert!(
            Secp256k1::verification_only()
                .verify_schnorr(
                    &Signature::from_slice(&sig).unwrap(),
                    &msg,
                    &XOnlyPublicKey::from_slice(&pk).unwrap()
                )
                .is_ok()
        );
        let kp = Keypair::from_seckey_slice(
            &Secp256k1::new(),
            &decode("0b432b2677937381aef05bb02a66ecd012773062cf3fa2549e44f58ed2401710"),
        )
        .unwrap();
        let aux: [u8; 32] =
            decode("ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff")
                .try_into()
                .unwrap();
        assert_eq!(
            Secp256k1::new()
                .sign_schnorr_with_aux_rand(&msg, &kp, &aux)
                .as_ref()
                .as_slice(),
            sig.as_slice()
        );
    }
    {
        let pk = decode("dff1d77f2a671c5f36183726db2341be58feae1da2deced843240f7b502ba659");
        let msg = decode("243f6a8885a308d313198a2e03707344a4093822299f31d0082efa98ec4e6c89");
        let sig = decode(
            "fff97bd5755eeea420453a14355235d382f6472f8568a18b2f057a14602975563cc27944640ac607cd107ae10923d9ef7a73c643e166be5ebeafa34b1ac553e2",
        );
        assert!(
            Secp256k1::verification_only()
                .verify_schnorr(
                    &Signature::from_slice(&sig).unwrap(),
                    &msg,
                    &XOnlyPublicKey::from_slice(&pk).unwrap()
                )
                .is_err()
        );
    }
}

#[test]
fn va35_profile_fixture_regenerates_identical_bytes() {
    let f = Fixture::new();
    let bytes=serde_json::to_vec_pretty(&json!({"curators":root(),"events":(["reviewed","revoked","build-provenance","rebuilt-and-matched"].map(|label| {let e=f.event(label); signed(1,e.kind,e.tags,&e.content,NOW-86400)}))})).unwrap();
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../nosblox-social/tests/data/curator-fixtures.json");
    assert_eq!(bytes, fs::read(path).unwrap());
}

#[test]
fn va34_raw_event_bound_controls_and_profile_support_failures() {
    let f = Fixture::new();
    let e = f.event("reviewed");
    let event = serde_json::to_string(&e).unwrap();
    let padded = format!(
        "{{\"schema\":\"{}\",\"events\":[{}{}]}}",
        curator::SCHEMA,
        " ".repeat(17000),
        event
    );
    // Leading whitespace is outside the event; padding inside the object is not.
    assert!(curator::parse(padded.as_bytes()).is_ok());
    let padded = event.replacen('{', &format!("{{{}", " ".repeat(17000)), 1);
    assert!(
        curator::parse(
            format!(
                "{{\"schema\":\"{}\",\"events\":[{padded}]}}",
                curator::SCHEMA
            )
            .as_bytes()
        )
        .is_err()
    );
    for bad in ["\u{0001}", "\u{061c}", "\u{200f}", "\u{2069}"] {
        let e = signed(1, 1985, e.tags.clone(), bad, NOW);
        assert!(e.verify().is_err());
    }
    let e = signed(1, 1985, vec![vec!["a".repeat(1024); 8]; 32], "", NOW);
    assert!(e.verify().is_err());
}
#[test]
fn va38_revocation_badge_uses_the_earliest_timestamp_within_a_day() {
    let f = Fixture::new();
    let mut c = f.load();
    let e = f.event("revoked");
    let earlier = signed(1, 1985, e.tags.clone(), "First withdrawal.", NOW - 1);
    c.records = records(vec![e, earlier.clone()]);
    let (views, _) = curator::views(&c, None, NOW);
    assert_eq!(views[&f.hash]["revocations"][0]["event_id"], earlier.id);
}
#[test]
fn va43_supporting_events_obey_the_bundled_verdict_rule() {
    let f = Fixture::new();
    let file = signed(
        3,
        1063,
        vec![
            vec!["url".into(), f.url.clone()],
            vec!["m".into(), "application/zip".into()],
            vec!["x".into(), f.hash.clone()],
        ],
        "Safe",
        NOW,
    );
    let report = signed(
        1,
        1984,
        vec![
            vec!["x".into(), f.hash.clone(), "other".into()],
            vec!["e".into(), file.id.clone(), "other".into()],
            vec!["p".into(), file.pubkey.clone()],
        ],
        "Dated observation.",
        NOW,
    );
    f.write(
        "registry/catalog/records.json",
        &serde_json::to_value(records(vec![file, report])).unwrap(),
    );
    assert_eq!(
        hub::Catalog::load(&f.catalog).unwrap_err().code,
        "INVALID_CATALOG"
    );
}

#[test]
fn va42_full_byte_bound_leaves_the_store_unchanged() {
    let f = Fixture::new();
    let c = f.load();
    let engine = Engine::with_steam_roots(&f.data, Vec::new()).unwrap();
    let base = f.event("reviewed");
    let make = |n: usize| {
        signed(
            1,
            base.kind,
            base.tags.clone(),
            &format!("{n:04}{}", "x".repeat(4000)),
            NOW,
        )
    };
    let stored = records((0..200).map(make).collect());
    let bytes = serde_json::to_vec(&stored).unwrap();
    assert!(bytes.len() < curator::MAX_BYTES);
    fs::write(f.data.join(curator::STORE), &bytes).unwrap();
    let input = records((200..250).map(make).collect());
    assert_eq!(
        curator::import(&engine, &c, &input, NOW).unwrap_err().code,
        "CURATOR_RECORDS_FULL"
    );
    assert_eq!(fs::read(f.data.join(curator::STORE)).unwrap(), bytes);
}

#[test]
fn va36_retired_positive_bundle_is_hidden_without_disabling_the_catalog() {
    let f = Fixture::new();
    let e = f.event("reviewed");
    let e = signed(4, e.kind, e.tags, &e.content, NOW);
    f.write(
        "registry/catalog/records.json",
        &serde_json::to_value(records(vec![e])).unwrap(),
    );
    let c = f.load();
    let (views, _) = curator::views(&c, None, NOW);
    assert!(!views.contains_key(&f.hash));
}
#[test]
fn va42_a_damaged_store_does_not_hide_bundled_evidence() {
    let f = Fixture::new();
    let mut c = f.load();
    let mut events = Vec::new();
    for pin in &c.entry("skycraft").unwrap().current().unwrap().artifacts {
        for label in ["reviewed", "rebuilt-and-matched"] {
            let mut e = f.event(label);
            e.tags[3][1] = pin.sha256.clone();
            e.tags[2][1] = c.pin_urls(&pin.sha256)[0].into();
            events.push(resign(&e));
        }
    }
    c.records = records(events);
    fs::write(f.data.join(curator::STORE), b"damaged").unwrap();
    assert_eq!(
        hub::record_outcomes(Some(&c), &f.data, "skycraft", NOW),
        (true, true)
    );
}
#[test]
fn va34_source_scan_all_core_files_and_both_manifests() {
    let core = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut dirs = vec![core.join("src")];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).unwrap();
                for needle in ["sign_schnorr", "Keypair", "SecretKey"] {
                    assert!(!text.contains(needle), "{}: {needle}", path.display());
                }
            }
        }
    }
    for path in [
        core.join("Cargo.toml"),
        core.join("../nosblox-cli/Cargo.toml"),
    ] {
        assert!(!fs::read_to_string(path).unwrap().contains("nostr"));
    }
}

#[test]
fn fix1_va34_each_resigned_envelope_bound_is_independent_and_total() {
    use secp256k1::{Secp256k1, XOnlyPublicKey, schnorr::Signature};
    let f = Fixture::new();
    let base = f.event("reviewed");
    let mut cases = Vec::new();
    cases.push(("no-tags", Vec::new(), String::new()));
    cases.push(("33-tags", vec![vec!["x".into()]; 33], String::new()));
    let mut empty = base.tags.clone();
    empty.push(vec![]);
    cases.push(("empty-tag", empty, String::new()));
    cases.push(("9-tag-members", vec![vec!["x".into(); 9]], String::new()));
    cases.push((
        "1025-byte-tag-string",
        vec![vec!["x".repeat(1025)]],
        String::new(),
    ));
    cases.push(("tag-control", vec![vec!["\u{0001}".into()]], String::new()));
    cases.push(("tag-bidi", vec![vec!["\u{202e}".into()]], String::new()));
    cases.push(("4097-byte-content", base.tags.clone(), "x".repeat(4097)));
    cases.push(("content-control", base.tags.clone(), "\u{0001}".into()));
    cases.push(("content-bidi", base.tags.clone(), "\u{202e}".into()));
    cases.push((
        "16384-byte-event",
        vec![vec!["x".repeat(64); 8]; 32],
        String::new(),
    ));
    let decode = |s: &str| {
        s.as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect::<Vec<_>>()
    };
    for (name, tags, content) in cases {
        let e = signed(1, 1985, tags, &content, NOW);
        assert_eq!(e.id, e.computed_id(), "{name}");
        Secp256k1::verification_only()
            .verify_schnorr(
                &Signature::from_slice(&decode(&e.sig)).unwrap(),
                &decode(&e.id),
                &XOnlyPublicKey::from_slice(&decode(&e.pubkey)).unwrap(),
            )
            .unwrap();
        // Run the policy path too: even an accidentally removed bound must not
        // turn an empty tag into an indexing panic.
        assert!(
            std::panic::catch_unwind(|| f.outcome(&e)).is_ok(),
            "policy panicked for {name}"
        );
        let err = e.verify().expect_err(name);
        assert!(err.message.contains("bounds or text"), "{name}: {err}");
    }
    signed(
        1,
        1985,
        vec![vec!["x".repeat(1024); 8]; 1],
        &"x".repeat(4096),
        NOW,
    )
    .verify()
    .unwrap();
}

#[test]
fn fix4_latest_review_is_selected_before_acceptance() {
    let f = Fixture::new();
    let old = f.event("reviewed");
    for cause in ["expired", "future", "profile"] {
        let mut newer = old.clone();
        newer.created_at += 1;
        match cause {
            "expired" => newer.tags.push(vec!["expiration".into(), NOW.to_string()]),
            "future" => newer.created_at = (NOW + 601) as u32,
            _ => newer.tags.push(vec!["extra".into(), "field".into()]),
        }
        let newer = resign(&newer);
        assert_eq!(f.outcome(&newer).reason.as_deref(), Some(cause));
        let c = f.load();
        fs::write(
            f.data.join(curator::STORE),
            serde_json::to_vec(&records(vec![old.clone(), newer])).unwrap(),
        )
        .unwrap();
        let (views, _) = curator::views(&c, Some(&f.data), NOW);
        assert!(
            views
                .get(&f.hash)
                .is_none_or(|r| r["reviews"].as_array().unwrap().is_empty()),
            "older review resurfaced after {cause}"
        );
    }
}
#[test]
fn fix5_bundled_revocation_reasons_reject_verdict_words() {
    let f = Fixture::new();
    // No catalog pin is involved: only the forbidden reason can reject this.
    let hash = util::sha256(b"unlisted synthetic output");
    let event = signed(
        1,
        1985,
        tags("revoked", &hash, &f.url),
        "This file is safe.",
        NOW,
    );
    assert_eq!(f.outcome(&event).outcome, "accepted");
    let mut c = f.load();
    c.records = records(vec![event.clone()]);
    assert_eq!(
        curator::validate_bundle(&c).unwrap_err().code,
        "INVALID_CATALOG"
    );
    f.write(
        "registry/catalog/records.json",
        &serde_json::to_value(records(vec![event])).unwrap(),
    );
    assert_eq!(
        hub::Catalog::load(&f.catalog).unwrap_err().code,
        "INVALID_CATALOG"
    );
}

#[test]
fn fix2_uppercase_hash_is_pinned_in_lowercase_and_rejected_as_profile() {
    let f = Fixture::new();
    let good = f.event("reviewed");
    let c = f.load();
    assert_eq!(c.pin_urls(&f.hash), vec![f.url.as_str()]);
    assert_eq!(f.outcome(&good).outcome, "accepted");
    let mut bad = good;
    bad.tags[3][1] = f.hash.to_uppercase();
    assert_ne!(bad.tags[3][1], f.hash);
    let bad = resign(&bad);
    bad.verify().unwrap();
    assert_eq!(f.outcome(&bad).reason.as_deref(), Some("profile"));
}
