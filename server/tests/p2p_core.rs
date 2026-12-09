use clipcascade_rs::p2p::*;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

const UNLIMITED: Limits = Limits {
    global: None,
    per_user: None,
};

fn connected(core: &mut Core, user: u64, event: u64, connection: u64, uuid: u128) -> Key {
    let login = core.register_login(user, event).unwrap();
    core.join(login, connection, uuid, UNLIMITED).0.unwrap()
}

#[test]
fn join_leave_reconnect_and_order() {
    let mut core = Core::default();
    let login = core.register_login(7, 1).unwrap();
    let (a, effects) = core.join(login, 42, 11, UNLIMITED);
    let a = a.unwrap();
    assert_eq!(
        effects[0],
        Effect::AssignedId {
            target: a,
            uuid: 11
        }
    );
    assert_eq!(effects.len(), 2);
    let (b, effects) = core.join(login, 43, 12, UNLIMITED);
    let b = b.unwrap();
    assert_eq!(
        effects[0],
        Effect::AssignedId {
            target: b,
            uuid: 12
        }
    );
    assert_eq!(effects.len(), 3);
    for effect in &effects[1..] {
        let Effect::PeerList { peers, .. } = effect else {
            panic!("expected full list")
        };
        assert_eq!(
            peers.iter().map(|p| p.uuid).collect::<Vec<_>>(),
            vec![11, 12]
        );
    }
    let effects = core.leave(a);
    assert_eq!(effects[0], Effect::Close(a));
    assert_eq!(effects.len(), 2);
    let fresh = core.join(login, 42, 13, UNLIMITED).0.unwrap();
    assert_ne!(fresh.generation, a.generation);
    assert!(core.leave(a).is_empty());
    assert!(core.is_live(fresh));
    assert!(core.join(login, 99, 11, UNLIMITED).0.is_none());
    assert!(core.join(login, 42, 99, UNLIMITED).0.is_none());
    assert!(core.route(a, 12, Kind::Offer, 1).is_none());
}

#[test]
fn claimed_sender_is_opaque_and_never_routing_authority() {
    let mut core = Core::new();
    let sender = connected(&mut core, 7, 1, 1, 11);
    let target = connected(&mut core, 7, 2, 2, 12);
    let foreign = connected(&mut core, 8, 3, 3, 13);
    // The adapter owns bytes, including forged or missing fromPeerId.
    let payloads = [
        r#"{"type":"OFFER","fromPeerId":"13","toPeerId":"12"}"#,
        r#"{"type":"ANSWER","toPeerId":"12"}"#,
        r#"{"type":"ICE_CANDIDATE","fromPeerId":null,"toPeerId":"12"}"#,
    ];
    for (i, kind) in [Kind::Offer, Kind::Answer, Kind::IceCandidate]
        .into_iter()
        .enumerate()
    {
        let d = core.route(sender, 12, kind, i as u64).unwrap();
        assert_eq!((d.sender, d.target), (sender, target));
        assert_eq!(payloads[d.payload as usize], payloads[i]);
        assert!(core.route(foreign, 12, kind, i as u64).is_none());
    }
    assert!(core.route(sender, 12, Kind::Unknown, 0).is_none());
    assert!(core.route(sender, 99, Kind::Offer, 0).is_none());
    assert_eq!(
        core.route(sender, 11, Kind::Offer, 0).unwrap().target,
        sender
    );
}

#[test]
fn revocation_replay_and_pending_delivery() {
    let mut core = Core::new();
    let a = connected(&mut core, 7, 1, 1, 11);
    let b = connected(&mut core, 7, 2, 2, 12);
    let foreign = connected(&mut core, 8, 3, 3, 13);
    let d = core.route(a, 12, Kind::Answer, 8).unwrap();
    assert!(core.delivery_is_current(&d));
    let effects = core.logout(0);
    assert_eq!(effects[0], Effect::Close(a));
    assert_eq!(effects.len(), 2);
    assert!(!core.delivery_is_current(&d));
    assert!(core.is_live(b));
    assert!(core.register_login(7, 1).is_none());
    assert!(core.register_login(8, 2).is_none());
    assert!(core.connect(0, 1, 14, UNLIMITED).is_none());
    let fresh = connected(&mut core, 7, 4, 1, 15);
    assert!(!core.delivery_is_current(&d));
    let effects = core.revoke(7);
    assert_eq!(effects, vec![Effect::Close(b), Effect::Close(fresh)]);
    assert!(core.revoke(7).is_empty());
    assert!(core.is_live(foreign));
    assert!(core.logout(usize::MAX).is_empty());
    assert!(
        core.leave(Key {
            connection: u64::MAX,
            generation: usize::MAX
        })
        .is_empty()
    );
}

