use super::*;
use crate::signal::{IngameCandidate, IngameLook};
use nosblox_social::ProfileView;

const CODE: &str = "7K3M9PQRSTVWXYZ0ABCD";
const NPUB: &str = "npub1qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqzzzz";

fn contact(display: Option<&str>, name: Option<&str>, petname: Option<&str>) -> Contact {
    Contact {
        pubkey: "a".repeat(64),
        npub: NPUB.into(),
        petname: petname.map(Into::into),
        relay_hint: None,
        profile: Some(ProfileView {
            name: name.map(Into::into),
            display_name: display.map(Into::into),
            about: None,
            nip05: None,
        }),
        follows_me: true,
    }
}

#[test]
fn friend_names_follow_the_invites_page_then_fall_back_to_a_friend() {
    let codes = vec![CODE.to_string()];
    let named = |display: Option<&str>, name: Option<&str>, petname: Option<&str>| {
        friend_name(Some(&contact(display, name, petname)), &codes)
    };
    // The Invites page's order: display name, name, petname; never a key.
    assert_eq!(
        named(Some("Mac 24GB"), Some("mac"), Some("pet")),
        "Mac 24GB"
    );
    assert_eq!(named(Some(""), Some("mac"), Some("pet")), "mac");
    assert_eq!(named(None, None, Some("pet")), "pet");
    assert_eq!(named(None, None, None), FALLBACK_NAME);
    assert_eq!(friend_name(None, &codes), FALLBACK_NAME);
    for key in [
        "npub1qqqq...zzzz",
        NPUB,
        "NSEC1abc",
        "a friend 0123456789abcdef",
    ] {
        assert_eq!(named(Some(key), None, None), FALLBACK_NAME, "{key}");
    }
    // 32 printable ASCII characters fit; 33, control bytes, non-ASCII and blanks do not.
    let longest = format!("{}Lo", "Lo ".repeat(10));
    assert_eq!(longest.len(), 32);
    assert_eq!(named(Some(&longest), None, None), longest);
    assert_eq!(
        named(Some(&format!("{longest}o")), None, None),
        FALLBACK_NAME
    );
    assert_eq!(named(Some("tab\there"), None, None), FALLBACK_NAME);
    assert_eq!(named(Some("Zoë"), None, None), FALLBACK_NAME);
    assert_eq!(named(Some("   "), None, None), FALLBACK_NAME);
    // No name carries a join code: a stored one in any form, or anything shaped like one.
    assert_eq!(
        named(Some(&format!("hi {CODE}")), None, None),
        FALLBACK_NAME
    );
    assert_eq!(
        named(Some("7k3m9-pqrst-vwxyz-0abcd"), None, None),
        FALLBACK_NAME
    );
    assert_eq!(
        named(Some("ABCDEFGHJKMNPQRSTVWXYZ"), None, None),
        FALLBACK_NAME
    );
    assert!(looks_like_code("0123456789ABCDEFGHJK"));
    assert!(!looks_like_code("0123456789ABCDEFGHJ"));
    assert!(!looks_like_code("0123456789ILOU0123456789"));
}

fn candidate(id: char, stage: IngameStage, server: Option<&str>) -> IngameCandidate {
    IngameCandidate {
        invite_id: id.to_string().repeat(32),
        host: "b".repeat(64),
        host_npub: NPUB.into(),
        stage,
        server: server.map(Into::into),
    }
}

fn look(candidates: Vec<IngameCandidate>) -> IngameLook {
    IngameLook {
        names: candidates
            .iter()
            .map(|c| format!("friend {}", &c.invite_id[..1]))
            .collect(),
        candidates,
        codes: vec![CODE.to_string()],
        error: None,
    }
}

fn id(c: char) -> String {
    c.to_string().repeat(32)
}

fn states(offers: &[OfferOut]) -> Vec<(String, &'static str, Option<&'static str>)> {
    offers
        .iter()
        .map(|o| (o.id[..1].to_string(), o.state, o.error))
        .collect()
}

