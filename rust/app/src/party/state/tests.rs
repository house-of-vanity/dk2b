use super::*;

fn book(seed: u8) -> Book {
    Book::new(
        iroh::SecretKey::from_bytes(&[seed; 32])
            .public()
            .to_string(),
        format!("Player {seed}"),
    )
}

#[test]
fn contact_requests_do_not_create_groups_or_limit_contacts_to_five() {
    let mut a = book(40);
    for seed in 41..48 {
        let mut b = book(seed);
        a.command(PartyCommand::RequestContact(b.id.clone()), 1000)
            .unwrap();
        converge(&mut a, &mut b, 1000);
        assert!(
            b.snapshot(|_| true, &Default::default(), &Default::default())
                .incoming
                .iter()
                .any(|p| p.endpoint_id == a.id)
        );
        b.command(PartyCommand::AcceptContact(a.id.clone()), 1000)
            .unwrap();
        converge(&mut a, &mut b, 1000);
        assert!(a.has_contact(&b.id) && b.has_contact(&a.id));
        assert!(a.group.is_none() && b.group.is_none());
        b.command(PartyCommand::SetInvisible(true), 1001).unwrap();
        converge(&mut a, &mut b, 1001);
        let snapshot = a.snapshot(|_| true, &Default::default(), &Default::default());
        assert!(
            !snapshot
                .contacts
                .iter()
                .find(|p| p.endpoint_id == b.id)
                .unwrap()
                .online
        );
    }
    assert_eq!(
        a.snapshot(|_| true, &Default::default(), &Default::default())
            .contacts
            .len(),
        7
    );
    let restored: Book = serde_json::from_slice(&serde_json::to_vec(&a).unwrap()).unwrap();
    assert_eq!(restored, a);
}
fn poll(a: &mut Book, b: &mut Book, t: i64) {
    let req = a.frame(&b.id, t);
    if b.receive(&a.id, req, t).unwrap() {
        a.receive(&b.id, b.frame(&a.id, t), t).unwrap();
    }
}
fn converge(a: &mut Book, b: &mut Book, t: i64) {
    for _ in 0..6 {
        poll(a, b, t);
        poll(b, a, t);
    }
}
fn joined(a: &mut Book, b: &mut Book, t: i64) {
    a.command(PartyCommand::Invite(b.id.clone()), t).unwrap();
    converge(a, b, t);
    b.command(PartyCommand::Accept(a.id.clone()), t).unwrap();
    converge(a, b, t);
    assert!(a.member(&b.id) && b.member(&a.id));
}
#[test]
fn late_join_does_not_restart_the_party_lifetime() {
    let (mut a, mut b) = (book(1), book(2));
    let start = 20_000;
    a.command(PartyCommand::Invite(b.id.clone()), start)
        .unwrap();
    converge(&mut a, &mut b, start);
    let later = start + LIFETIME / 2;
    b.command(PartyCommand::Accept(a.id.clone()), later)
        .unwrap();
    converge(&mut a, &mut b, later);
    a.expire(start + LIFETIME);
    b.expire(start + LIFETIME);
    assert!(a.group.is_none() && b.group.is_none());
}
#[test]
fn simultaneous_acceptance_and_replayed_frames_converge() {
    let (mut a, mut b) = (book(1), book(2));
    let t = 1_000;
    a.command(PartyCommand::Invite(b.id.clone()), t).unwrap();
    b.command(PartyCommand::Invite(a.id.clone()), t).unwrap();
    converge(&mut a, &mut b, t);
    a.command(PartyCommand::Accept(b.id.clone()), t).unwrap();
    b.command(PartyCommand::Accept(a.id.clone()), t).unwrap();
    converge(&mut a, &mut b, t);
    assert_eq!(a.group.as_ref().unwrap().id, b.group.as_ref().unwrap().id);
    assert!(a.member(&b.id) && b.member(&a.id));
    let stale = a.frame(&b.id, t);
    b.command(PartyCommand::Leave, t + 10).unwrap();
    b.receive(&a.id, stale, t + 20).unwrap();
    assert!(b.group.is_none());
    let mut b: Book = serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
    converge(&mut a, &mut b, t + 500);
    assert!(a.group.is_none() && b.group.is_none());
    assert!(a.has_contact(&b.id) && b.has_contact(&a.id));
}
#[test]
fn expired_activity_breaks_party_even_while_connected_and_declines_stay_declined() {
    let (mut a, mut b) = (book(3), book(4));
    let t = 15_000;
    a.command(PartyCommand::Invite(b.id.clone()), t).unwrap();
    let old = a.frame(&b.id, t);
    converge(&mut a, &mut b, t);
    b.command(PartyCommand::Decline(a.id.clone()), t + 1)
        .unwrap();
    converge(&mut a, &mut b, t + 2);
    b.expire(t + 3);
    b.receive(&a.id, old, t + 4).unwrap();
    assert!(b.peers[&a.id].incoming.is_none());
    joined(&mut a, &mut b, t + 5);
    b.activity(t + 10_000);
    converge(&mut a, &mut b, t + 12_000);
    converge(&mut a, &mut b, t + LIFETIME - 5_000);
    a.expire(t + LIFETIME + 9_999);
    b.expire(t + LIFETIME + 9_999);
    assert!(a.member(&b.id) && b.member(&a.id));
    a.expire(t + LIFETIME + 10_001);
    b.expire(t + LIFETIME + 10_001);
    assert!(a.group.is_none() && b.group.is_none());
}
#[test]
fn members_connect_directly_and_owner_hands_off_on_departure() {
    let (mut a, mut b, mut c) = (book(5), book(6), book(7));
    let t = 1000;
    joined(&mut a, &mut b, t);
    b.command(PartyCommand::Invite(c.id.clone()), t).unwrap();
    converge(&mut b, &mut a, t);
    converge(&mut a, &mut c, t);
    c.command(PartyCommand::Accept(a.id.clone()), t).unwrap();
    converge(&mut a, &mut c, t);
    converge(&mut a, &mut b, t);
    converge(&mut b, &mut c, t);
    assert!(b.member(&c.id) && c.member(&b.id));
    a.command(PartyCommand::Leave, t + 1).unwrap();
    converge(&mut a, &mut c, t + 2);
    converge(&mut a, &mut b, t + 2);
    converge(&mut b, &mut c, t + 3);
    assert!(!b.member(&a.id) && !c.member(&a.id));
    assert_eq!(
        b.group.as_ref().unwrap().owner,
        c.group.as_ref().unwrap().owner
    );
    assert_eq!(
        b.group.as_ref().unwrap().members,
        c.group.as_ref().unwrap().members
    );
}