#[test]
fn zero_per_user_cap_regression_and_exact_quota_boundaries() {
    let mut boundary = Core::new();
    assert!(
        boundary
            .connect(usize::MAX, u64::MAX, u128::MAX, UNLIMITED)
            .is_none()
    );
    let max = connected(&mut boundary, u64::MAX, u64::MAX, u64::MAX, u128::MAX);
    assert!(boundary.is_live(max));
    assert_eq!(boundary.snapshot(u64::MAX)[0].uuid, u128::MAX);
    boundary.revoke(u64::MAX);
    assert!(!boundary.is_live(max));
    let mut core = Core::new();
    let a = core.register_login(7, 1).unwrap();
    let b = core.register_login(8, 2).unwrap();
    for limits in [
        Limits {
            global: Some(0),
            per_user: None,
        },
        Limits {
            global: None,
            per_user: Some(0),
        },
    ] {
        assert_eq!(core.join(a, 0, 0, limits), (None, vec![]));
        assert_eq!(core.count(None), 0);
    }
    let limits = Limits {
        global: Some(2),
        per_user: Some(1),
    };
    let key = core.connect(a, 0, 0, limits).unwrap();
    assert!(core.connect(a, 1, 1, limits).is_none());
    assert!(core.connect(b, 1, 1, limits).is_some());
    let c = core.register_login(9, 3).unwrap();
    assert!(core.connect(c, 2, 2, limits).is_none());
    core.disconnect(key);
    assert!(core.connect(c, 2, 2, limits).is_some());
    assert_eq!(core.count(None), 2);
    assert_eq!(core.count(Some(7)), 0);
    assert!(!below(usize::MAX, Some(usize::MAX)));
    assert!(below(usize::MAX - 1, Some(usize::MAX)));
    assert!(below(usize::MAX, None));
}

#[test]
fn token_boundaries_backward_time_and_overflow() {
    let mut one = Bucket::new(1, 0);
    assert!(one.consume(0));
    assert!(!one.consume(500));
    assert!(one.consume(1000));
    let mut b = Bucket::new(3, 10);
    for _ in 0..3 {
        assert!(b.consume(10));
    }
    assert!(!b.consume(10));
    assert!(!b.consume(343)); // 999 millitokens
    assert_eq!(b.available_millitokens(), 999);
    assert!(b.consume(344));
    assert_eq!(b.available_millitokens(), 2);
    assert!(!b.consume(0));
    assert_eq!(b.last_ms(), 344);
    assert!(b.consume(u64::MAX));
    assert_eq!(b.available_millitokens(), 2000);
    let mut disabled = Bucket::new(0, 9);
    for time in [0, 9, u64::MAX] {
        assert!(disabled.consume(time));
    }
    assert_eq!(disabled.last_ms(), 9);
    let mut huge = Bucket::new(u32::MAX, 0);
    assert!(huge.consume(999));
    assert_eq!(huge.available_millitokens(), u32::MAX as u64 * 1000 - 1000);
    assert!(huge.consume(u64::MAX));
}

