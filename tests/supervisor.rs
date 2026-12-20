use std::time::Duration;

use wowchat::supervisor::Backoff;

#[test]
fn backoff_disconnect_is_10s() {
    assert_eq!(Backoff::default().on_disconnect(), Duration::from_secs(10));
}

#[test]
fn backoff_refused_doubles_and_caps() {
    let mut b = Backoff::default();
    let s: Vec<u64> = (0..8).map(|_| b.on_refused().as_secs()).collect();
    assert_eq!(s, vec![60, 120, 240, 480, 960, 1800, 1800, 1800]);
    b.on_connected();
    assert_eq!(b.on_refused(), Duration::from_secs(60));
}

#[tokio::test]
async fn shutdown_sends_logout_and_exits_within_5s() {
    use std::sync::Arc;
    use tokio::io::AsyncReadExt as _;
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;
    use wowchat::game::{GameEvent, run_session};
    use wowchat::realm::RealmSession;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut header = [0u8; 6];
        sock.read_exact(&mut header).await.unwrap();
        header
    });
    let vars = [
        ("DISCORD_TOKEN", "t"),
        ("WOW_ACCOUNT", "a"),
        ("WOW_PASSWORD", "p"),
        ("WOW_CHARACTER", "c"),
        ("WOW_REALMLIST", "h"),
        ("WOW_REALM", "r"),
        ("WOW_VERSION", "3.3.5"),
    ];
    let cfg = wowchat::config::load(None, &|k| {
        vars.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned())
    })
    .unwrap();
    let realm = RealmSession {
        host: "127.0.0.1".into(),
        port,
        realm_name: "r".into(),
        realm_id: 1,
        session_key: [0; 40],
    };
    let (events_tx, mut events_rx) = mpsc::channel(16);
    let (_commands_tx, mut commands_rx) = mpsc::channel(16);
    let shutdown = CancellationToken::new();
    let stop = shutdown.clone();
    tokio::spawn(async move {
        if let Some(GameEvent::Connected { .. }) = events_rx.recv().await {
            stop.cancel();
        }
    });
    let started = std::time::Instant::now();
    let result = run_session(Arc::new(cfg), realm, events_tx, &mut commands_rx, &shutdown).await;
    assert!(result.is_ok());
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(server.await.unwrap(), [0x00, 0x04, 0x4B, 0x00, 0x00, 0x00]);
}

#[tokio::test(start_paused = true)]
async fn silent_server_is_dropped_after_60s_despite_pings() {
    use std::sync::Arc;
    use tokio::io::AsyncReadExt as _;
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;
    use wowchat::game::{SessionError, run_session};
    use wowchat::realm::RealmSession;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut sink = vec![0u8; 4096];
        while sock.read(&mut sink).await.unwrap_or(0) > 0 {}
    });
    let vars = [
        ("DISCORD_TOKEN", "t"),
        ("WOW_ACCOUNT", "a"),
        ("WOW_PASSWORD", "p"),
        ("WOW_CHARACTER", "c"),
        ("WOW_REALMLIST", "h"),
        ("WOW_REALM", "r"),
        ("WOW_VERSION", "3.3.5"),
    ];
    let cfg = wowchat::config::load(None, &|k| {
        vars.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned())
    })
    .unwrap();
    let realm = RealmSession {
        host: "127.0.0.1".into(),
        port,
        realm_name: "r".into(),
        realm_id: 1,
        session_key: [0; 40],
    };
    let (events_tx, _events_rx) = mpsc::channel(16);
    let (_commands_tx, mut commands_rx) = mpsc::channel(16);
    let shutdown = CancellationToken::new();
    let started = tokio::time::Instant::now();
    let run = run_session(Arc::new(cfg), realm, events_tx, &mut commands_rx, &shutdown);
    let result = tokio::time::timeout(Duration::from_secs(300), run)
        .await
        .expect("session never noticed the silence");
    assert!(matches!(result, Err(SessionError::Disconnected(_))));
    assert!(
        started.elapsed() < Duration::from_secs(70),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn shutdown_during_game_connect_returns_at_once() {
    use std::sync::Arc;
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;
    use wowchat::game::run_session;
    use wowchat::realm::RealmSession;

    let vars = [
        ("DISCORD_TOKEN", "t"),
        ("WOW_ACCOUNT", "a"),
        ("WOW_PASSWORD", "p"),
        ("WOW_CHARACTER", "c"),
        ("WOW_REALMLIST", "h"),
        ("WOW_REALM", "r"),
        ("WOW_VERSION", "3.3.5"),
    ];
    let Ok(cfg) = wowchat::config::load(None, &|k| {
        vars.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned())
    }) else {
        panic!("config")
    };
    // 192.0.2.0/24 is TEST-NET-1: never routed, so the connect hangs until cancelled.
    let realm = RealmSession {
        host: "192.0.2.1".into(),
        port: 8085,
        realm_name: "r".into(),
        realm_id: 1,
        session_key: [0; 40],
    };
    let (events_tx, _events_rx) = mpsc::channel(16);
    let (_commands_tx, mut commands_rx) = mpsc::channel(16);
    let shutdown = CancellationToken::new();
    let stopper = shutdown.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        stopper.cancel();
    });
    let started = std::time::Instant::now();
    let result = run_session(Arc::new(cfg), realm, events_tx, &mut commands_rx, &shutdown).await;
    assert!(result.is_ok(), "{:?}", result.err().map(|e| e.to_string()));
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}
