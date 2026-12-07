//! Spec-derived S3 fixtures. No sockets, files, implicit time or game launch.

use nosblox_social::signal::{
    Compat, FlowError, HostedInvite, HostedInviteState, InstalledPackage, InviteBook, Join,
    MAX_INVITE_RESPONSE_TTL_SECS, MAX_INVITE_TTL_SECS, MAX_REVOKE_TTL_SECS, MAX_SESSION_TTL_SECS,
    PresenceState, ReceivedInvite, ReceivedInviteState, SessionDescriptor, SignalMessage,
    Transition, compat, new_id,
};
use nostr::key::{Keys, PublicKey, SecretKey};
use serde_json::json;
use std::collections::HashSet;
use std::fmt::Debug;

const NOW: u64 = 1_800_000_000;
const INVITE_ID: &str = "11111111111111111111111111111111";
const UNKNOWN_ID: &str = "22222222222222222222222222222222";
const HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_HASH: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn person(n: u8) -> PublicKey {
    Keys::new(SecretKey::from_hex(&format!("{n:064x}")).unwrap()).public_key()
}

fn descriptor() -> SessionDescriptor {
    SessionDescriptor {
        session_id: "dddddddddddddddddddddddddddddddd".into(),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: Some(HASH.into()),
        game_version: Some("1.7.104".into()),
        join: Join::Address {
            host: "192.168.1.20".into(),
            port: 25565,
        },
    }
}

fn hosted(state: HostedInviteState) -> HostedInvite {
    HostedInvite {
        invite_id: INVITE_ID.into(),
        invitee: person(2),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: Some(HASH.into()),
        created_at: NOW,
        expires_at: NOW + 100,
        state,
    }
}

fn received(state: ReceivedInviteState) -> ReceivedInvite {
    ReceivedInvite {
        invite_id: INVITE_ID.into(),
        host: person(1),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: Some(HASH.into()),
        note: Some("Play together?".into()),
        expires_at: NOW + 100,
        state,
    }
}

fn host_book(state: HostedInviteState) -> InviteBook {
    InviteBook {
        pending_revocations: vec![],
        hosted: vec![hosted(state)],
        received: vec![],
    }
}

fn guest_book(state: ReceivedInviteState) -> InviteBook {
    InviteBook {
        pending_revocations: vec![],
        hosted: vec![],
        received: vec![received(state)],
    }
}

fn joinable() -> ReceivedInviteState {
    ReceivedInviteState::Joinable {
        descriptor: descriptor(),
        session_expires_at: NOW + 200,
    }
}

/// Live Joined: the session ends at NOW + 200, as `joinable()`'s does.
fn joined() -> ReceivedInviteState {
    ReceivedInviteState::Joined {
        descriptor: descriptor(),
        session_expires_at: NOW + 200,
    }
}

/// Ended Joined: the session ended at NOW, the invite itself lasts until NOW + 100.
fn ended_joined() -> ReceivedInviteState {
    ReceivedInviteState::Joined {
        descriptor: descriptor(),
        session_expires_at: NOW,
    }
}

fn invite_message(id: &str) -> SignalMessage {
    SignalMessage::Invite {
        v: 1,
        id: "33333333333333333333333333333333".into(),
        sent_at: NOW,
        expires_at: NOW + 1000,
        invite_id: id.into(),
        package_id: "skycraft".into(),
        package_version: "0.1.2".into(),
        package_sha256: Some(HASH.into()),
        note: Some("Play together?".into()),
    }
}

fn response(id: &str, accept: bool) -> SignalMessage {
    SignalMessage::InviteResponse {
        v: 1,
        id: "44444444444444444444444444444444".into(),
        sent_at: NOW,
        expires_at: NOW + 1000,
        invite_id: id.into(),
        accept,
    }
}

fn session(id: &str, descriptor: SessionDescriptor) -> SignalMessage {
    SignalMessage::Session {
        v: 1,
        id: "55555555555555555555555555555555".into(),
        sent_at: NOW,
        expires_at: NOW + 1000,
        invite_id: id.into(),
        descriptor,
    }
}

fn revoke_message(id: &str) -> SignalMessage {
    SignalMessage::Revoke {
        v: 1,
        id: "66666666666666666666666666666666".into(),
        sent_at: NOW,
        expires_at: NOW + 1000,
        invite_id: id.into(),
        reason: Some("Session ended.".into()),
    }
}

fn create(book: &mut InviteBook, now: u64) -> Result<(SignalMessage, HostedInvite), FlowError> {
    book.create_invite(
        person(2),
        "skycraft".into(),
        "0.1.2".into(),
        Some(HASH.into()),
        Some("Play together?".into()),
        86400,
        now,
    )
}

fn refused<T: Debug>(
    book: &mut InviteBook,
    error: FlowError,
    operation: impl FnOnce(&mut InviteBook) -> Result<T, FlowError>,
) {
    let before = serde_json::to_string(book).unwrap();
    assert_eq!(operation(book).unwrap_err(), error);
    assert_eq!(serde_json::to_string(book).unwrap(), before);
}

fn invalid_descriptors() -> Vec<SessionDescriptor> {
    let mut id = descriptor();
    id.package_id = "another-package".into();
    let mut version = descriptor();
    version.package_version = "0.1.3".into();
    let mut hash = descriptor();
    hash.package_sha256 = Some(OTHER_HASH.into());
    let mut missing_hash = descriptor();
    missing_hash.package_sha256 = None;
    vec![id, version, hash, missing_hash]
}

#[test]
fn s3_1_happy_path_exchanges_typed_messages_between_two_books() {
    let mut host = InviteBook::default();
    let mut guest = InviteBook::default();
    let (invite, h) = create(&mut host, NOW).unwrap();
    assert_eq!(h.state, HostedInviteState::Invited);
    assert_eq!(h.invitee, person(2));
    assert_eq!(h.created_at, NOW);
    assert_eq!(h.expires_at, NOW + 86400);
    let transition = guest.apply_incoming(person(1), &invite, NOW).unwrap();
    let expected = ReceivedInvite {
        invite_id: h.invite_id.clone(),
        expires_at: NOW + 86400,
        ..received(ReceivedInviteState::Pending)
    };
    assert_eq!(transition, Transition::Received(expected.clone()));
    assert_eq!(guest.received, vec![expected]);

    let (accept, g) = guest.accept(&h.invite_id, NOW + 1).unwrap();
    assert_eq!(g.state, ReceivedInviteState::Accepted);
    assert_eq!(g.host, person(1));
    assert!(
        matches!(&accept, SignalMessage::InviteResponse { invite_id, accept: true, .. } if invite_id == &h.invite_id)
    );
    let accepted = host.apply_incoming(person(2), &accept, NOW + 1).unwrap();
    assert_eq!(
        accepted,
        Transition::Hosted(HostedInvite {
            state: HostedInviteState::Accepted,
            ..h.clone()
        })
    );

    let (session, sent) = host
        .send_session(&h.invite_id, descriptor(), NOW + 2)
        .unwrap();
    assert_eq!(sent.state, HostedInviteState::SessionSent);
    guest.apply_incoming(person(1), &session, NOW + 2).unwrap();
    let SignalMessage::Session {
        descriptor: sent_descriptor,
        ..
    } = &session
    else {
        panic!("Expected a session.");
    };
    assert_ne!(sent_descriptor.session_id, descriptor().session_id);
    let mut expected_descriptor = descriptor();
    expected_descriptor
        .session_id
        .clone_from(&sent_descriptor.session_id);
    assert_eq!(
        guest.received[0].state,
        ReceivedInviteState::Joinable {
            descriptor: expected_descriptor,
            session_expires_at: NOW + 2 + 43200,
        }
    );
    assert_eq!(guest.expire(NOW + 3), 0);
    assert_eq!(
        guest.mark_joined(&h.invite_id, NOW + 3).unwrap().state,
        ReceivedInviteState::Joined {
            descriptor: sent_descriptor.clone(),
            session_expires_at: NOW + 2 + 43200,
        }
    );
    for message in [invite, accept, session] {
        message.validate().unwrap();
    }
}

