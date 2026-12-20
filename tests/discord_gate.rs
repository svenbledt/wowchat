use std::time::{Duration, Instant};

use wowchat::discord::gate::{Opened, ReadyGate};

#[test]
fn opens_once_every_guild_arrived() {
    let t = Instant::now();
    let mut gate = ReadyGate::default();
    gate.on_ready([1, 2], t);
    assert_eq!(gate.poll(t), None);
    gate.on_guild(1);
    assert_eq!(gate.poll(t), None);
    gate.on_guild(2);
    assert_eq!(gate.poll(t), Some(Opened::AllGuilds));
    assert!(gate.is_open());
    assert_eq!(gate.poll(t), None, "opens once per Ready");
}

#[test]
fn opens_at_the_deadline_when_a_guild_never_arrives() {
    let t = Instant::now();
    let mut gate = ReadyGate::default();
    gate.on_ready([1, 2], t);
    gate.on_guild(1);
    assert_eq!(gate.poll(t + Duration::from_secs(9)), None);
    assert_eq!(gate.deadline(), Some(t + Duration::from_secs(10)));
    assert_eq!(
        gate.poll(t + Duration::from_secs(10)),
        Some(Opened::TimedOut { missing: 1 })
    );
    assert!(gate.is_open());
    assert_eq!(gate.deadline(), None);
}

#[test]
fn a_new_ready_closes_it_until_its_guilds_arrive() {
    let t = Instant::now();
    let mut gate = ReadyGate::default();
    gate.on_ready([1], t);
    gate.on_guild(1);
    assert!(gate.poll(t).is_some());
    gate.on_ready([1], t);
    assert!(!gate.is_open());
    gate.on_guild(1);
    assert_eq!(gate.poll(t), Some(Opened::AllGuilds));
}

#[test]
fn stays_shut_before_any_ready() {
    let mut gate = ReadyGate::default();
    gate.on_guild(1);
    assert_eq!(gate.poll(Instant::now()), None);
    assert_eq!(gate.deadline(), None);
}
