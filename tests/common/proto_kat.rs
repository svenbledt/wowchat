//! Runs a `packets_<exp>.json` fixture (tools/kat) through one expansion's `Protocol`.

use serde_json::Value;
use wowchat::config::Expansion;
use wowchat::game::guild::GuildSnapshot;
use wowchat::game::opcodes::{self, Op};
use wowchat::game::proto::{AuthInput, ParsedChat, Protocol, for_expansion};

use super::{field, fixture, hex, unhex};

fn u(v: &Value) -> u64 {
    v.as_u64().unwrap()
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap()
}

/// The bridge (TBC-numbered) chat type for a Scala chat type of that expansion.
pub fn bridge_tp(e: Expansion, v: &Value) -> u8 {
    opcodes::from_wire(e, u8::try_from(u(v)).unwrap()).unwrap()
}

pub fn auth_sessions(e: Expansion, file: &str) {
    let p = for_expansion(e);
    let vectors = fixture(file);
    assert_ne!(vectors.as_array().unwrap().len(), 0);
    for v in vectors.as_array().unwrap() {
        let key: [u8; 40] = field(v, "session_key").try_into().unwrap();
        let challenge = field(v, "challenge");
        let body = p
            .auth_session(&AuthInput {
                account: s(&v["account"]).as_bytes(),
                build: u16::try_from(u(&v["build"])).unwrap(),
                realm_id: u32::try_from(u(&v["realm_id"])).unwrap(),
                challenge: &challenge,
                client_seed: u32::try_from(u(&v["client_seed"])).unwrap(),
                session_key: &key,
            })
            .unwrap();
        assert_eq!(hex(&body), s(&v["body"]), "{file} {}", v["account"]);
        assert_eq!(
            opcodes::id(e, Op::CmsgAuthChallenge),
            Some(u16::try_from(u(&v["opcode"])).unwrap())
        );
        assert_eq!(
            opcodes::id(e, Op::SmsgAuthChallenge),
            Some(u16::try_from(u(&v["challenge_opcode"])).unwrap())
        );
    }
}

fn build_op(name: &str) -> Op {
    match name {
        "player_login" => Op::CmsgPlayerLogin,
        "join_channel" => Op::CmsgJoinChannel,
        "name_query" => Op::CmsgNameQuery,
        "who" => Op::CmsgWho,
        "guild_query" => Op::CmsgGuildQuery,
        "guild_roster" => Op::CmsgGuildRoster,
        "wow_connection" => Op::WowConnection,
        other => panic!("no build vector kind {other}"),
    }
}

/// Every build vector; returns how many ran.
pub fn builds(e: Expansion, file: &str) -> usize {
    let p = for_expansion(e);
    let d = fixture(file);
    let vectors = d["build"].as_array().unwrap();
    for b in vectors {
        let name = s(&b["name"]);
        let a = &b["args"];
        let (opcode, body) = if name.starts_with("chat_") {
            let sent = p.build_chat(
                bridge_tp(e, &a["tp"]),
                i32::try_from(a["lang"].as_i64().unwrap()).unwrap(),
                s(&a["message"]),
                a["target"].as_str(),
            );
            let Some(out) = sent else {
                assert!(b["body"].is_null(), "{file} {name}: Scala sends it");
                continue;
            };
            out
        } else {
            let body = match name {
                "player_login" => p.player_login(u(&a["guid"])),
                "join_channel" => p.join_channel(u32::try_from(u(&a["id"])).unwrap(), s(&a["name"])),
                "name_query" => p.name_query(u(&a["guid"])),
                "who" => p.who(s(&a["name"])),
                "guild_query" => p.guild_query(u(&a["guild_guid"]), u(&a["self_guid"])),
                "guild_roster" => p.guild_roster(),
                "wow_connection" => p.wow_connection().unwrap(),
                other => panic!("no build vector kind {other}"),
            };
            (opcodes::id(e, build_op(name)).unwrap(), body)
        };
        assert_eq!(u64::from(opcode), u(&b["opcode"]), "{file} {name} opcode");
        assert_eq!(hex(&body), s(&b["body"]), "{file} {name} {a}");
    }
    vectors.len()
}

