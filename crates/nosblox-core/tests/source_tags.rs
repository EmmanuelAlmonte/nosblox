//! VA45: local source tags are observations, never verified signatures.
mod source_tag_support;
use nosblox_core::{
    catalog::Package,
    ports::runtime,
    reports,
    signature::{self, TagFormat, TagSignature},
};
use serde_json::{Value, json};
use source_tag_support::Fixture;
use std::fs;

fn fact(f: &Fixture, name: &str) -> signature::SourceSignatureFact {
    let mut fact = signature::commit_fact(&f.rev, None);
    let object = f.read(name).ok();
    signature::tag_fact(&mut fact, name, object.as_deref());
    assert!(fact.is_well_formed());
    fact
}

#[test]
fn va45_manifest_tag_names_are_closed_for_both_schemas() {
    let f = Fixture::new();
    for schema in [1, 2] {
        let mut v = f.manifest(Some("refs/tags/v1.0-test_1"));
        if schema == 2 {
            v["schema_version"] = 2.into();
            v["entry_kind"] = "source-port".into();
            v["title"] = "Fixture".into();
            v["summary"] = "Synthetic source port".into();
            v["licence_spdx"] = "MIT".into();
            v["platforms"] = json!(["windows", "macos"]);
        }
        Package::from_value(v.clone()).unwrap();
        v["port"]["runtime"]["tag"] = format!("refs/tags/{}", "a".repeat(245)).into();
        Package::from_value(v.clone()).unwrap();
        for name in [
            "v1",
            "refs/heads/v1",
            "refs/tags/",
            "refs/tags/a..b",
            "refs/tags/a b",
            "refs/tags/a\n",
            "refs/tags/a\0b",
            "refs/tags/a\u{7f}",
            "refs/tags/a^{commit}",
            "refs/tags/.hidden",
            "refs/tags/a.lock",
            "refs/tags/a//b",
            "refs/tags/a/",
            "refs/tags/UNRESOLVED",
        ] {
            v["port"]["runtime"]["tag"] = name.into();
            assert!(
                Package::from_value(v.clone()).is_err(),
                "{schema}: {name:?}"
            );
        }
        v["port"]["runtime"]["tag"] = format!("refs/tags/{}", "a".repeat(246)).into();
        assert_eq!(
            Package::from_value(v.clone()).unwrap_err().code,
            "INVALID_SOURCE_TAG"
        );
        v["port"]["runtime"]["tag"] = "refs/tags/v1".into();
        v["port"]["runtime"]["tag_unknown"] = true.into();
        assert!(Package::from_value(v.clone()).is_err());
        v["port"]["runtime"]
            .as_object_mut()
            .unwrap()
            .remove("tag_unknown");
        v["port"]["execution"] = "validate-only".into();
        assert_eq!(
            Package::from_value(v.clone()).unwrap_err().code,
            "INVALID_SOURCE_TAG"
        );
    }
    // No tag is invented for the shipped source pin.
    let shipped: Value =
        serde_json::from_str(include_str!("../../../manifests/bo2rust.json")).unwrap();
    assert!(shipped["port"]["runtime"].get("tag").is_none());
}

#[test]
fn va45_signed_annotated_tags_are_present_never_checked() {
    let f = Fixture::new();
    for (kind, expected) in [
        ("PGP SIGNATURE", TagFormat::Openpgp),
        ("SSH SIGNATURE", TagFormat::Ssh),
        ("SIGNED MESSAGE", TagFormat::X509),
        ("OTHER SIGNATURE", TagFormat::Other),
    ] {
        let armour = format!("-----BEGIN {kind}-----\nsynthetic\n-----END {kind}-----\n");
        let object = f.annotated("refs/tags/signed", &f.rev, &armour);
        assert_eq!(f.read("refs/tags/signed").unwrap(), object);
        let fact = fact(&f, "refs/tags/signed");
        assert_eq!(fact.tag, TagSignature::PresentNotChecked);
        assert_eq!(fact.tag_format, Some(expected));
        assert_eq!(serde_json::to_value(&fact).unwrap()["key"], "none-pinned");
        assert!(fact.lines()[1].contains("nosblox did not check it"));
    }
    // Nested tags peel to the pinned commit too.
    let inner = f.run(&["rev-parse", "refs/tags/signed"], None);
    f.annotated_type("refs/tags/nested", &inner, "tag", "");
    assert_eq!(fact(&f, "refs/tags/nested").tag, TagSignature::None);
}