#[test]
fn offers_show_marks_skip_dismissed_and_follow_a_failure_with_hide_or_offer_again() {
    let failed_for = Duration::from_secs(12);
    let t0 = Instant::now();
    let later = t0 + failed_for;
    let found = look(vec![
        candidate('1', IngameStage::Joinable, Some("10.0.0.197:4567")),
        candidate('2', IngameStage::Pending, None),
        candidate('3', IngameStage::Accepted, None),
        candidate('4', IngameStage::Pending, None),
        candidate('5', IngameStage::Pending, None),
    ]);
    let mut book = Book::default();
    book.dismissed.insert(id('2'));
    book.marks.insert(
        id('3'),
        Mark::Joining {
            from: "friend 3".into(),
        },
    );
    book.marks.insert(
        id('4'),
        Mark::Failed {
            code: "HOST_UNREACHABLE",
            at: t0,
            from: "friend 4".into(),
        },
    );
    book.marks.insert(
        id('5'),
        Mark::Failed {
            code: "UPDATE_REQUIRED",
            at: t0,
            from: "friend 5".into(),
        },
    );
    // A Join whose invite went meanwhile still shows how it ends.
    book.marks.insert(
        id('6'),
        Mark::Failed {
            code: "REVOKED",
            at: t0,
            from: "friend 6".into(),
        },
    );
    let offers = select(&mut book, &found, t0, failed_for);
    assert_eq!(
        states(&offers),
        vec![
            ("1".into(), "offered", None),
            ("3".into(), "joining", None),
            ("4".into(), "failed", Some("HOST_UNREACHABLE")),
            ("5".into(), "failed", Some("UPDATE_REQUIRED")),
            ("6".into(), "failed", Some("REVOKED")),
        ]
    );
    assert_eq!(offers[0].from, "friend 1");
    assert_eq!(offers[0].server.as_deref(), Some("10.0.0.197:4567"));
    assert_eq!(offers[4].from, "friend 6");
    assert_eq!(offers[4].server, None);
    // After `failed_for`: a retryable code is offered again, a lasting one hides it.
    let offers = select(&mut book, &found, later, failed_for);
    assert_eq!(
        states(&offers),
        vec![
            ("1".into(), "offered", None),
            ("3".into(), "joining", None),
            ("4".into(), "offered", None),
        ]
    );
    assert!(book.hidden.contains(&id('5')) && book.hidden.contains(&id('6')));
    assert!(book.marks.keys().eq([id('3')].iter()));
}

#[test]
fn offers_are_capped_at_eight_and_never_carry_a_code_in_an_id() {
    let mut many: Vec<IngameCandidate> = "123456789A"
        .chars()
        .map(|c| candidate(c, IngameStage::Pending, None))
        .collect();
    let mut coded = candidate('x', IngameStage::Pending, None);
    coded.invite_id = format!("x{CODE}");
    many.insert(0, coded);
    let offers = select(
        &mut Book::default(),
        &look(many),
        Instant::now(),
        Duration::from_secs(12),
    );
    assert_eq!(offers.len(), 8);
    assert_eq!(offers[0].id, id('1'));
    assert!(offers.iter().all(|o| !o.id.contains(CODE)));
}

#[test]
fn the_request_and_report_are_the_cli_contract() {
    let json = |bytes: Vec<u8>| match ports::parse(String::from_utf8(bytes).unwrap()).unwrap() {
        InvokeBody::Json(value) => value,
        InvokeBody::Raw(_) => panic!("not JSON"),
    };
    let offer = OfferOut {
        id: id('1'),
        from: "friend".into(),
        state: "failed",
        error: Some("BUSY"),
        server: Some("10.0.0.197:4567".into()),
    };
    let sent = json(request(Some(&[offer]), 1_700_000_000_000));
    assert_eq!(
        sent,
        nosblox_diag::fields!({"schema": "nosblox-port-ingame/v1", "offers": [{
            "id": id('1'), "from": "friend", "state": "failed", "error": "BUSY",
            "server": "10.0.0.197:4567"}], "answersSince": 1_700_000_000_000u64})
    );
    assert!(json(request(None, 1))["offers"].is_null());

    let text = nosblox_diag::fields!({
        "package": "bo2rust", "sessionId": "s", "control": true, "written": false,
        "revision": 4, "offered": 1, "rejected": 1, "stale": 0,
        "connection": {"state": "remote", "server": "10.0.0.197:4567", "player": 1, "lastSeq": 2},
        "answers": [
            {"seq": 1, "invite": id('1'), "answer": "join"},
            {"seq": 2, "invite": id('2'), "answer": "dismiss"},
            {"seq": 3, "invite": id('3'), "answer": "wave"},
        ]
    })
    .to_string();
    assert_eq!(
        report(&text).unwrap(),
        Report {
            control: true,
            session: Some("s".into()),
            connection: Some("remote 10.0.0.197:4567".into()),
            answers: vec![
                AnswerIn {
                    invite: id('1'),
                    join: true
                },
                AnswerIn {
                    invite: id('2'),
                    join: false
                },
            ],
        }
    );
    assert!(!report(r#"{"control":false,"answers":[]}"#).unwrap().control);
    for bad in [
        "",
        "not json",
        "{}",
        r#"{"control":true}"#,
        r#"{"answers":[]}"#,
    ] {
        assert!(report(bad).unwrap_err().starts_with("CLI_JSON"), "{bad}");
    }
}