#[test]
fn s3_2_host_cannot_send_session_before_invitee_accepts_or_after_other_states() {
    for state in [
        HostedInviteState::Invited,
        HostedInviteState::SessionSent,
        HostedInviteState::Declined,
        HostedInviteState::Revoked,
        HostedInviteState::Expired,
    ] {
        let error = if state == HostedInviteState::Expired {
            FlowError::Expired
        } else {
            FlowError::NotAllowed
        };
        refused(&mut host_book(state), error, |book| {
            book.send_session(INVITE_ID, descriptor(), NOW)
        });
    }
    refused(&mut InviteBook::default(), FlowError::NotFound, |book| {
        book.send_session(UNKNOWN_ID, descriptor(), NOW)
    });
}

#[test]
fn s3_2_only_the_invitee_can_respond_to_the_hosted_invite() {
    for accept in [true, false] {
        refused(
            &mut host_book(HostedInviteState::Invited),
            FlowError::NotAllowed,
            |book| book.apply_incoming(person(3), &response(INVITE_ID, accept), NOW),
        );
        refused(
            &mut host_book(HostedInviteState::Invited),
            FlowError::NotAllowed,
            |book| book.apply_incoming(person(2), &response(UNKNOWN_ID, accept), NOW),
        );
    }
}

#[test]
fn invite_response_is_refused_in_every_state_other_than_invited() {
    for state in [
        HostedInviteState::Accepted,
        HostedInviteState::SessionSent,
        HostedInviteState::Declined,
        HostedInviteState::Revoked,
        HostedInviteState::Expired,
    ] {
        for accept in [true, false] {
            let error = if state == HostedInviteState::Expired {
                FlowError::Expired
            } else {
                FlowError::NotAllowed
            };
            refused(&mut host_book(state), error, |book| {
                book.apply_incoming(person(2), &response(INVITE_ID, accept), NOW)
            });
        }
    }
}

#[test]
fn host_session_requires_the_invited_package_version_and_optional_hash() {
    for descriptor in invalid_descriptors() {
        refused(
            &mut host_book(HostedInviteState::Accepted),
            FlowError::PackageMismatch,
            |book| book.send_session(INVITE_ID, descriptor, NOW),
        );
    }
}

#[test]
fn an_invite_without_a_hash_allows_a_session_with_or_without_a_hash() {
    for hash in [None, Some(HASH.into())] {
        let mut host = host_book(HostedInviteState::Accepted);
        host.hosted[0].package_sha256 = None;
        let mut descriptor = descriptor();
        descriptor.package_sha256 = hash;
        let (message, _) = host.send_session(INVITE_ID, descriptor, NOW).unwrap();
        let mut guest = guest_book(ReceivedInviteState::Accepted);
        guest.received[0].package_sha256 = None;
        guest.apply_incoming(person(1), &message, NOW).unwrap();
        assert!(matches!(
            guest.received[0].state,
            ReceivedInviteState::Joinable { .. }
        ));
    }
}

#[test]
fn s3_2_session_before_our_own_acceptance_is_refused() {
    refused(
        &mut guest_book(ReceivedInviteState::Pending),
        FlowError::NotAllowed,
        |book| book.apply_incoming(person(1), &session(INVITE_ID, descriptor()), NOW),
    );
}

#[test]
fn s3_2_session_from_a_third_party_is_refused_even_after_acceptance() {
    refused(
        &mut guest_book(ReceivedInviteState::Accepted),
        FlowError::NotAllowed,
        |book| book.apply_incoming(person(3), &session(INVITE_ID, descriptor()), NOW),
    );
}

#[test]
fn session_for_an_unknown_invite_is_refused() {
    refused(
        &mut guest_book(ReceivedInviteState::Accepted),
        FlowError::NotAllowed,
        |book| book.apply_incoming(person(1), &session(UNKNOWN_ID, descriptor()), NOW),
    );
}

#[test]
fn received_session_requires_the_invited_package_version_and_optional_hash() {
    for descriptor in invalid_descriptors() {
        refused(
            &mut guest_book(ReceivedInviteState::Accepted),
            FlowError::PackageMismatch,
            |book| book.apply_incoming(person(1), &session(INVITE_ID, descriptor), NOW),
        );
    }
}

#[test]
fn session_is_refused_in_every_other_guest_state_including_a_second_session() {
    for state in [
        ReceivedInviteState::Pending,
        joinable(),
        joined(),
        ReceivedInviteState::Declined,
        ReceivedInviteState::Revoked,
        ReceivedInviteState::Expired,
    ] {
        let error = if state == ReceivedInviteState::Expired {
            FlowError::Expired
        } else {
            FlowError::NotAllowed
        };
        refused(&mut guest_book(state), error, |book| {
            book.apply_incoming(person(1), &session(INVITE_ID, descriptor()), NOW)
        });
    }
}

#[test]
fn accept_is_allowed_only_from_pending() {
    for state in [
        ReceivedInviteState::Accepted,
        joinable(),
        joined(),
        ReceivedInviteState::Declined,
        ReceivedInviteState::Revoked,
        ReceivedInviteState::Expired,
    ] {
        let error = if state == ReceivedInviteState::Expired {
            FlowError::Expired
        } else {
            FlowError::NotAllowed
        };
        refused(&mut guest_book(state), error, |book| {
            book.accept(INVITE_ID, NOW)
        });
    }
    refused(&mut InviteBook::default(), FlowError::NotFound, |book| {
        book.accept(UNKNOWN_ID, NOW)
    });
}

#[test]
fn decline_is_allowed_only_from_pending() {
    for state in [
        ReceivedInviteState::Accepted,
        joinable(),
        joined(),
        ReceivedInviteState::Declined,
        ReceivedInviteState::Revoked,
        ReceivedInviteState::Expired,
    ] {
        let error = if state == ReceivedInviteState::Expired {
            FlowError::Expired
        } else {
            FlowError::NotAllowed
        };
        refused(&mut guest_book(state), error, |book| {
            book.decline(INVITE_ID, NOW)
        });
    }
    refused(&mut InviteBook::default(), FlowError::NotFound, |book| {
        book.decline(UNKNOWN_ID, NOW)
    });
}

#[test]
fn decline_builds_a_negative_response_and_the_host_becomes_declined() {
    let mut guest = guest_book(ReceivedInviteState::Pending);
    let mut host = host_book(HostedInviteState::Invited);
    let (message, entry) = guest.decline(INVITE_ID, NOW).unwrap();
    assert_eq!(entry.state, ReceivedInviteState::Declined);
    assert!(
        matches!(&message, SignalMessage::InviteResponse { accept: false, invite_id, .. } if invite_id == INVITE_ID)
    );
    host.apply_incoming(person(2), &message, NOW).unwrap();
    assert_eq!(host.hosted[0].state, HostedInviteState::Declined);
}

#[test]
fn host_can_revoke_from_every_nonterminal_state() {
    for state in [
        HostedInviteState::Invited,
        HostedInviteState::Accepted,
        HostedInviteState::SessionSent,
    ] {
        let mut book = host_book(state);
        let (message, entry) = book.revoke(INVITE_ID, Some("Ended.".into()), NOW).unwrap();
        assert_eq!(entry.state, HostedInviteState::Revoked);
        assert_eq!(book.hosted[0].state, HostedInviteState::Revoked);
        assert!(
            matches!(message, SignalMessage::Revoke { invite_id, reason: Some(reason), .. } if invite_id == INVITE_ID && reason == "Ended.")
        );
    }
}

#[test]
fn host_cannot_revoke_a_terminal_or_unknown_invite() {
    for state in [
        HostedInviteState::Declined,
        HostedInviteState::Revoked,
        HostedInviteState::Expired,
    ] {
        let error = if state == HostedInviteState::Expired {
            FlowError::Expired
        } else {
            FlowError::NotAllowed
        };
        refused(&mut host_book(state), error, |book| {
            book.revoke(INVITE_ID, None, NOW)
        });
    }
    refused(&mut InviteBook::default(), FlowError::NotFound, |book| {
        book.revoke(UNKNOWN_ID, None, NOW)
    });
}

#[test]
fn guest_receives_host_revocation_from_every_nonterminal_state() {
    for state in [
        ReceivedInviteState::Pending,
        ReceivedInviteState::Accepted,
        joinable(),
    ] {
        let mut guest = guest_book(state);
        let result = guest
            .apply_incoming(person(1), &revoke_message(INVITE_ID), NOW)
            .unwrap();
        assert_eq!(
            result,
            Transition::Received(received(ReceivedInviteState::Revoked))
        );
        assert_eq!(guest.received[0].state, ReceivedInviteState::Revoked);
    }
}