fn chat(e: Expansion, p: &dyn Protocol, op: Op, v: &Value, body: &[u8]) -> Option<ParsedChat> {
    let input = &v["input"];
    let routes: Vec<(u8, Option<String>)> = input["routes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (bridge_tp(e, &r["tp"]), r["channel"].as_str().map(str::to_owned)))
        .collect();
    let wants = |t: u8, c: Option<&str>| routes.iter().any(|(rt, rc)| *rt == t && rc.as_deref() == c);
    p.parse_chat(op, body, u(&input["self_guid"]), &wants)
}

fn check_chat(e: Expansion, got: Option<ParsedChat>, want: &Value, what: &str) {
    match (got, want["kind"].as_str()) {
        (None, None) => {}
        (Some(ParsedChat::Message(m)), Some("message")) => {
            assert_eq!(
                (m.tp, m.sender_guid, m.text.as_str(), m.channel.as_deref()),
                (
                    bridge_tp(e, &want["tp"]),
                    u(&want["guid"]),
                    s(&want["message"]),
                    want["channel"].as_str()
                ),
                "{what}"
            );
        }
        (Some(ParsedChat::Achievement { guid, id }), Some("achievement")) => {
            assert_eq!(
                (guid, u64::from(id)),
                (u(&want["guid"]), u(&want["id"])),
                "{what}"
            );
        }
        (got, _) => panic!("{what}: got {got:?}, want {want}"),
    }
}

/// Every parse vector; returns how many ran.
#[allow(clippy::too_many_lines)]
pub fn parses(e: Expansion, file: &str, snapshot: &dyn Fn(&Value) -> GuildSnapshot) -> usize {
    let p = for_expansion(e);
    let d = fixture(file);
    let vectors = d["parse"].as_array().unwrap();
    for v in vectors {
        let name = s(&v["name"]);
        let what = format!("{file} {name}/{}", s(&v["case"]));
        let Some(body) = v["body"].as_str().map(unhex) else {
            assert!(v["error"].is_string(), "{what}: no body and no error");
            continue;
        };
        let op = opcodes::from_id(e, u16::try_from(u(&v["opcode"])).unwrap())
            .unwrap_or_else(|| panic!("{what}: opcode not in table"));
        let want = &v["result"];
        match name {
            "auth_response" => assert_eq!(
                p.auth_result(&body).0.map(u64::from),
                want["code"].as_u64(),
                "{what}"
            ),
            "char_enum" => {
                let got = p.find_character(&body, &s(&v["input"]["character"]).to_lowercase());
                let got = got.map(|c| (c.name, c.guid, u64::from(c.race), c.guild_guid));
                let expect = want.as_object().map(|_| {
                    (
                        s(&want["name"]).to_owned(),
                        u(&want["guid"]),
                        u(&want["race"]),
                        u(&want["guild_guid"]),
                    )
                });
                assert_eq!(got, expect, "{what}");
            }
            "chat" => check_chat(e, chat(e, p.as_ref(), op, v, &body), want, &what),
            "name_query" => {
                let got = p.parse_name(&body).unwrap();
                assert_eq!(
                    (got.0, got.1.as_str(), u64::from(got.2)),
                    (u(&want["guid"]), s(&want["name"]), u(&want["char_class"])),
                    "{what}"
                );
            }
            "who" => {
                let got = p.parse_who(&body).unwrap();
                let expect = v["input"]["entries"].as_array().unwrap();
                assert_eq!(got.len(), expect.len(), "{what}");
                for (g, x) in got.iter().zip(expect) {
                    assert_eq!(
                        (
                            g.name.as_str(),
                            g.guild.as_str(),
                            u64::from(g.level),
                            u64::from(g.class),
                            u64::from(g.race),
                            u64::from(g.zone)
                        ),
                        (
                            s(&x["name"]),
                            s(&x["guild"]),
                            u(&x["level"]),
                            u(&x["class"]),
                            u(&x["race"]),
                            u(&x["zone"])
                        ),
                        "{what}"
                    );
                }
            }
            "guild_query" => {
                let (gname, ranks) = p.parse_guild_query(&body).unwrap();
                assert_eq!(gname, s(&want["name"]), "{what}");
                let expect: Vec<(u64, &str)> = want["ranks"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(k, r)| (k.parse().unwrap(), s(r)))
                    .collect();
                let got: Vec<(u64, &str)> = ranks.iter().map(|(k, r)| (u64::from(*k), r.as_str())).collect();
                assert_eq!(got, expect, "{what}");
            }
            "guild_roster" => {
                let (motd, members) = p.parse_roster(&body).unwrap();
                assert_eq!(motd, s(&want["motd"]), "{what}");
                let expect = want["members"].as_array().unwrap();
                assert_eq!(members.len(), expect.len(), "{what}");
                for ((guid, m), x) in members.iter().zip(expect) {
                    assert_eq!(
                        (
                            *guid,
                            m.name.as_str(),
                            m.online,
                            u64::from(m.class),
                            u64::from(m.level),
                            u64::from(m.zone)
                        ),
                        (
                            u(&x["guid"]),
                            s(&x["name"]),
                            x["is_online"].as_bool().unwrap(),
                            u(&x["char_class"]),
                            u(&x["level"]),
                            u(&x["zone_id"])
                        ),
                        "{what}"
                    );
                    assert!(
                        (f64::from(m.last_logoff_days) - x["last_logoff"].as_f64().unwrap()).abs() < 1e-6,
                        "{what}"
                    );
                    assert_eq!(
                        (m.public_note.as_str(), m.officer_note.as_str()),
                        (s(&x["public_note"]), s(&x["officer_note"])),
                        "{what}"
                    );
                }
            }
            "guild_event"
            | "guild_motd"
            | "guild_ranks_update"
            | "guild_invite_accept"
            | "guild_member_logged"
            | "guild_leave" => {
                let got = p.parse_guild_event(op, &body, &snapshot(&v["input"]));
                let got = got.map(|(k, m)| (k.config_key().to_owned(), m));
                let expect = want.as_object().map(|_| {
                    let m = want["messages"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|x| s(x).to_owned())
                        .collect::<Vec<_>>();
                    (s(&want["kind"]).to_owned(), m)
                });
                assert_eq!(got, expect, "{what}");
            }
            "motd" => {
                let expect: Vec<&str> = want["lines"].as_array().unwrap().iter().map(s).collect();
                assert_eq!(p.parse_motd(&body), expect, "{what}");
            }
            "notification" => assert_eq!(
                p.parse_notification(&body).as_deref(),
                Some(s(&want["text"])),
                "{what}"
            ),
            "invalidate" => assert_eq!(p.parse_invalidate(&body), Some(u(&want["guid"])), "{what}"),
            other => panic!("{what}: no parse vector kind {other}"),
        }
    }
    vectors.len()
}

/// The body of one parse vector, by name and case.
pub fn parse_body(file: &str, name: &str, case: &str) -> Vec<u8> {
    let d = fixture(file);
    let v = d["parse"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["name"] == name && v["case"] == case)
        .unwrap_or_else(|| panic!("{file}: no {name}/{case}"));
    unhex(s(&v["body"]))
}

/// One parse vector's result as text, for comparing a cut body with the whole one.
pub fn parse_debug(e: Expansion, p: &dyn Protocol, v: &Value, body: &[u8]) -> Option<String> {
    let op = opcodes::from_id(e, u16::try_from(u(&v["opcode"])).unwrap()).unwrap();
    let snapshot = GuildSnapshot::default();
    match s(&v["name"]) {
        "char_enum" => p
            .find_character(body, &s(&v["input"]["character"]).to_lowercase())
            .map(|c| format!("{c:?}")),
        "chat" => chat(e, p, op, v, body).map(|c| format!("{c:?}")),
        "name_query" => p.parse_name(body).map(|c| format!("{c:?}")),
        "who" => p.parse_who(body).map(|c| format!("{c:?}")),
        "guild_query" => p.parse_guild_query(body).map(|c| format!("{c:?}")),
        "guild_roster" => p.parse_roster(body).map(|c| format!("{c:?}")),
        "notification" => p.parse_notification(body),
        "invalidate" => p.parse_invalidate(body).map(|c| format!("{c:?}")),
        _ => p.parse_guild_event(op, body, &snapshot).map(|c| format!("{c:?}")),
    }
}

/// Every parse vector cut short gives `None` or the whole body's answer, never another one.
pub fn cut_bodies_never_mislead(e: Expansion, file: &str, skip: &[&str]) -> usize {
    let p = for_expansion(e);
    let d = fixture(file);
    let mut cuts = 0;
    for v in d["parse"].as_array().unwrap() {
        let Some(body) = v["body"].as_str().map(unhex) else {
            continue;
        };
        if skip.contains(&s(&v["name"])) {
            continue;
        }
        let whole = parse_debug(e, p.as_ref(), v, &body);
        for n in 0..body.len() {
            let got = parse_debug(e, p.as_ref(), v, &body[..n]);
            assert!(
                got.is_none() || got == whole,
                "{file} {}/{} cut at {n}: {got:?}",
                v["name"],
                v["case"]
            );
            cuts += 1;
        }
    }
    cuts
}
