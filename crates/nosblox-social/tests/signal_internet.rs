use nosblox_social::signal::{
    HostedInviteState, InternetRole, InternetRoute, InternetSeat, InviteBook, Rejection, open,
};
use nostr::key::Keys;

#[test]
fn accepted_invite_routes_sealed_offer_and_answer_only_once_to_the_assigned_seat() {
    let (host, guest, stranger) = (Keys::generate(), Keys::generate(), Keys::generate());
    let (mut hosted, mut received) = (InviteBook::default(), InviteBook::default());
    let now = 1_700_000_000;
    let expires_at = now + 300;
    let (invite, entry) = hosted
        .create_invite(
            guest.public_key(),
            "bo2rust".into(),
            "0.2.0".into(),
            None,
            None,
            900,
            now,
        )
        .unwrap();
    received
        .apply_incoming(host.public_key(), &invite, now)
        .unwrap();
    let route = |slot| {
        InternetRoute::new(
            InternetSeat {
                invite_id: entry.invite_id.clone(),
                package_id: entry.package_id.clone(),
                session: "1a".repeat(16),
                slot,
                expires_at,
                host: host.public_key(),
                guest: guest.public_key(),
            },
            now,
        )
        .unwrap()
    };
    let (mut host_route, mut guest_route) = (route(3), route(3));
    let offer_payload = "ab".repeat(1500);
    assert!(
        guest_route
            .seal_frame(
                &received,
                &guest,
                InternetRole::Offer,
                offer_payload.clone(),
                now
            )
            .is_err()
    );

    let (accepted, _) = received.accept(&entry.invite_id, now).unwrap();
    hosted
        .apply_incoming(guest.public_key(), &accepted, now)
        .unwrap();
    assert!(
        guest_route
            .seal_frame(
                &received,
                &stranger,
                InternetRole::Offer,
                offer_payload.clone(),
                now
            )
            .is_err()
    );
    assert!(
        guest_route
            .seal_frame(
                &received,
                &guest,
                InternetRole::Answer,
                offer_payload.clone(),
                now
            )
            .is_err()
    );
    assert!(
        guest_route
            .seal_frame(
                &received,
                &guest,
                InternetRole::Offer,
                "ordinary plaintext".into(),
                now
            )
            .is_err()
    );
    assert!(
        guest_route
            .seal_frame(
                &received,
                &guest,
                InternetRole::Offer,
                "ab".repeat(4096),
                now
            )
            .is_err()
    );

    let offer = guest_route
        .seal_frame(
            &received,
            &guest,
            InternetRole::Offer,
            offer_payload.clone(),
            now,
        )
        .unwrap();
    assert!(!offer.content.contains(&offer_payload));
    assert_eq!(open(&host, &offer), Err(Rejection::NotForUs));
    assert_eq!(
        host_route.open_frame(&hosted, &stranger, InternetRole::Offer, &offer, now),
        Err(Rejection::RecipientMismatch)
    );
    assert_eq!(
        route(2).open_frame(&hosted, &host, InternetRole::Offer, &offer, now),
        Err(Rejection::InvalidMessage)
    );
    assert_eq!(
        host_route.open_frame(&hosted, &host, InternetRole::Offer, &offer, expires_at),
        Err(Rejection::Expired)
    );
    let mut revoked = hosted.clone();
    revoked.hosted[0].state = HostedInviteState::Revoked;
    assert_eq!(
        host_route.open_frame(&revoked, &host, InternetRole::Offer, &offer, now),
        Err(Rejection::SenderNotAllowed)
    );
    assert_eq!(
        host_route.open_frame(&hosted, &host, InternetRole::Offer, &offer, now),
        Ok(offer_payload)
    );
    assert_eq!(
        host_route.open_frame(&hosted, &host, InternetRole::Offer, &offer, now),
        Err(Rejection::Duplicate)
    );

    let answer_payload = "12".repeat(1300);
    let answer = host_route
        .seal_frame(
            &hosted,
            &host,
            InternetRole::Answer,
            answer_payload.clone(),
            now,
        )
        .unwrap();
    assert_eq!(
        guest_route.open_frame(&received, &guest, InternetRole::Answer, &answer, now),
        Ok(answer_payload)
    );
    assert_eq!(
        guest_route.open_frame(&received, &guest, InternetRole::Answer, &answer, now),
        Err(Rejection::Duplicate)
    );
}