#[test]
fn guest_records_unknown_revocations_without_changing_another_hosts_invite() {
    for state in [
        ReceivedInviteState::Pending,
        ReceivedInviteState::Accepted,
        joinable(),
    ] {
        let mut guest = guest_book(state);
        let received = guest.received.clone();
        for (host, id) in [(person(3), INVITE_ID), (person(1), UNKNOWN_ID)] {
            assert!(matches!(
                guest
                    .apply_incoming(host, &revoke_message(id), NOW)
                    .unwrap(),
                Transition::PendingRevocation(_)
            ));
        }
        assert_eq!(guest.received, received);
        assert_eq!(guest.pending_revocations.len(), 2);
    }
}

#[test]
fn revocation_before_invite_survives_serde_and_is_bound_to_its_host() {
    let mut guest = InviteBook::default();
    guest
        .apply_incoming(person(3), &revoke_message(INVITE_ID), NOW)
        .unwrap();
    let pending = &guest.pending_revocations[0];
    assert_eq!(pending.host, person(3));
    assert_eq!(pending.invite_id, INVITE_ID);
    assert_eq!(pending.keep_until, NOW + 86400);
    let encoded = serde_json::to_value(&guest).unwrap();
    assert_eq!(encoded["pendingRevocations"][0]["keepUntil"], NOW + 86400);
    guest = serde_json::from_value(encoded).unwrap();
    guest
        .apply_incoming(person(1), &invite_message(INVITE_ID), NOW + 1)
        .unwrap();
    assert_eq!(guest.received[0].state, ReceivedInviteState::Pending);
    assert_eq!(guest.pending_revocations.len(), 1);
    let transition = guest
        .apply_incoming(person(3), &invite_message(INVITE_ID), NOW + 1)
        .unwrap();
    assert!(matches!(
        transition,
        Transition::Received(ReceivedInvite {
            state: ReceivedInviteState::Revoked,
            ..
        })
    ));
    assert_eq!(guest.received[1].state, ReceivedInviteState::Revoked);
    assert!(guest.pending_revocations.is_empty());
}

#[test]
fn pending_revocation_expires_at_the_maximum_invite_ttl_not_the_revoke_ttl() {
    let mut guest = InviteBook::default();
    guest
        .apply_incoming(person(1), &revoke_message(INVITE_ID), NOW)
        .unwrap();
    // The fixture revoke itself expires at NOW + 1000.
    assert_eq!(guest.expire(NOW + 1000), 0);
    assert_eq!(guest.expire(NOW + 86399), 0);
    assert_eq!(guest.expire(NOW + 86400), 1);
    assert!(guest.pending_revocations.is_empty());
    let mut invite = invite_message(INVITE_ID);
    if let SignalMessage::Invite {
        sent_at,
        expires_at,
        ..
    } = &mut invite
    {
        *sent_at = NOW + 86400;
        *expires_at = NOW + 86401;
    }
    guest
        .apply_incoming(person(1), &invite, NOW + 86400)
        .unwrap();
    assert_eq!(guest.received[0].state, ReceivedInviteState::Pending);
}

#[test]
fn pending_revocation_capacity_never_evicts_and_duplicate_is_idempotent() {
    let mut guest = InviteBook::default();
    for id in 0..200 {
        guest
            .apply_incoming(person(1), &revoke_message(&format!("{id:032x}")), NOW)
            .unwrap();
    }
    assert_eq!(guest.pending_revocations.len(), 200);
    let before = guest.clone();
    assert_eq!(
        guest
            .apply_incoming(person(1), &revoke_message(&format!("{:032x}", 0)), NOW)
            .unwrap(),
        Transition::Noop
    );
    assert_eq!(guest, before);
    refused(&mut guest, FlowError::TooMany, |book| {
        book.apply_incoming(person(1), &revoke_message(INVITE_ID), NOW)
    });
    assert_eq!(guest.expire(NOW + 86400), 200);
    guest
        .apply_incoming(person(1), &revoke_message(INVITE_ID), NOW)
        .unwrap();
    assert_eq!(guest.pending_revocations.len(), 1);
}

#[test]
fn lapsed_pending_revocations_free_capacity_without_waiting_for_expire() {
    let mut guest = InviteBook::default();
    for id in 0..200 {
        guest
            .apply_incoming(person(1), &revoke_message(&format!("{id:032x}")), NOW)
            .unwrap();
    }
    let keep_until = guest.pending_revocations[0].keep_until;
    // expire() has not run; the lapsed slots are reclaimed by the insertion itself.
    let mut fresh = revoke_message(INVITE_ID);
    if let SignalMessage::Revoke {
        sent_at,
        expires_at,
        ..
    } = &mut fresh
    {
        *sent_at = keep_until;
        *expires_at = keep_until + 60;
    }
    assert!(matches!(
        guest.apply_incoming(person(2), &fresh, keep_until).unwrap(),
        Transition::PendingRevocation(_)
    ));
    assert_eq!(guest.pending_revocations.len(), 1);
    assert_eq!(guest.pending_revocations[0].host, person(2));
}

#[test]
fn pending_revocation_deadline_overflow_is_refused_without_mutation() {
    let mut revoke = revoke_message(INVITE_ID);
    if let SignalMessage::Revoke {
        sent_at,
        expires_at,
        ..
    } = &mut revoke
    {
        *sent_at = u64::MAX - 1;
        *expires_at = u64::MAX;
    }
    refused(&mut InviteBook::default(), FlowError::Invalid, |book| {
        book.apply_incoming(person(1), &revoke, u64::MAX - 1)
    });
}

#[test]
fn guest_refuses_revocation_of_terminal_states() {
    for state in [
        ended_joined(),
        ReceivedInviteState::Declined,
        ReceivedInviteState::Revoked,
        ReceivedInviteState::Expired,
    ] {
        let error = if state == ReceivedInviteState::Expired {
            FlowError::Expired
        } else {
            FlowError::NotAllowed
        };
        refused(&mut guest_book(state), error, |book| {
            book.apply_incoming(person(1), &revoke_message(INVITE_ID), NOW)
        });
    }
}

#[test]
fn s3_3_revocation_discards_join_details_and_prevents_joining_or_another_session() {
    let mut host = host_book(HostedInviteState::SessionSent);
    let mut guest = guest_book(joinable());
    let (message, _) = host.revoke(INVITE_ID, None, NOW).unwrap();
    guest.apply_incoming(person(1), &message, NOW).unwrap();
    assert_eq!(guest.received[0].state, ReceivedInviteState::Revoked);
    assert!(
        !serde_json::to_string(&guest)
            .unwrap()
            .contains("192.168.1.20")
    );
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.mark_joined(INVITE_ID, NOW)
    });
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.apply_incoming(person(1), &session(INVITE_ID, descriptor()), NOW)
    });
}

#[test]
fn mark_joined_is_local_and_allowed_only_from_joinable_or_live_joined() {
    let mut guest = guest_book(joinable());
    assert_eq!(guest.mark_joined(INVITE_ID, NOW).unwrap().state, joined());
    let mut guest = guest_book(joined());
    let before = guest.clone();
    assert_eq!(guest.mark_joined(INVITE_ID, NOW).unwrap().state, joined());
    assert_eq!(guest, before);
    for state in [
        ReceivedInviteState::Pending,
        ReceivedInviteState::Accepted,
        ended_joined(),
        ReceivedInviteState::Declined,
        ReceivedInviteState::Revoked,
        ReceivedInviteState::Expired,
    ] {
        let error = if state == ReceivedInviteState::Expired {
            FlowError::Expired
        } else {
            FlowError::NotAllowed
        };
        refused(&mut guest_book(state), error, |book| {
            book.mark_joined(INVITE_ID, NOW)
        });
    }
    refused(&mut InviteBook::default(), FlowError::NotFound, |book| {
        book.mark_joined(UNKNOWN_ID, NOW)
    });
}