// Independent model: maps, sets and retained handles; no Core predicates/selectors.
#[derive(Default)]
struct Model {
    logins: BTreeMap<usize, (u64, u64, bool)>,
    peers: BTreeMap<(u64, usize), (usize, u64, u128)>,
    uuids: BTreeSet<u128>,
    next: usize,
}
impl Model {
    fn room(&self, user: u64) -> BTreeSet<u128> {
        self.peers
            .values()
            .filter(|p| p.1 == user)
            .map(|p| p.2)
            .collect()
    }
    fn check(&self, core: &Core) {
        assert_eq!(core.count(None), self.peers.len());
        assert_eq!(core.peers().len(), self.next);
        for (i, l) in core.logins().iter().enumerate() {
            assert_eq!(self.logins[&i], (l.user, l.event, l.valid));
        }
        for user in 0..4 {
            let snapshot = core.snapshot(user);
            assert_eq!(snapshot.len(), self.room(user).len());
            assert_eq!(
                snapshot.iter().map(|p| p.uuid).collect::<BTreeSet<_>>(),
                self.room(user)
            );
            assert_eq!(core.count(Some(user)), self.room(user).len());
        }
        for p in core.peers() {
            assert_eq!(
                p.live,
                self.peers
                    .contains_key(&(p.key.connection, p.key.generation))
            );
        }
    }
    fn check_lists(&self, effects: &[Effect], user: u64, closes: BTreeSet<(u64, usize)>) {
        let mut got_close = BTreeSet::new();
        let mut targets = BTreeSet::new();
        let mut lists_started = false;
        for e in effects {
            match e {
                Effect::AssignedId { .. } => panic!("unexpected assignment"),
                Effect::Close(k) => {
                    assert!(!lists_started);
                    assert!(got_close.insert((k.connection, k.generation)));
                }
                Effect::PeerList { target, peers } => {
                    lists_started = true;
                    assert!(targets.insert((target.connection, target.generation)));
                    assert_eq!(
                        peers.iter().map(|p| p.uuid).collect::<BTreeSet<_>>(),
                        self.room(user)
                    );
                    assert_eq!(peers.len(), self.room(user).len());
                }
            }
        }
        assert_eq!(got_close, closes);
        assert_eq!(
            targets,
            self.peers
                .iter()
                .filter(|(_, p)| p.1 == user)
                .map(|(k, _)| *k)
                .collect()
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn state_sequences(actions in prop::collection::vec((0u8..7, 0u64..24, 0u64..24, any::<bool>()), 1..180),
                       global in prop::option::of(0usize..9), per_user in prop::option::of(0usize..5)) {
        let mut core = Core::new();
        let mut m = Model::default();
        let limits = Limits { global, per_user };
        let mut handles = Vec::new();
        let mut deliveries = Vec::new();
        for (op, a, b, flag) in actions {
            match op {
                0 => {
                    let user = a % 4;
                    let event = b;
                    let prior = m.logins.iter().find(|(_, l)| l.1 == event).map(|(i,l)| (*i,*l));
                    let expected = match prior {
                        Some((i,(u,_,valid))) => if u == user && valid { Some(i) } else { None },
                        None => { let i = m.logins.len(); m.logins.insert(i,(user,event,true)); Some(i) },
                    };
                    prop_assert_eq!(core.register_login(user,event), expected);
                }
                1 => {
                    let login = a as usize % (m.logins.len()+1);
                    let connection = b % 6;
                    let uuid = if flag { b as u128 } else { (m.next + 100) as u128 };
                    let before = m.peers.clone();
                    let allow = m.logins.get(&login).is_some_and(|l| l.2
                        && global.is_none_or(|cap| before.len() < cap)
                        && per_user.is_none_or(|cap| before.values().filter(|p| p.1 == l.0).count() < cap))
                        && !m.uuids.contains(&uuid) && !before.keys().any(|k| k.0 == connection);
                    let (key,effects) = core.join(login,connection,uuid,limits);
                    prop_assert_eq!(key.is_some(), allow);
                    if let Some(key) = key {
                        prop_assert_eq!(key, Key { connection, generation: m.next });
                        let user = m.logins[&login].0;
                        m.peers.insert((connection,m.next),(login,user,uuid));
                        m.next += 1;
                        m.uuids.insert(uuid);
                        handles.push(key);
                        prop_assert_eq!(&effects[0], &Effect::AssignedId { target:key, uuid });
                        m.check_lists(&effects[1..],user,BTreeSet::new());
                    } else { prop_assert!(effects.is_empty()); }
                }
                2 => {
                    let key = handles.get(a as usize % (handles.len()+1)).copied()
                        .unwrap_or(Key { connection:b, generation:usize::MAX });
                    let removed = m.peers.remove(&(key.connection,key.generation));
                    let effects = core.leave(key);
                    if let Some((_,user,_)) = removed {
                        m.check_lists(&effects,user,BTreeSet::from([(key.connection,key.generation)]));
                    } else { prop_assert!(effects.is_empty()); }
                }
                3 | 4 => {
                    let login = a as usize % (m.logins.len()+1);
                    let user = if op == 3 { m.logins.get(&login).map(|l| l.0) } else { Some(a%4) };
                    let doomed: BTreeSet<_> = m.peers.iter().filter(|(_,p)| if op==3 {p.0==login} else {Some(p.1)==user})
                        .map(|(k,_)| *k).collect();
                    m.peers.retain(|k,_| !doomed.contains(k));
                    for (i,l) in &mut m.logins { if (op==3 && *i==login) || (op==4 && Some(l.0)==user) {l.2=false;} }
                    let effects = if op==3 {core.logout(login)} else {core.revoke(user.unwrap())};
                    if doomed.is_empty() {prop_assert!(effects.is_empty());}
                    else {m.check_lists(&effects,user.unwrap(),doomed);}
                }
                _ => {
                    let sender = handles.get(a as usize % (handles.len()+1)).copied()
                        .unwrap_or(Key { connection:a, generation:usize::MAX });
                    let kind = [Kind::Offer,Kind::Answer,Kind::IceCandidate,Kind::Unknown][b as usize%4];
                    let target_uuid = if flag { b as u128 } else { (b+100) as u128 };
                    let expected = m.peers.get(&(sender.connection,sender.generation)).and_then(|origin|
                        m.peers.iter().find(|(_,p)| p.1==origin.1 && p.2==target_uuid && kind!=Kind::Unknown).map(|(k,_)| *k));
                    let got = core.route(sender,target_uuid,kind,a);
                    prop_assert_eq!(got.map(|d| (d.target.connection,d.target.generation)),expected);
                    if let Some(d)=got {prop_assert_eq!((d.sender,d.kind,d.payload),(sender,kind,a));deliveries.push(d);}
                }
            }
            m.check(&core);
            for d in &deliveries {
                let expected = m.peers.get(&(d.sender.connection,d.sender.generation)).zip(m.peers.get(&(d.target.connection,d.target.generation)))
                    .is_some_and(|(a,b)| a.1==b.1 && d.kind!=Kind::Unknown);
                prop_assert_eq!(core.delivery_is_current(d), expected);
            }
        }
    }

    #[test]
    fn token_sequences(rate in any::<u32>(), start in any::<u64>(), times in prop::collection::vec(any::<u64>(), 1..180)) {
        let mut bucket = Bucket::new(rate,start);
        let mut credit = rate as u128 * 1000;
        let mut last = start;
        for now in times {
            if rate != 0 && now > last {
                credit = (credit + (now-last) as u128 * rate as u128).min(rate as u128*1000);
                last = now;
            }
            let allowed = rate==0 || credit>=1000;
            if rate!=0 && allowed {credit-=1000;}
            prop_assert_eq!(bucket.consume(now),allowed);
            prop_assert_eq!(bucket.available_millitokens() as u128,credit);
            prop_assert_eq!(bucket.last_ms(),last);
        }
    }

    #[test]
    fn token_fractional_steps(rate in 0u32..128, steps in prop::collection::vec(-1000i16..1001, 1..240)) {
        let mut bucket = Bucket::new(rate, 2000);
        let mut now = 2000u64;
        let mut last = now;
        let mut credit = rate as u128 * 1000;
        for step in steps {
            now = now.saturating_add_signed(step as i64);
            if rate != 0 && now > last {
                credit = (credit + (now-last) as u128 * rate as u128).min(rate as u128*1000);
                last = now;
            }
            let allowed = rate==0 || credit>=1000;
            if rate!=0 && allowed {credit-=1000;}
            prop_assert_eq!(bucket.consume(now),allowed);
            prop_assert_eq!(bucket.available_millitokens() as u128,credit);
            prop_assert_eq!(bucket.last_ms(),last);
        }
    }

}
