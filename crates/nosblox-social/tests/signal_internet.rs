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