#[test]
fn expired_invites_refuse_local_and_incoming_actions_without_changing_state() {
    let now = NOW + 100;
    for state in [
        HostedInviteState::Invited,
        HostedInviteState::Accepted,
        HostedInviteState::SessionSent,
    ] {
        let mut host = host_book(state);
        refused(&mut host, FlowError::Expired, |book| {
            book.send_session(INVITE_ID, descriptor(), now)
        });
        refused(&mut host, FlowError::Expired, |book| {
            book.revoke(INVITE_ID, None, now)
        });
        for accept in [true, false] {
            refused(&mut host, FlowError::Expired, |book| {
                book.apply_incoming(person(2), &response(INVITE_ID, accept), now)
            });
        }
    }
    for state in [ReceivedInviteState::Pending, ReceivedInviteState::Accepted] {
        let mut guest = guest_book(state);
        refused(&mut guest, FlowError::Expired, |book| {
            book.accept(INVITE_ID, now)
        });
        refused(&mut guest, FlowError::Expired, |book| {
            book.decline(INVITE_ID, now)
        });
        for message in [
            invite_message(INVITE_ID),
            session(INVITE_ID, descriptor()),
            revoke_message(INVITE_ID),
        ] {
            refused(&mut guest, FlowError::Expired, |book| {
                book.apply_incoming(person(1), &message, now)
            });
        }
    }
}

#[test]
fn expire_counts_only_nonterminal_entries_at_the_exact_deadline() {
    let mut book = InviteBook::default();
    for (n, state) in [
        HostedInviteState::Invited,
        HostedInviteState::Accepted,
        HostedInviteState::SessionSent,
        HostedInviteState::Declined,
        HostedInviteState::Revoked,
        HostedInviteState::Expired,
    ]
    .into_iter()
    .enumerate()
    {
        let mut entry = hosted(state);
        entry.invite_id = format!("{n:032x}");
        book.hosted.push(entry);
    }
    for (n, state) in [
        ReceivedInviteState::Pending,
        ReceivedInviteState::Accepted,
        joinable(),
        ended_joined(),
        ReceivedInviteState::Declined,
        ReceivedInviteState::Revoked,
        ReceivedInviteState::Expired,
    ]
    .into_iter()
    .enumerate()
    {
        let mut entry = received(state);
        entry.invite_id = format!("{n:032x}");
        book.received.push(entry);
    }
    let original = book.clone();
    assert_eq!(book.expire(NOW + 99), 0);
    assert_eq!(book, original);
    assert_eq!(book.expire(NOW + 100), 5);
    assert!(
        book.hosted
            .iter()
            .take(3)
            .all(|e| e.state == HostedInviteState::Expired)
    );
    assert!(
        book.received
            .iter()
            .take(2)
            .all(|e| e.state == ReceivedInviteState::Expired)
    );
    assert_eq!(book.received[2].state, joinable());
    assert_eq!(book.received[3].state, ended_joined());
    assert_eq!(book.hosted[3].state, HostedInviteState::Declined);
    assert_eq!(book.hosted[4].state, HostedInviteState::Revoked);
    assert_eq!(book.received[4].state, ReceivedInviteState::Declined);
    assert_eq!(book.received[5].state, ReceivedInviteState::Revoked);
    assert_eq!(book.expire(NOW + 100), 0);
    assert_eq!(book.expire(NOW + 200), 1);
    assert_eq!(book.expire(u64::MAX), 0);
}

#[test]
fn s3_3_session_expiry_discards_join_details_and_makes_the_invite_unjoinable() {
    let mut guest = guest_book(joinable());
    assert_eq!(guest.expire(NOW + 199), 0);
    assert_eq!(guest.expire(NOW + 200), 1);
    assert_eq!(guest.received[0].state, ReceivedInviteState::Expired);
    assert!(
        !serde_json::to_string(&guest)
            .unwrap()
            .contains("192.168.1.20")
    );
    refused(&mut guest, FlowError::Expired, |book| {
        book.mark_joined(INVITE_ID, NOW + 200)
    });
    for message in [
        invite_message(INVITE_ID),
        session(INVITE_ID, descriptor()),
        revoke_message(INVITE_ID),
    ] {
        refused(&mut guest, FlowError::Expired, |book| {
            book.apply_incoming(person(1), &message, NOW + 200)
        });
    }
}

#[test]
fn joinable_uses_session_deadline_even_when_the_invite_deadline_is_earlier() {
    let mut guest = guest_book(joinable());
    assert_eq!(guest.expire(NOW + 100), 0);
    guest
        .apply_incoming(person(1), &revoke_message(INVITE_ID), NOW + 150)
        .unwrap();
    assert_eq!(guest.received[0].state, ReceivedInviteState::Revoked);
}

#[test]
fn joinable_expires_at_session_deadline_even_when_the_invite_is_still_fresh() {
    let mut guest = guest_book(ReceivedInviteState::Joinable {
        descriptor: descriptor(),
        session_expires_at: NOW + 10,
    });
    refused(&mut guest, FlowError::Expired, |book| {
        book.apply_incoming(person(1), &revoke_message(INVITE_ID), NOW + 10)
    });
    assert_eq!(guest.expire(NOW + 10), 1);
    assert_eq!(guest.received[0].state, ReceivedInviteState::Expired);
}

#[test]
fn mark_joined_refuses_session_expiry_without_an_expire_call_and_preserves_state() {
    let mut guest = guest_book(joinable());
    refused(&mut guest, FlowError::Expired, |book| {
        book.mark_joined(INVITE_ID, NOW + 200)
    });
    assert_eq!(guest.received[0].state, joinable());
    assert_eq!(
        guest.mark_joined(INVITE_ID, NOW + 199).unwrap().state,
        joined()
    );
}

#[test]
fn mark_joined_uses_session_expiry_instead_of_the_earlier_invite_deadline() {
    let mut guest = guest_book(joinable());
    assert_eq!(
        guest.mark_joined(INVITE_ID, NOW + 150).unwrap().state,
        joined()
    );
}

#[test]
fn duplicate_invite_from_same_host_is_a_noop_and_cannot_reset_consent_or_extend_expiry() {
    for state in [
        ReceivedInviteState::Pending,
        ReceivedInviteState::Accepted,
        joinable(),
        joined(),
        ReceivedInviteState::Declined,
        ReceivedInviteState::Revoked,
    ] {
        let mut guest = guest_book(state);
        let before = serde_json::to_string(&guest).unwrap();
        let mut duplicate = invite_message(INVITE_ID);
        if let SignalMessage::Invite {
            package_version, ..
        } = &mut duplicate
        {
            *package_version = "9.9.9".into();
        }
        assert_eq!(
            guest.apply_incoming(person(1), &duplicate, NOW),
            Ok(Transition::Noop)
        );
        assert_eq!(serde_json::to_string(&guest).unwrap(), before);
    }
}

#[test]
fn received_invites_are_keyed_by_host_and_id_and_incoming_actions_use_both() {
    let mut guest = InviteBook::default();
    guest
        .apply_incoming(person(1), &invite_message(INVITE_ID), NOW)
        .unwrap();
    guest
        .apply_incoming(person(3), &invite_message(INVITE_ID), NOW)
        .unwrap();
    assert_eq!(guest.received.len(), 2);
    assert_eq!(guest.received[0].host, person(1));
    assert_eq!(guest.received[1].host, person(3));
    guest.received[0].state = ReceivedInviteState::Accepted;
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.apply_incoming(person(3), &session(INVITE_ID, descriptor()), NOW)
    });
    guest
        .apply_incoming(person(1), &session(INVITE_ID, descriptor()), NOW)
        .unwrap();
    assert!(matches!(
        guest.received[0].state,
        ReceivedInviteState::Joinable { .. }
    ));
    assert_eq!(guest.received[1].state, ReceivedInviteState::Pending);
    guest
        .apply_incoming(person(3), &revoke_message(INVITE_ID), NOW)
        .unwrap();
    assert!(matches!(
        guest.received[0].state,
        ReceivedInviteState::Joinable { .. }
    ));
    assert_eq!(guest.received[1].state, ReceivedInviteState::Revoked);
    assert_eq!(
        serde_json::from_str::<InviteBook>(&serde_json::to_string(&guest).unwrap()).unwrap(),
        guest
    );
}

#[test]
fn local_operations_refuse_an_id_shared_by_multiple_hosts_instead_of_choosing_a_host() {
    let mut guest = guest_book(ReceivedInviteState::Pending);
    let mut other = received(joinable());
    other.host = person(3);
    guest.received.push(other);
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.accept(INVITE_ID, NOW)
    });
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.decline(INVITE_ID, NOW)
    });
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.mark_joined(INVITE_ID, NOW)
    });
}

