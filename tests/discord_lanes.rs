use wowchat::discord::commands::CommandReply;
use wowchat::discord::{DiscordCommand, Lane, lane};

#[test]
fn slow_rest_calls_do_not_hold_up_interaction_replies() {
    let respond = DiscordCommand::Respond {
        id: 1,
        app_id: 2,
        token: "t".into(),
        reply: CommandReply::Defer,
    };
    assert_eq!(lane(&respond), Lane::Interaction);
    let add = DiscordCommand::AddRole {
        guild_id: 1,
        user_id: 2,
        role_id: 3,
        role_name: "r".into(),
        user_name: "u".into(),
        character: "c".into(),
    };
    assert_eq!(lane(&add), Lane::Roles);
    assert_eq!(
        lane(&DiscordCommand::Post {
            channel_id: 1,
            text: "x".into()
        }),
        Lane::Main
    );
    assert_eq!(lane(&DiscordCommand::Presence("x".into())), Lane::Main);
}
