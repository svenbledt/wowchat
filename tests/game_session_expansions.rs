//! `run_session` against a scripted world server, once per expansion.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{fixture, unhex};
use serde_json::Value;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use wowchat::config::{Config, Expansion};
use wowchat::crypto::header::{BasicCrypt, HeaderCrypt, MopCrypt, TbcCrypt, WotlkCrypt};
use wowchat::game::opcodes::{self, Op};
use wowchat::game::proto::{AuthInput, ParsedChat, for_expansion};
use wowchat::game::{GameEvent, run_session_with};
use wowchat::health::Heartbeat;
use wowchat::realm::RealmSession;

/// What the server says, in order, once the client's auth session has arrived.
#[derive(Clone)]
struct Script {
    session_key: [u8; 40],
    challenge: Vec<u8>,
    auth_ok: Vec<u8>,
    char_enum: Vec<u8>,
    chat: Vec<u8>,
    name: Vec<u8>,
    text: String,
}

fn parse_vector(d: &Value, name: &str, case: &str) -> Vec<u8> {
    let v = d["parse"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == name && v["case"] == case)
        .unwrap();
    unhex(v["body"].as_str().unwrap())
}

fn from_fixtures(exp: &str, auth_ok_case: &str) -> Script {
    let d = fixture(&format!("packets_{exp}"));
    let a = &fixture(&format!("auth_session_{exp}"))[0];
    let chat = d["parse"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == "chat" && v["case"] == "guild")
        .unwrap();
    Script {
        session_key: unhex(a["session_key"].as_str().unwrap()).try_into().unwrap(),
        challenge: unhex(a["challenge"].as_str().unwrap()),
        auth_ok: parse_vector(&d, "auth_response", auth_ok_case),
        char_enum: parse_vector(&d, "char_enum", "found"),
        chat: unhex(chat["body"].as_str().unwrap()),
        name: parse_vector(&d, "name_query", "known"),
        text: chat["result"]["message"].as_str().unwrap().to_owned(),
    }
}

fn wotlk() -> Script {
    let mut challenge = 1u32.to_le_bytes().to_vec();
    challenge.extend_from_slice(&0x1234_5678u32.to_be_bytes());
    challenge.extend_from_slice(&[3; 32]);
    let mut char_enum = vec![1];
    char_enum.extend_from_slice(&0x77u64.to_le_bytes());
    char_enum.extend_from_slice(b"Testbot\0");
    char_enum.push(1);
    char_enum.extend_from_slice(&[0; 8 + 4 + 4 + 12]);
    char_enum.extend_from_slice(&5u32.to_le_bytes());
    let mut chat = vec![0x04];
    chat.extend_from_slice(&7i32.to_le_bytes());
    chat.extend_from_slice(&0x42u64.to_le_bytes());
    chat.extend_from_slice(&[0; 4]);
    chat.extend_from_slice(&0x42u64.to_le_bytes());
    chat.extend_from_slice(&12i32.to_le_bytes());
    chat.extend_from_slice(b"hello guild\0\0");
    let mut name = vec![0x01, 0x42, 0];
    name.extend_from_slice(b"Somebody\0\0");
    name.extend_from_slice(&[1, 0, 8]);
    Script {
        session_key: [7; 40],
        challenge,
        auth_ok: vec![0x0C],
        char_enum,
        chat,
        name,
        text: "hello guild".into(),
    }
}

fn config(version: &str) -> Config {
    let vars = [
        ("DISCORD_TOKEN", "t"),
        ("WOW_ACCOUNT", "testbot"),
        ("WOW_PASSWORD", "p"),
        ("WOW_CHARACTER", "Testbot"),
        ("WOW_REALMLIST", "h"),
        ("WOW_REALM", "r"),
        ("WOW_VERSION", version),
        ("GUILD_CHAT_CHANNEL_ID", "guild-chat"),
    ];
    wowchat::config::load(None, &|k| {
        vars.iter().find(|(n, _)| *n == k).map(|(_, v)| (*v).to_owned())
    })
    .unwrap()
}

