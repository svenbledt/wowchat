use serde_json::{Value, json};
use twilight_model::application::interaction::Interaction;
use wowchat::discord::commands::{self, Kind};

#[test]
fn definitions_match_scala() {
    let defs: Vec<Value> = commands::definitions()
        .iter()
        .map(|c| serde_json::to_value(c).unwrap_or_default())
        .collect();
    let names: Vec<&str> = defs.iter().filter_map(|d| d["name"].as_str()).collect();
    assert_eq!(names, ["who", "online", "gmotd"]);
    assert_eq!(
        defs[0]["description"],
        json!("Look up a player, or list online guild members when no name is given")
    );
    let name = &defs[0]["options"][0];
    assert_eq!(name["name"], json!("name"));
    assert_eq!(name["description"], json!("Character name"));
    assert_eq!(name["type"], json!(3));
    assert_eq!(name["max_length"], json!(16));
    assert_eq!(name["autocomplete"], json!(true));
    assert_eq!(
        name.get("required").cloned().unwrap_or(json!(false)),
        json!(false)
    );
    assert_eq!(defs[1]["description"], json!("List online guild members"));
    assert_eq!(defs[2]["description"], json!("Show the guild message of the day"));
}

fn interaction(kind: u8, data: &Value) -> Interaction {
    let v = json!({
        "id": "100",
        "application_id": "200",
        "type": kind,
        "token": "tok",
        "version": 1,
        "guild_id": "300",
        "channel": {"id": "400", "type": 0, "name": "General"},
        "channel_id": "400",
        "data": data,
        "entitlements": [],
        "authorizing_integration_owners": {},
        "attachment_size_limit": 8_388_608,
    });
    match serde_json::from_value(v) {
        Ok(i) => i,
        Err(e) => panic!("interaction: {e}"),
    }
}

#[test]
fn slash_command_is_read() {
    let i = interaction(
        2,
        &json!({"id": "5", "name": "who", "type": 1, "options": [{"name": "name", "type": 3, "value": " Faust "}]}),
    );
    let c = commands::to_slash(&i).unwrap();
    assert_eq!(
        (c.id, c.app_id, c.token.as_str(), c.guild),
        (100, 200, "tok", Some(300))
    );
    assert_eq!(c.channel_name.as_deref(), Some("general"));
    assert_eq!(
        (c.name.as_str(), c.option.as_deref(), c.kind),
        ("who", Some("Faust"), Kind::Run)
    );
}

#[test]
fn autocomplete_is_read() {
    let i = interaction(
        4,
        &json!({"id": "5", "name": "who", "type": 1, "options": [{"name": "name", "type": 3, "value": "fa", "focused": true}]}),
    );
    let c = commands::to_slash(&i).unwrap();
    assert_eq!((c.kind, c.option.as_deref()), (Kind::Autocomplete, Some("fa")));
}

#[test]
fn refresh_button_is_read() {
    let i = interaction(
        3,
        &json!({"custom_id": commands::REFRESH_ONLINE, "component_type": 2}),
    );
    let c = commands::to_slash(&i).unwrap();
    assert_eq!((c.kind, c.name.as_str()), (Kind::Refresh, "online"));
}