#[test]
fn presence_is_not_a_flow_message() {
    let message = SignalMessage::Presence {
        v: 1,
        id: "77777777777777777777777777777777".into(),
        sent_at: NOW,
        expires_at: NOW + 600,
        state: PresenceState::Online,
        package_id: None,
        package_title: None,
    };
    refused(
        &mut InviteBook::default(),
        FlowError::NotFlowMessage,
        |book| book.apply_incoming(person(1), &message, NOW),
    );
}

#[test]
fn malformed_incoming_messages_are_revalidated_before_any_transition() {
    let mut invalid_invite = invite_message(UNKNOWN_ID);
    if let SignalMessage::Invite { note, .. } = &mut invalid_invite {
        *note = Some("a".repeat(141));
    }
    let mut invalid_response = response(INVITE_ID, true);
    if let SignalMessage::InviteResponse { id, .. } = &mut invalid_response {
        *id = "bad".into();
    }
    let mut invalid_descriptor = descriptor();
    invalid_descriptor.join = Join::Address {
        host: "localhost".into(),
        port: 0,
    };
    let invalid_session = session(INVITE_ID, invalid_descriptor);
    let mut invalid_revoke = revoke_message(INVITE_ID);
    if let SignalMessage::Revoke { expires_at, .. } = &mut invalid_revoke {
        *expires_at = NOW + 86401;
    }
    let mut book = InviteBook {
        pending_revocations: vec![],
        hosted: vec![hosted(HostedInviteState::Invited)],
        received: vec![received(ReceivedInviteState::Accepted)],
    };
    for (sender, message) in [
        (person(1), invalid_invite),
        (person(2), invalid_response),
        (person(1), invalid_session),
        (person(1), invalid_revoke),
    ] {
        refused(&mut book, FlowError::Invalid, |book| {
            book.apply_incoming(sender, &message, NOW)
        });
    }
}

#[test]
fn expired_incoming_messages_never_change_fresh_invites() {
    let mut book = InviteBook {
        pending_revocations: vec![],
        hosted: vec![hosted(HostedInviteState::Invited)],
        received: vec![received(ReceivedInviteState::Accepted)],
    };
    for (sender, mut message) in [
        (person(1), invite_message(UNKNOWN_ID)),
        (person(2), response(INVITE_ID, true)),
        (person(1), session(INVITE_ID, descriptor())),
        (person(1), revoke_message(INVITE_ID)),
    ] {
        match &mut message {
            SignalMessage::Invite {
                sent_at,
                expires_at,
                ..
            }
            | SignalMessage::InviteResponse {
                sent_at,
                expires_at,
                ..
            }
            | SignalMessage::Session {
                sent_at,
                expires_at,
                ..
            }
            | SignalMessage::Revoke {
                sent_at,
                expires_at,
                ..
            } => {
                *sent_at = NOW - 1;
                *expires_at = NOW;
            }
            _ => unreachable!(),
        }
        refused(&mut book, FlowError::Expired, |book| {
            book.apply_incoming(sender, &message, NOW)
        });
    }
}

fn full_host_book() -> InviteBook {
    InviteBook {
        pending_revocations: vec![],
        hosted: (0..200)
            .map(|n| HostedInvite {
                invite_id: format!("{n:032x}"),
                ..hosted(HostedInviteState::Invited)
            })
            .collect(),
        received: vec![],
    }
}

fn full_guest_book() -> InviteBook {
    InviteBook {
        pending_revocations: vec![],
        hosted: vec![],
        received: (0..200)
            .map(|n| ReceivedInvite {
                invite_id: format!("{n:032x}"),
                ..received(ReceivedInviteState::Pending)
            })
            .collect(),
    }
}

#[test]
fn capacity_is_200_per_side_and_refuses_new_entries_when_all_are_active() {
    let mut host = full_host_book();
    refused(&mut host, FlowError::TooMany, |book| create(book, NOW));
    host.apply_incoming(person(1), &invite_message(INVITE_ID), NOW)
        .unwrap();
    assert_eq!(host.hosted.len(), 200);
    assert_eq!(host.received.len(), 1);
    let mut guest = full_guest_book();
    refused(&mut guest, FlowError::TooMany, |book| {
        book.apply_incoming(person(1), &invite_message(INVITE_ID), NOW)
    });
    create(&mut guest, NOW).unwrap();
    assert_eq!(guest.received.len(), 200);
    assert_eq!(guest.hosted.len(), 1);
    let before = serde_json::to_string(&guest).unwrap();
    assert_eq!(
        guest.apply_incoming(person(1), &invite_message(&format!("{:032x}", 1)), NOW),
        Ok(Transition::Noop)
    );
    assert_eq!(serde_json::to_string(&guest).unwrap(), before);
}

#[test]
fn full_hosted_list_reclaims_terminal_entries_before_refusing() {
    for state in [
        HostedInviteState::Declined,
        HostedInviteState::Revoked,
        HostedInviteState::Expired,
    ] {
        let mut host = full_host_book();
        let removed = host.hosted[50].invite_id.clone();
        host.hosted[50].state = state;
        let (message, _) = create(&mut host, NOW).unwrap();
        message.validate().unwrap();
        assert_eq!(host.hosted.len(), 200);
        assert!(!host.hosted.iter().any(|entry| entry.invite_id == removed));
        assert_eq!(host.hosted[0].invite_id, format!("{:032x}", 0));
        assert_eq!(host.hosted[198].invite_id, format!("{:032x}", 199));
    }
}

#[test]
fn full_hosted_list_reclaims_expired_entries_without_requiring_expire_first() {
    let mut host = full_host_book();
    host.hosted[100].expires_at = NOW;
    create(&mut host, NOW).unwrap();
    assert_eq!(host.hosted.len(), 200);
    assert!(
        !host
            .hosted
            .iter()
            .any(|entry| entry.invite_id == format!("{:032x}", 100))
    );
}

#[test]
fn full_received_list_reclaims_terminal_entries() {
    for state in [
        ReceivedInviteState::Declined,
        ReceivedInviteState::Revoked,
        ReceivedInviteState::Expired,
        ended_joined(),
    ] {
        let mut guest = full_guest_book();
        guest.received[100].state = state;
        guest
            .apply_incoming(person(1), &invite_message(INVITE_ID), NOW)
            .unwrap();
        assert_eq!(guest.received.len(), 200);
        assert!(
            !guest
                .received
                .iter()
                .any(|entry| entry.invite_id == format!("{:032x}", 100))
        );
    }
}

#[test]
fn full_received_list_reclaims_invite_or_session_expiry_without_expiring_other_entries() {
    for state in [
        ReceivedInviteState::Pending,
        ReceivedInviteState::Joinable {
            descriptor: descriptor(),
            session_expires_at: NOW,
        },
    ] {
        let mut guest = full_guest_book();
        guest.received[100].state = state;
        guest.received[100].expires_at = NOW;
        guest
            .apply_incoming(person(1), &invite_message(INVITE_ID), NOW)
            .unwrap();
        assert_eq!(guest.received.len(), 200);
        assert!(
            !guest
                .received
                .iter()
                .any(|entry| entry.invite_id == format!("{:032x}", 100))
        );
        assert_eq!(guest.received[0].state, ReceivedInviteState::Pending);
    }
}

#[test]
fn capacity_eviction_never_happens_if_the_new_message_is_refused() {
    let mut host = full_host_book();
    host.hosted[50].state = HostedInviteState::Declined;
    refused(&mut host, FlowError::Invalid, |book| {
        book.create_invite(
            person(2),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            Some("a".repeat(141)),
            86400,
            NOW,
        )
    });
    let mut guest = full_guest_book();
    guest.received[50].state = ReceivedInviteState::Declined;
    let mut message = invite_message(INVITE_ID);
    if let SignalMessage::Invite { package_sha256, .. } = &mut message {
        *package_sha256 = Some("bad".into());
    }
    refused(&mut guest, FlowError::Invalid, |book| {
        book.apply_incoming(person(1), &message, NOW)
    });
}

#[test]
fn capacity_does_not_reclaim_joinable_entries_with_live_sessions_after_invite_expiry() {
    let mut guest = full_guest_book();
    guest.received[100].expires_at = NOW;
    guest.received[100].state = joinable();
    refused(&mut guest, FlowError::TooMany, |book| {
        book.apply_incoming(person(1), &invite_message(INVITE_ID), NOW)
    });
}