/// The server's half of the header crypt: Vanilla and TBC invert `decrypt` with `encrypt`,
/// the RC4 schemes send with the server stream, which the client's `decrypt` holds.
struct Server {
    e: Expansion,
    crypt: Box<dyn HeaderCrypt>,
    sock: TcpStream,
}

impl Server {
    fn mop(&self) -> bool {
        self.e == Expansion::Mop
    }

    async fn send(&mut self, op: Op, body: &[u8]) {
        let id = opcodes::id(self.e, op).unwrap();
        let len = body.len();
        let mut h = if self.mop() && self.crypt.is_init() {
            ((u32::try_from(len).unwrap() << 13) | u32::from(id)).to_le_bytes()
        } else {
            let size = u16::try_from(len + 2).unwrap();
            let size = if self.mop() {
                size.to_le_bytes()
            } else {
                size.to_be_bytes()
            };
            [size[0], size[1], id.to_le_bytes()[0], id.to_le_bytes()[1]]
        };
        match self.e {
            Expansion::Vanilla | Expansion::Tbc => self.crypt.encrypt(&mut h),
            _ => self.crypt.decrypt(&mut h),
        }
        self.sock.write_all(&h).await.unwrap();
        self.sock.write_all(body).await.unwrap();
    }

    /// One encrypted client packet: the inverse of the stream `send` does not use.
    async fn recv(&mut self) -> (Op, Vec<u8>) {
        let mut h = [0u8; 6];
        let h = if self.mop() { &mut h[..4] } else { &mut h[..] };
        self.sock.read_exact(h).await.unwrap();
        match self.e {
            Expansion::Vanilla | Expansion::Tbc => self.crypt.decrypt(h),
            _ => self.crypt.encrypt(h),
        }
        let (id, len) = if self.mop() {
            let raw = u32::from_le_bytes(h[..4].try_into().unwrap());
            (
                u16::try_from(raw & 0x1FFF).unwrap(),
                usize::try_from(raw >> 13).unwrap(),
            )
        } else {
            (
                u16::from_le_bytes([h[2], h[3]]),
                usize::from(u16::from_be_bytes([h[0], h[1]])) - 4,
            )
        };
        let mut body = vec![0; len];
        self.sock.read_exact(&mut body).await.unwrap();
        (opcodes::from_id(self.e, id).unwrap(), body)
    }

    /// Reads client packets up to `op` and checks its body; pings, keep-alives and the like pass.
    async fn expect(&mut self, op: Op, body: &[u8]) {
        loop {
            let (got, got_body) = self.recv().await;
            if got == op {
                assert_eq!(got_body, body, "{:?} {op:?} body", self.e);
                return;
            }
            assert!(
                matches!(got, Op::CmsgPing | Op::CmsgKeepAlive | Op::CmsgTimeSyncResp),
                "{:?}: {got:?} while waiting for {op:?}",
                self.e
            );
        }
    }

    /// One plain client packet (before the crypt is set up).
    async fn recv_plain(&mut self) -> (u16, Vec<u8>) {
        let mut h = [0u8; 4];
        self.sock.read_exact(&mut h).await.unwrap();
        let size = if self.mop() {
            u16::from_le_bytes([h[0], h[1]])
        } else {
            u16::from_be_bytes([h[0], h[1]])
        };
        let mut body = vec![0; usize::from(size) - 2];
        self.sock.read_exact(&mut body).await.unwrap();
        (u16::from_le_bytes([h[2], h[3]]), body)
    }
}

/// Where each auth session puts the random client seed (`u32 BE`).
fn client_seed(e: Expansion, body: &[u8], account_len: usize) -> u32 {
    let at = match e {
        Expansion::Vanilla | Expansion::Tbc => 2 + 4 + 4 + account_len + 1,
        Expansion::Wotlk => 2 + 4 + 4 + account_len + 1 + 4,
        Expansion::Cataclysm => 43,
        Expansion::Mop => 20,
    };
    u32::from_be_bytes(body[at..at + 4].try_into().unwrap())
}