#[test]
fn va45_unsigned_annotated_tags_have_no_signature() {
    let f = Fixture::new();
    f.annotated(
        "refs/tags/unsigned",
        &f.rev,
        "gpgsig in a message is not tag armour\n",
    );
    let fact = fact(&f, "refs/tags/unsigned");
    assert_eq!(fact.tag, TagSignature::None);
    assert_eq!(fact.tag_format, None);
    assert!(fact.lines()[1].contains("carries no signature"));
}

#[test]
fn va45_lightweight_tags_have_no_tag_signature() {
    let f = Fixture::new();
    f.run(&["update-ref", "refs/tags/light", &f.rev], None);
    assert!(f.read("refs/tags/light").unwrap().is_empty());
    assert_eq!(fact(&f, "refs/tags/light").tag, TagSignature::None);
}

#[test]
fn va45_a_tag_at_another_commit_is_refused() {
    let f = Fixture::new();
    f.annotated("refs/tags/wrong", &f.other, "");
    assert_eq!(
        f.read("refs/tags/wrong").unwrap_err().code,
        "TAG_REV_MISMATCH"
    );
    let package = f.package(Some("refs/tags/wrong"));
    assert_eq!(
        runtime::check_source_tag(&f.git, &f.repo, &package, &f.work)
            .unwrap_err()
            .code,
        "TAG_REV_MISMATCH"
    );
    f.run(&["update-ref", "refs/tags/wrong", &f.rev], None);
    runtime::check_source_tag(&f.git, &f.repo, &package, &f.work).unwrap();
    // A lightweight tag at another commit is refused too.
    f.run(&["update-ref", "refs/tags/wrong", &f.other], None);
    assert_eq!(
        f.read("refs/tags/wrong").unwrap_err().code,
        "TAG_REV_MISMATCH"
    );
}

#[test]
fn va45_missing_tags_are_not_read() {
    let f = Fixture::new();
    assert_eq!(
        f.read("refs/tags/missing").unwrap_err().code,
        "TAG_UNREADABLE"
    );
    let fact = fact(&f, "refs/tags/missing");
    assert_eq!(fact.tag, TagSignature::NotRead);
    assert_eq!(fact.tag_format, None);
    assert!(fact.lines()[1].contains("could not be read"));
}

#[test]
fn va45_stored_tag_facts_refuse_planted_claims_and_inconsistent_members() {
    let f = Fixture::new();
    f.annotated(
        "refs/tags/signed",
        &f.rev,
        "-----BEGIN SSH SIGNATURE-----\nx\n-----END SSH SIGNATURE-----\n",
    );
    let fact = fact(&f, "refs/tags/signed");
    reports::write_source_signature(&f.work, &fact).unwrap();
    assert_eq!(
        reports::read_source_signature(&f.work, &f.rev).unwrap(),
        Some(fact.clone())
    );
    let path = f.work.join(reports::SOURCE_SIGNATURE_FILE);
    for (key, value) in [
        ("tag", json!("verified")),
        ("tag", json!("checked")),
        ("tag", json!("none")),
        ("tag_name", Value::Null),
        ("tag_name", json!("refs/tags/a..b")),
        ("tag_name", json!("refs/tags/UNRESOLVED")),
        ("tag_format", Value::Null),
        ("tag_format", json!("verified")),
        ("key", json!("pinned")),
        ("tag_checked", json!(true)),
    ] {
        let mut planted = serde_json::to_value(&fact).unwrap();
        planted[key] = value;
        fs::write(&path, serde_json::to_vec(&planted).unwrap()).unwrap();
        assert!(
            reports::read_source_signature(&f.work, &f.rev).is_err(),
            "{planted}"
        );
    }
    let mut unnamed = signature::commit_fact(&f.rev, None);
    unnamed.tag_format = Some(TagFormat::Ssh);
    assert!(!unnamed.is_well_formed());
}