#[test]
fn invite_builder_preserves_shorter_positive_ttls() {
    for ttl in [1, 100, 86399] {
        let mut host = InviteBook::default();
        let (message, entry) = host
            .create_invite(
                person(2),
                "skycraft".into(),
                "0.1.2".into(),
                None,
                None,
                ttl,
                NOW,
            )
            .unwrap();
        message.validate().unwrap();
        assert_eq!(message.expires_at(), NOW + ttl);
        assert_eq!(entry.expires_at, NOW + ttl);
    }
}

#[test]
fn built_messages_validate_have_fresh_ids_and_obey_spec_ttls() {
    assert_eq!(MAX_INVITE_TTL_SECS, 86400);
    assert_eq!(MAX_INVITE_RESPONSE_TTL_SECS, 86400);
    assert_eq!(MAX_SESSION_TTL_SECS, 43200);
    assert_eq!(MAX_REVOKE_TTL_SECS, 86400);
    let mut host = InviteBook::default();
    let (invite, h) = create(&mut host, NOW).unwrap();
    let mut guest = InviteBook::default();
    guest.apply_incoming(person(1), &invite, NOW).unwrap();
    let mut declining_guest = guest.clone();
    let (decline, _) = declining_guest.decline(&h.invite_id, NOW).unwrap();
    let (accept, _) = guest.accept(&h.invite_id, NOW).unwrap();
    host.apply_incoming(person(2), &accept, NOW).unwrap();
    let (session, _) = host.send_session(&h.invite_id, descriptor(), NOW).unwrap();
    let (revoke, _) = host.revoke(&h.invite_id, None, NOW).unwrap();
    let mut ids = HashSet::from([h.invite_id.clone()]);
    let SignalMessage::Session { descriptor, .. } = &session else {
        panic!("Expected a session");
    };
    assert!(ids.insert(descriptor.session_id.clone()));
    for (message, ttl) in [
        (invite, 86400),
        (decline, 86400),
        (accept, 86400),
        (session, 43200),
        (revoke, 86400),
    ] {
        message.validate().unwrap();
        assert_eq!(message.sent_at(), NOW);
        assert_eq!(message.expires_at(), NOW + ttl);
        assert_eq!(message.max_ttl_secs(), ttl);
        assert!(ids.insert(message.id().to_owned()));
        match &message {
            SignalMessage::Invite { invite_id, .. }
            | SignalMessage::InviteResponse { invite_id, .. }
            | SignalMessage::Session { invite_id, .. }
            | SignalMessage::Revoke { invite_id, .. } => assert_eq!(invite_id, &h.invite_id),
            _ => unreachable!(),
        }
    }
}

#[test]
fn new_ids_have_exactly_32_lowercase_hex_characters() {
    let mut ids = HashSet::new();
    for _ in 0..100 {
        let id = new_id();
        assert_eq!(id.len(), 32);
        assert!(
            id.bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        );
        assert!(ids.insert(id));
    }
}

#[test]
fn invalid_outgoing_fields_ttls_and_overflow_never_change_state() {
    let mut book = InviteBook::default();
    for ttl in [0, 86401, u64::MAX] {
        refused(&mut book, FlowError::Invalid, |book| {
            book.create_invite(
                person(2),
                "skycraft".into(),
                "0.1.2".into(),
                None,
                None,
                ttl,
                NOW,
            )
        });
    }
    for (id, version, hash, note) in [
        ("bad\n", "0.1.2", None, None),
        ("skycraft", "bad\n", None, None),
        ("skycraft", "0.1.2", Some("bad".into()), None),
        ("skycraft", "0.1.2", None, Some("a".repeat(141))),
    ] {
        refused(&mut book, FlowError::Invalid, |book| {
            book.create_invite(person(2), id.into(), version.into(), hash, note, 1, NOW)
        });
    }
    refused(&mut book, FlowError::Invalid, |book| create(book, u64::MAX));
    let mut host = host_book(HostedInviteState::Accepted);
    let mut bad = descriptor();
    bad.join = Join::GameLink {
        value: "bad\n".into(),
    };
    refused(&mut host, FlowError::Invalid, |book| {
        book.send_session(INVITE_ID, bad, NOW)
    });
    refused(&mut host, FlowError::Invalid, |book| {
        book.revoke(INVITE_ID, Some("bad\n".into()), NOW)
    });
}

#[test]
fn timestamp_overflow_in_all_fixed_ttl_builders_is_refused_without_mutation() {
    let now = u64::MAX - 1;
    let mut host = host_book(HostedInviteState::Accepted);
    host.hosted[0].expires_at = u64::MAX;
    refused(&mut host, FlowError::Invalid, |book| {
        book.send_session(INVITE_ID, descriptor(), now)
    });
    refused(&mut host, FlowError::Invalid, |book| {
        book.revoke(INVITE_ID, None, now)
    });
    let mut guest = guest_book(ReceivedInviteState::Pending);
    guest.received[0].expires_at = u64::MAX;
    refused(&mut guest, FlowError::Invalid, |book| {
        book.accept(INVITE_ID, now)
    });
    refused(&mut guest, FlowError::Invalid, |book| {
        book.decline(INVITE_ID, now)
    });
    let mut edge = InviteBook::default();
    let (message, _) = edge
        .create_invite(
            person(2),
            "skycraft".into(),
            "0.1.2".into(),
            None,
            None,
            1,
            now,
        )
        .unwrap();
    message.validate().unwrap();
    assert_eq!(message.expires_at(), u64::MAX);
    assert_eq!(edge.expire(u64::MAX), 1);
}

#[test]
fn s3_4_compatibility_table_is_data_only_and_checks_id_version_and_both_hashes() {
    let wanted = descriptor();
    let cases = [
        (None, Some(HASH), Compat::InstallRequired),
        (
            Some(("other-package", "0.1.2", Some(HASH))),
            Some(HASH),
            Compat::InstallRequired,
        ),
        (
            Some(("skycraft", "0.1.1", Some(HASH))),
            Some(HASH),
            Compat::UpdateRequired {
                installed: "0.1.1".into(),
                wanted: "0.1.2".into(),
            },
        ),
        (
            Some(("skycraft", "0.1.1", Some(OTHER_HASH))),
            Some(HASH),
            Compat::UpdateRequired {
                installed: "0.1.1".into(),
                wanted: "0.1.2".into(),
            },
        ),
        (
            Some(("skycraft", "0.1.2", Some(OTHER_HASH))),
            Some(HASH),
            Compat::HashMismatch,
        ),
        (
            Some(("skycraft", "0.1.2", Some(HASH))),
            Some(HASH),
            Compat::Ready,
        ),
        (Some(("skycraft", "0.1.2", None)), Some(HASH), Compat::Ready),
        (Some(("skycraft", "0.1.2", Some(HASH))), None, Compat::Ready),
        (Some(("skycraft", "0.1.2", None)), None, Compat::Ready),
    ];
    for (installed, hash, expected) in cases {
        let mut descriptor = wanted.clone();
        descriptor.package_sha256 = hash.map(str::to_owned);
        let installed = installed.map(|(id, version, hash)| InstalledPackage {
            package_id: id.into(),
            version: version.into(),
            sha256: hash.map(str::to_owned),
        });
        assert_eq!(compat(&descriptor, installed.as_ref()), expected);
    }
}