/// The world server's side: each answer goes out once the client's request for it has arrived.
async fn serve(e: Expansion, script: Script, cfg: Arc<Config>, listener: tokio::net::TcpListener) {
    let key = script.session_key;
    let (sock, _) = listener.accept().await.unwrap();
    let crypt: Box<dyn HeaderCrypt> = match e {
        Expansion::Vanilla => Box::new(BasicCrypt::default()),
        Expansion::Tbc => Box::new(TbcCrypt::default()),
        Expansion::Wotlk | Expansion::Cataclysm => Box::new(WotlkCrypt::default()),
        Expansion::Mop => Box::new(MopCrypt::default()),
    };
    let mut s = Server { e, crypt, sock };
    if matches!(e, Expansion::Cataclysm | Expansion::Mop) {
        s.send(
            Op::WowConnection,
            b"WORLD OF WARCRAFT CONNECTION - SERVER TO CLIENT\0",
        )
        .await;
        let (id, body) = s.recv_plain().await;
        assert_eq!(
            Some(id),
            opcodes::id(e, Op::WowConnection),
            "{e:?} connection reply"
        );
        assert_eq!(body, b"RLD OF WARCRAFT CONNECTION - CLIENT TO SERVER\0");
    }
    s.send(Op::SmsgAuthChallenge, &script.challenge).await;
    let (id, auth) = s.recv_plain().await;
    assert_eq!(
        Some(id),
        opcodes::id(e, Op::CmsgAuthChallenge),
        "{e:?} auth session opcode"
    );
    let wow = &cfg.wow;
    let expected = for_expansion(e)
        .auth_session(&AuthInput {
            account: &wow.account,
            build: wow.game_build,
            realm_id: 1,
            challenge: &script.challenge,
            client_seed: client_seed(e, &auth, wow.account.len()),
            session_key: &key,
        })
        .unwrap();
    assert_eq!(auth, expected.to_vec(), "{e:?} auth session");
    s.crypt.init(&key);
    let proto = for_expansion(e);
    s.send(Op::SmsgAuthResponse, &script.auth_ok).await;
    s.expect(Op::CmsgCharEnum, &[]).await;
    s.send(Op::SmsgCharEnum, &script.char_enum).await;
    let me = proto.find_character(&script.char_enum, "testbot").unwrap();
    s.expect(Op::CmsgPlayerLogin, &proto.player_login(me.guid)).await;
    s.send(Op::SmsgLoginVerifyWorld, &[0; 20]).await;
    if me.guild_guid != 0 {
        s.expect(Op::CmsgGuildQuery, &proto.guild_query(me.guild_guid, me.guid))
            .await;
        s.expect(Op::CmsgGuildRoster, &proto.guild_roster()).await;
    }
    s.send(Op::SmsgMessagechat, &script.chat).await;
    let Some(ParsedChat::Message(m)) = proto.parse_chat(Op::SmsgMessagechat, &script.chat, 0, &|_, _| true)
    else {
        panic!("{e:?}: the scripted chat line does not parse");
    };
    s.expect(Op::CmsgNameQuery, &proto.name_query(m.sender_guid))
        .await;
    s.send(Op::SmsgNameQuery, &script.name).await;
    let _ = tokio::io::copy(&mut s.sock, &mut tokio::io::sink()).await;
}