#[test]
fn reordered_owner_updates_preserve_the_newest_roster_and_profile() {
    let (mut owner, mut viewer, mut third) = (book(1), book(2), book(3));
    let t = 1_000;
    joined(&mut owner, &mut viewer, t);
    owner.set_avatar(Some("aa".repeat(32)));
    let delayed = owner.frame(&viewer.id, t + 1);

    joined(&mut owner, &mut third, t + 2);
    owner
        .command(PartyCommand::SetNickname("Новый ник".into()), t + 3)
        .unwrap();
    let new_hash = "bb".repeat(32);
    owner.set_avatar(Some(new_hash.clone()));
    let newest = owner.frame(&viewer.id, t + 4);
    assert!(viewer.receive(&owner.id, newest, t + 5).unwrap());
    assert!(viewer.receive(&owner.id, delayed, t + 6).unwrap());

    let available = BTreeSet::from(["aa".repeat(32), new_hash.clone()]);
    let view = viewer.snapshot(|_| true, &BTreeMap::new(), &available);
    assert_eq!(view.members.len(), 2);
    assert!(view.members.iter().any(|p| p.endpoint_id == third.id));
    let owner_view = view
        .members
        .iter()
        .find(|p| p.endpoint_id == owner.id)
        .unwrap();
    assert_eq!(owner_view.nickname, "Новый ник");
    assert_eq!(owner_view.avatar_hash.as_deref(), Some(new_hash.as_str()));
}

#[test]
fn only_the_current_owner_can_announce_new_members() {
    let (mut owner, mut viewer, mut member, mut next) = (book(1), book(2), book(3), book(4));
    let t = 9_000;
    joined(&mut owner, &mut viewer, t);
    joined(&mut owner, &mut member, t + 10);
    converge(&mut owner, &mut viewer, t + 10);
    joined(&mut owner, &mut next, t + 20);
    let announcement = owner.frame(&viewer.id, t + 20);

    let mut relayed = member.frame(&viewer.id, t + 21);
    relayed.group.as_mut().unwrap().roster = announcement.group.as_ref().unwrap().roster.clone();
    assert!(viewer.receive(&member.id, relayed, t + 21).unwrap());
    assert!(!viewer.member(&next.id));
    assert!(!viewer.has_contact(&next.id));

    assert!(viewer.receive(&owner.id, announcement, t + 22).unwrap());
    assert!(viewer.member(&next.id));
}
