//! The Docker health check reads the age of the heartbeat file the session touches.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use wowchat::health::{Heartbeat, MAX_AGE, is_fresh};

fn temp_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("wowchat-health-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("heartbeat")
}

#[test]
fn fresh_heartbeat_is_healthy() {
    let path = temp_path("fresh");
    Heartbeat::new(path.clone()).beat(Instant::now());
    assert!(is_fresh(&path, MAX_AGE, SystemTime::now()));
}

#[test]
fn stale_heartbeat_is_unhealthy() {
    let path = temp_path("stale");
    Heartbeat::new(path.clone()).beat(Instant::now());
    let later = SystemTime::now() + Duration::from_secs(121);
    assert_eq!(MAX_AGE, Duration::from_secs(120));
    assert!(!is_fresh(&path, MAX_AGE, later));
    assert!(is_fresh(
        &path,
        MAX_AGE,
        SystemTime::now() + Duration::from_secs(119)
    ));
}

#[test]
fn missing_heartbeat_is_unhealthy() {
    let path = temp_path("missing");
    let _ = std::fs::remove_file(&path);
    assert!(!is_fresh(&path, MAX_AGE, SystemTime::now()));
}

#[test]
fn beats_are_throttled() {
    let path = temp_path("throttle");
    let mut hb = Heartbeat::new(path.clone());
    let start = Instant::now();
    hb.beat(start);
    std::fs::remove_file(&path).unwrap();
    hb.beat(start + Duration::from_secs(5));
    assert!(!path.exists(), "a beat 5 s after the last one writes nothing");
    hb.beat(start + Duration::from_secs(11));
    assert!(path.exists(), "a beat 10 s or more later writes again");
}

#[test]
fn unwritable_heartbeat_does_not_fail() {
    let path = std::env::temp_dir()
        .join("wowchat-no-such-dir-4711")
        .join("heartbeat");
    let mut hb = Heartbeat::new(path.clone());
    hb.beat(Instant::now());
    hb.beat(Instant::now() + Duration::from_secs(20));
    assert!(!is_fresh(&path, MAX_AGE, SystemTime::now()));
}