#[test]
fn seat_grant_is_private_fresh_exact_and_single_use_for_an_accepted_invite() {
    let (host, guest, stranger) = (Keys::generate(), Keys::generate(), Keys::generate());
    let (mut hosted, mut received) = (InviteBook::default(), InviteBook::default());
    let now = 1_700_000_000;
    let (invite, entry) = hosted
        .create_invite(
            guest.public_key(),
            "bo2rust".into(),
            "0.2.0".into(),
            None,
            None,
            600,
            now,
        )
        .unwrap();
    received
        .apply_incoming(host.public_key(), &invite, now)
        .unwrap();
    let make = |session: &str, slot, expires_at| {
        InternetRoute::new(
            InternetSeat {
                invite_id: entry.invite_id.clone(),
                package_id: entry.package_id.clone(),
                session: session.repeat(16),
                slot,
                expires_at,
                host: host.public_key(),
                guest: guest.public_key(),
            },
            now,
        )
        .unwrap()
    };
    let wire_code = "0123456789ABCDEFGHJK";
    let game_join_code = nosblox_social::signal::GameJoinCode::parse(wire_code).unwrap();
    let deadline = now + 120;
    let mut authority = make("90", 3, deadline);
    let mut target = make("90", 3, deadline);
    assert!(
        authority
            .issue_seat_grant(&hosted, &host, &game_join_code, now)
            .is_err()
    );
    let (response, _) = received.accept(&entry.invite_id, now).unwrap();
    hosted
        .apply_incoming(guest.public_key(), &response, now)
        .unwrap();
    let snapshots = (
        serde_json::to_vec(&hosted).unwrap(),
        serde_json::to_vec(&received).unwrap(),
    );
    assert!(
        authority
            .issue_seat_grant(&hosted, &stranger, &game_join_code, now)
            .is_err()
    );
    let (wrap, issued) = authority
        .issue_seat_grant(&hosted, &host, &game_join_code, now)
        .unwrap();
    assert!(
        authority
            .issue_seat_grant(&hosted, &host, &game_join_code, now)
            .is_err()
    );
    assert_eq!(open(&guest, &wrap), Err(Rejection::NotForUs));
    assert_eq!(
        target
            .open_seat_grant(&received, &stranger, &wrap, now)
            .err(),
        Some(Rejection::RecipientMismatch)
    );
    assert_eq!(
        make("91", 3, deadline)
            .open_seat_grant(&received, &guest, &wrap, now)
            .err(),
        Some(Rejection::InvalidMessage)
    );
    assert_eq!(
        make("90", 2, deadline)
            .open_seat_grant(&received, &guest, &wrap, now)
            .err(),
        Some(Rejection::InvalidMessage)
    );
    assert_eq!(
        make("90", 3, deadline + 1)
            .open_seat_grant(&received, &guest, &wrap, now)
            .err(),
        Some(Rejection::InvalidMessage)
    );
    assert_eq!(
        target
            .open_seat_grant(&received, &guest, &wrap, deadline)
            .err(),
        Some(Rejection::Expired)
    );
    let mut revoked = received.clone();
    revoked.received[0].state = nosblox_social::signal::ReceivedInviteState::Revoked;
    assert_eq!(
        target.open_seat_grant(&revoked, &guest, &wrap, now).err(),
        Some(Rejection::SenderNotAllowed)
    );

    let acquired = target
        .open_seat_grant(&received, &guest, &wrap, now)
        .unwrap();
    assert_eq!(
        target.open_seat_grant(&received, &guest, &wrap, now).err(),
        Some(Rejection::Duplicate)
    );
    let (_, separate) = make("90", 2, deadline)
        .issue_seat_grant(&hosted, &host, &game_join_code, now)
        .unwrap();
    assert!(!wrap.content.contains(wire_code));
    acquired.with_game_join_code(|code| assert!(code == wire_code));
    issued.with_game_join_code(|code| assert!(code == wire_code));
    issued.with_controller_hex(|issued| {
        assert!(!wrap.content.contains(issued));
        acquired.with_controller_hex(|acquired| assert!(acquired == issued));
        separate.with_controller_hex(|separate| assert!(separate != issued));
    });
    assert_eq!(
        snapshots,
        (
            serde_json::to_vec(&hosted).unwrap(),
            serde_json::to_vec(&received).unwrap()
        )
    );
    // The separate private grant does not consume the controller response route.
    let answer = authority
        .seal_frame(&hosted, &host, InternetRole::Answer, "a1".repeat(40), now)
        .unwrap();
    assert!(
        target
            .open_frame(&received, &guest, InternetRole::Answer, &answer, now)
            .is_ok()
    );
}