async fn logs_in(e: Expansion, version: &str, script: Script) {
    let cfg = Arc::new(config(version));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let key = script.session_key;
    let server = tokio::spawn(serve(e, script.clone(), Arc::clone(&cfg), listener));
    let realm = RealmSession {
        host: "127.0.0.1".into(),
        port,
        realm_name: "r".into(),
        realm_id: 1,
        session_key: key,
    };
    let (events_tx, mut events_rx) = mpsc::channel(64);
    let (_commands_tx, mut commands_rx) = mpsc::channel(4);
    let shutdown = CancellationToken::new();
    let stop = shutdown.clone();
    let watcher = tokio::spawn(async move {
        let (mut in_world, mut chat) = (None, None);
        while let Some(ev) = events_rx.recv().await {
            match ev {
                GameEvent::InWorld { character } => in_world = Some(character),
                GameEvent::Chat(m) => {
                    chat = Some((m.sender, m.text));
                    stop.cancel();
                }
                _ => {}
            }
        }
        (in_world, chat)
    });
    let beat_path = heartbeat_path(&format!("{e:?}"));
    let mut heartbeat = Heartbeat::new(beat_path.clone());
    let run = run_session_with(
        Arc::clone(&cfg),
        realm,
        events_tx,
        &mut commands_rx,
        &shutdown,
        &mut heartbeat,
    );
    let result = tokio::time::timeout(Duration::from_secs(20), run).await;
    assert!(matches!(result, Ok(Ok(()))), "{e:?}: {result:?}");
    let (in_world, chat) = watcher.await.unwrap();
    assert_eq!(in_world.as_deref(), Some("Testbot"), "{e:?}");
    assert_eq!(chat, Some((Some("Somebody".to_owned()), script.text)), "{e:?}");
    assert!(
        beat_path.exists(),
        "{e:?}: in the world, the session beats the health heartbeat"
    );
    server.abort();
}

fn heartbeat_path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("wowchat-session-beat-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("heartbeat");
    let _ = std::fs::remove_file(&path);
    path
}

/// A server that drops the bot before it is in the world must not keep the container healthy.
#[tokio::test]
async fn no_heartbeat_before_the_world() {
    let cfg = Arc::new(config("3.3.5"));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let script = wotlk();
    let server = tokio::spawn(async move {
        let (sock, _) = listener.accept().await.unwrap();
        let mut s = Server {
            e: Expansion::Wotlk,
            crypt: Box::new(WotlkCrypt::default()),
            sock,
        };
        s.send(Op::SmsgAuthChallenge, &script.challenge).await;
        let _ = s.recv_plain().await;
    });
    let realm = RealmSession {
        host: "127.0.0.1".into(),
        port,
        realm_name: "r".into(),
        realm_id: 1,
        session_key: [7; 40],
    };
    let (events_tx, _events_rx) = mpsc::channel(64);
    let (_commands_tx, mut commands_rx) = mpsc::channel(4);
    let path = heartbeat_path("not-in-world");
    let shutdown = CancellationToken::new();
    let mut heartbeat = Heartbeat::new(path.clone());
    let run = run_session_with(cfg, realm, events_tx, &mut commands_rx, &shutdown, &mut heartbeat);
    let result = tokio::time::timeout(Duration::from_secs(20), run).await;
    assert!(matches!(result, Ok(Err(_))), "{result:?}");
    assert!(!path.exists(), "auth challenge and EOF are not a live connection");
    server.await.unwrap();
}

#[tokio::test]
async fn session_logs_in_on_vanilla() {
    logs_in(Expansion::Vanilla, "1.12.1", from_fixtures("vanilla", "ok")).await;
}

#[tokio::test]
async fn session_logs_in_on_tbc() {
    logs_in(Expansion::Tbc, "2.4.3", from_fixtures("tbc", "ok")).await;
}

#[tokio::test]
async fn session_logs_in_on_wotlk() {
    logs_in(Expansion::Wotlk, "3.3.5", wotlk()).await;
}

#[tokio::test]
async fn session_logs_in_on_cataclysm() {
    logs_in(Expansion::Cataclysm, "4.3.4", from_fixtures("cata", "long")).await;
}

#[tokio::test]
async fn session_logs_in_on_mop() {
    logs_in(Expansion::Mop, "5.4.8", from_fixtures("mop", "ok")).await;
}