#[test]
fn invite_book_serde_round_trip_preserves_every_state_and_camel_case_fields() {
    let mut book = InviteBook::default();
    for (n, state) in [
        HostedInviteState::Invited,
        HostedInviteState::Accepted,
        HostedInviteState::SessionSent,
        HostedInviteState::Declined,
        HostedInviteState::Revoked,
        HostedInviteState::Expired,
    ]
    .into_iter()
    .enumerate()
    {
        book.hosted.push(HostedInvite {
            invite_id: format!("{n:032x}"),
            ..hosted(state)
        });
    }
    for (n, state) in [
        ReceivedInviteState::Pending,
        ReceivedInviteState::Accepted,
        joinable(),
        joined(),
        ReceivedInviteState::Declined,
        ReceivedInviteState::Revoked,
        ReceivedInviteState::Expired,
    ]
    .into_iter()
    .enumerate()
    {
        book.received.push(ReceivedInvite {
            invite_id: format!("{n:032x}"),
            ..received(state)
        });
    }
    let mut link = descriptor();
    link.join = Join::GameLink {
        value: "example game link".into(),
    };
    book.received.push(ReceivedInvite {
        invite_id: UNKNOWN_ID.into(),
        state: ReceivedInviteState::Joinable {
            descriptor: link,
            session_expires_at: NOW + 200,
        },
        ..received(ReceivedInviteState::Pending)
    });
    let encoded = serde_json::to_string(&book).unwrap();
    assert_eq!(serde_json::from_str::<InviteBook>(&encoded).unwrap(), book);
    let value = serde_json::to_value(&book).unwrap();
    assert_eq!(value["hosted"][0]["createdAt"], json!(NOW));
    assert_eq!(value["hosted"][2]["state"], json!("sessionSent"));
    assert_eq!(value["received"][0]["state"]["state"], json!("pending"));
    assert_eq!(
        value["received"][2]["state"]["sessionExpiresAt"],
        json!(NOW + 200)
    );
    assert_eq!(value["received"][3]["state"]["state"], json!("joined"));
    assert_eq!(
        value["received"][3]["state"]["sessionExpiresAt"],
        json!(NOW + 200)
    );
    for snake in [
        "invite_id",
        "package_id",
        "package_version",
        "package_sha256",
        "created_at",
        "expires_at",
        "session_expires_at",
    ] {
        assert!(!encoded.contains(snake));
    }
}

#[test]
fn deserialization_refuses_over_capacity_or_duplicate_state_but_allows_same_id_across_hosts() {
    let mut host = full_host_book();
    host.hosted.push(hosted(HostedInviteState::Invited));
    assert!(serde_json::from_str::<InviteBook>(&serde_json::to_string(&host).unwrap()).is_err());
    let mut guest = full_guest_book();
    guest.received.push(received(ReceivedInviteState::Pending));
    assert!(serde_json::from_str::<InviteBook>(&serde_json::to_string(&guest).unwrap()).is_err());
    let host = InviteBook {
        pending_revocations: vec![],
        hosted: vec![
            hosted(HostedInviteState::Invited),
            hosted(HostedInviteState::Accepted),
        ],
        received: vec![],
    };
    assert!(serde_json::from_str::<InviteBook>(&serde_json::to_string(&host).unwrap()).is_err());
    let guest = InviteBook {
        pending_revocations: vec![],
        hosted: vec![],
        received: vec![received(ReceivedInviteState::Pending), received(joinable())],
    };
    assert!(serde_json::from_str::<InviteBook>(&serde_json::to_string(&guest).unwrap()).is_err());
}

#[test]
fn flow_errors_have_the_spec_codes_and_plain_messages_without_keys() {
    for (error, code) in [
        (FlowError::NotFound, "FLOW_NOT_FOUND"),
        (FlowError::NotAllowed, "FLOW_NOT_ALLOWED"),
        (FlowError::PackageMismatch, "FLOW_PACKAGE_MISMATCH"),
        (FlowError::Expired, "FLOW_EXPIRED"),
        (FlowError::TooMany, "FLOW_TOO_MANY"),
        (FlowError::NotFlowMessage, "FLOW_NOT_FLOW_MESSAGE"),
        (FlowError::Invalid, "FLOW_INVALID"),
    ] {
        let text = error.to_string();
        assert!(text.starts_with(&format!("{code}: ")));
        assert!(text.len() > code.len() + 2);
        for key in [person(1), person(2), person(3)] {
            assert!(!text.contains(&key.to_hex()));
        }
    }
}

// SL2 (session-lifecycle.md section 6): a Joined invite stays usable while its
// session lives. One test per cell of rule 1's table, then the flows.

/// A Joined saved before SL2: no session end time.
fn legacy_joined_book() -> InviteBook {
    let mut value = serde_json::to_value(guest_book(joined())).unwrap();
    value["received"][0]["state"]
        .as_object_mut()
        .unwrap()
        .remove("sessionExpiresAt");
    serde_json::from_value(value).unwrap()
}

#[test]
fn sl2_final_live_joined_is_not_final_and_ended_joined_is() {
    let live = received(joined());
    assert!(live.joined_live(NOW + 199));
    assert!(!live.is_final(NOW + 199));
    for ended in [received(joined()), received(ended_joined())] {
        let at = if ended == live { NOW + 200 } else { NOW };
        assert!(!ended.joined_live(at));
        assert!(ended.is_final(at));
    }
    // Nothing changes an ended Joined: no expiry, revoke, session or local join.
    let mut guest = guest_book(ended_joined());
    let before = guest.clone();
    assert_eq!(guest.expire(NOW + 50), 0);
    assert_eq!(guest.expire(NOW + 100), 0);
    assert_eq!(guest, before);
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.apply_incoming(person(1), &revoke_message(INVITE_ID), NOW + 50)
    });
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.apply_incoming(person(1), &session(INVITE_ID, descriptor()), NOW + 50)
    });
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.mark_joined(INVITE_ID, NOW + 50)
    });
}

#[test]
fn sl2_slot_live_joined_is_kept_and_ended_joined_is_reused() {
    let mut guest = full_guest_book();
    guest.received[100].state = joined();
    refused(&mut guest, FlowError::TooMany, |book| {
        book.apply_incoming(person(1), &invite_message(INVITE_ID), NOW)
    });
    for state in [
        ended_joined(),
        legacy_joined_book().received[0].state.clone(),
    ] {
        let mut guest = full_guest_book();
        guest.received[100].state = state;
        guest
            .apply_incoming(person(1), &invite_message(INVITE_ID), NOW)
            .unwrap();
        assert_eq!(guest.received.len(), 200);
        assert!(
            !guest
                .received
                .iter()
                .any(|entry| entry.invite_id == format!("{:032x}", 100))
        );
    }
    // The same live Joined becomes reusable once its session ended.
    let mut guest = full_guest_book();
    guest.received[100].state = joined();
    guest.received[100].expires_at = NOW + 1000;
    let mut invite = invite_message(INVITE_ID);
    if let SignalMessage::Invite { expires_at, .. } = &mut invite {
        *expires_at = NOW + 2000;
    }
    guest.apply_incoming(person(1), &invite, NOW + 200).unwrap();
    assert_eq!(guest.received.len(), 200);
}

#[test]
fn sl2_join_live_joined_can_be_joined_again_and_ended_joined_cannot() {
    let live = received(joined());
    assert_eq!(live.joinable_descriptor(NOW), Some(&descriptor()));
    let mut guest = guest_book(joined());
    let before = guest.clone();
    assert_eq!(
        guest.mark_joined(INVITE_ID, NOW).unwrap(),
        before.received[0]
    );
    assert_eq!(
        guest.mark_joined(INVITE_ID, NOW + 50).unwrap(),
        before.received[0]
    );
    assert_eq!(guest, before);

    let ended = received(ended_joined());
    assert_eq!(ended.joinable_descriptor(NOW), None);
    refused(
        &mut guest_book(ended_joined()),
        FlowError::NotAllowed,
        |book| book.mark_joined(INVITE_ID, NOW),
    );
    // The same entry once its session ended.
    let mut guest = guest_book(joined());
    guest.received[0].expires_at = NOW + 1000;
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.mark_joined(INVITE_ID, NOW + 200)
    });
}

#[test]
fn sl2_revoke_makes_live_joined_revoked_and_is_refused_for_ended_joined() {
    let mut guest = guest_book(joined());
    let transition = guest
        .apply_incoming(person(1), &revoke_message(INVITE_ID), NOW)
        .unwrap();
    assert!(matches!(
        transition,
        Transition::Received(ReceivedInvite {
            state: ReceivedInviteState::Revoked,
            ..
        })
    ));
    assert_eq!(guest.received[0].state, ReceivedInviteState::Revoked);
    assert!(
        !serde_json::to_string(&guest)
            .unwrap()
            .contains("192.168.1.20")
    );
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.mark_joined(INVITE_ID, NOW)
    });
    assert_eq!(guest.received[0].joinable_descriptor(NOW), None);

    refused(
        &mut guest_book(ended_joined()),
        FlowError::NotAllowed,
        |book| book.apply_incoming(person(1), &revoke_message(INVITE_ID), NOW),
    );
    refused(&mut legacy_joined_book(), FlowError::NotAllowed, |book| {
        book.apply_incoming(person(1), &revoke_message(INVITE_ID), NOW)
    });
}

/// `joined()`'s session (NOW + 200) outlives its invite (NOW + 100): the only way a
/// live Joined meets invite expiry. `apply_incoming` never builds such an entry.
#[test]
fn sl2_expiry_makes_live_joined_expired_and_leaves_ended_joined_joined() {
    let mut guest = guest_book(joined());
    assert_eq!(guest.expire(NOW + 99), 0);
    assert_eq!(guest.received[0].state, joined());
    assert_eq!(guest.expire(NOW + 100), 1);
    assert_eq!(guest.received[0].state, ReceivedInviteState::Expired);
    assert!(
        !serde_json::to_string(&guest)
            .unwrap()
            .contains("192.168.1.20")
    );

    for mut guest in [guest_book(ended_joined()), legacy_joined_book()] {
        let before = guest.clone();
        assert_eq!(guest.expire(NOW + 100), 0);
        assert_eq!(guest.expire(u64::MAX), 0);
        assert_eq!(guest, before);
    }
}

#[test]
fn sl2_label_data_live_and_ended_joined_both_keep_their_details() {
    // The label ("Joined", or "Joined (history)") is the window's; the book keeps
    // the join details and end time for both, and says which one applies.
    for (state, live) in [(joined(), true), (ended_joined(), false)] {
        let entry = received(state);
        assert_eq!(entry.state.descriptor(), Some(&descriptor()));
        assert_eq!(entry.joined_live(NOW), live);
    }
    assert_eq!(
        received(joined()).state.session_expires_at(),
        Some(NOW + 200)
    );
    assert_eq!(
        received(joinable()).state.session_expires_at(),
        Some(NOW + 200)
    );
    assert_eq!(
        received(ReceivedInviteState::Accepted).state.descriptor(),
        None
    );
}

#[test]
fn sl2_joined_from_an_older_build_loads_and_reads_as_ended() {
    let book = legacy_joined_book();
    let entry = &book.received[0];
    assert_eq!(
        entry.state,
        ReceivedInviteState::Joined {
            descriptor: descriptor(),
            session_expires_at: 0,
        }
    );
    assert!(!entry.joined_live(NOW));
    assert!(entry.is_final(NOW));
    assert_eq!(entry.joinable_descriptor(NOW), None);
    refused(&mut book.clone(), FlowError::NotAllowed, |book| {
        book.mark_joined(INVITE_ID, NOW)
    });
    // Saving it again writes the new form, with end time 0.
    let value = serde_json::to_value(&book).unwrap();
    assert_eq!(value["received"][0]["state"]["sessionExpiresAt"], json!(0));
}

#[test]
fn sl2_new_joined_form_round_trips_and_refuses_unknown_fields() {
    let book = guest_book(joined());
    let encoded = serde_json::to_string(&book).unwrap();
    assert!(encoded.contains(r#""state":"joined""#));
    assert!(encoded.contains(&format!(r#""sessionExpiresAt":{}"#, NOW + 200)));
    assert_eq!(serde_json::from_str::<InviteBook>(&encoded).unwrap(), book);
    let mut value = serde_json::to_value(&book).unwrap();
    value["received"][0]["state"]["extra"] = json!(1);
    assert!(serde_json::from_value::<InviteBook>(value).is_err());
}

#[test]
fn sl2_second_session_for_live_joined_is_refused_without_change() {
    let mut other = descriptor();
    other.session_id = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee".into();
    other.join = Join::Address {
        host: "192.168.1.99".into(),
        port: 25565,
    };
    refused(&mut guest_book(joined()), FlowError::NotAllowed, |book| {
        book.apply_incoming(person(1), &session(INVITE_ID, other), NOW)
    });
}

#[test]
fn sl2_joinable_descriptor_is_some_exactly_when_mark_joined_succeeds() {
    let mut legacy = legacy_joined_book().received[0].state.clone();
    for state in [
        ReceivedInviteState::Pending,
        ReceivedInviteState::Accepted,
        joinable(),
        joined(),
        ended_joined(),
        ReceivedInviteState::Declined,
        ReceivedInviteState::Revoked,
        ReceivedInviteState::Expired,
        std::mem::replace(&mut legacy, ReceivedInviteState::Pending),
    ] {
        for now in [
            NOW,
            NOW + 50,
            NOW + 99,
            NOW + 100,
            NOW + 150,
            NOW + 199,
            NOW + 200,
        ] {
            let book = guest_book(state.clone());
            let wanted = book.received[0].joinable_descriptor(now).cloned();
            let mut mutated = book.clone();
            let result = mutated.mark_joined(INVITE_ID, now);
            assert_eq!(
                result.is_ok(),
                wanted.is_some(),
                "state {state:?} at NOW + {}",
                now - NOW
            );
            if let Ok(entry) = result {
                assert_eq!(entry.state.descriptor().cloned(), wanted);
            }
        }
    }
}

#[test]
fn sl2_flow_join_mark_again_revoke_while_live() {
    let mut host = InviteBook::default();
    let mut guest = InviteBook::default();
    let (invite, h) = create(&mut host, NOW).unwrap();
    guest.apply_incoming(person(1), &invite, NOW).unwrap();
    let (accept, _) = guest.accept(&h.invite_id, NOW + 1).unwrap();
    host.apply_incoming(person(2), &accept, NOW + 1).unwrap();
    let (session, _) = host
        .send_session(&h.invite_id, descriptor(), NOW + 2)
        .unwrap();
    guest.apply_incoming(person(1), &session, NOW + 2).unwrap();
    let end = NOW + 2 + MAX_SESSION_TTL_SECS;
    let joined = guest.mark_joined(&h.invite_id, NOW + 3).unwrap();
    assert!(matches!(
        joined.state,
        ReceivedInviteState::Joined { session_expires_at, .. } if session_expires_at == end
    ));
    // Left the lobby; later joins again from the same invite.
    assert_eq!(guest.expire(NOW + 3600), 0);
    assert!(guest.received[0].joinable_descriptor(NOW + 3600).is_some());
    assert_eq!(guest.mark_joined(&h.invite_id, NOW + 3600).unwrap(), joined);
    // The host's lobby ends: its revoke now reaches the Joined invite.
    let (revoke, _) = host.revoke(&h.invite_id, None, NOW + 3700).unwrap();
    guest
        .apply_incoming(person(1), &revoke, NOW + 3700)
        .unwrap();
    assert_eq!(guest.received[0].state, ReceivedInviteState::Revoked);
    assert_eq!(guest.received[0].joinable_descriptor(NOW + 3700), None);
}

#[test]
fn sl2_flow_session_end_after_joined_leaves_history_and_refuses_revoke() {
    let mut host = InviteBook::default();
    let mut guest = InviteBook::default();
    let (invite, h) = create(&mut host, NOW).unwrap();
    guest.apply_incoming(person(1), &invite, NOW).unwrap();
    let (accept, _) = guest.accept(&h.invite_id, NOW + 1).unwrap();
    host.apply_incoming(person(2), &accept, NOW + 1).unwrap();
    let (session, _) = host
        .send_session(&h.invite_id, descriptor(), NOW + 2)
        .unwrap();
    guest.apply_incoming(person(1), &session, NOW + 2).unwrap();
    let end = NOW + 2 + MAX_SESSION_TTL_SECS;
    let joined = guest.mark_joined(&h.invite_id, NOW + 3).unwrap();
    // Expiry after joined: at the session's end the entry is ended and stays Joined.
    assert_eq!(guest.expire(end - 1), 0);
    assert!(guest.received[0].joined_live(end - 1));
    assert_eq!(guest.expire(end), 0);
    assert_eq!(guest.received[0], joined);
    assert!(!guest.received[0].joined_live(end));
    assert!(guest.received[0].is_final(end));
    assert_eq!(guest.received[0].joinable_descriptor(end), None);
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.mark_joined(&h.invite_id, end)
    });
    // The host can still revoke (its invite lives a day); the guest refuses it.
    let (revoke, _) = host.revoke(&h.invite_id, None, end).unwrap();
    refused(&mut guest, FlowError::NotAllowed, |book| {
        book.apply_incoming(person(1), &revoke, end)
    });
    // Past the invite's own expiry it still stays Joined.
    assert_eq!(guest.expire(NOW + 86400), 0);
    assert_eq!(guest.received[0], joined);
}
