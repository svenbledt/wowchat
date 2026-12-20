//! Slash commands (CommandHandler.scala, Discord.scala `registerSlashCommands`) and their replies.

use tracing::{error, warn};
use twilight_http::Client;
use twilight_model::application::command::{
    Command, CommandOption, CommandOptionChoice, CommandOptionChoiceValue, CommandOptionType, CommandType,
};
use twilight_model::application::interaction::application_command::CommandOptionValue;
use twilight_model::application::interaction::{Interaction, InteractionData, InteractionType};
use twilight_model::channel::message::MessageFlags;
use twilight_model::http::interaction::{
    InteractionResponse, InteractionResponseData, InteractionResponseType,
};
use twilight_model::id::Id;

use super::cards::Card;
use super::send::relay_mentions;

pub const REFRESH_ONLINE: &str = "online:refresh";
const MAX_CHOICES: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Run,
    Autocomplete,
    Refresh,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlashCommand {
    pub id: u64,
    pub app_id: u64,
    pub token: String,
    pub guild: Option<u64>,
    /// Lower-cased, as `enable_commands_channels` holds names.
    pub channel_name: Option<String>,
    pub name: String,
    /// The `name` option, trimmed; for autocomplete the text typed so far.
    pub option: Option<String>,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandReply {
    Ephemeral(String),
    Defer,
    Followup(Vec<Card>),
    FollowupText(String),
    Choices(Vec<String>),
    /// A refresh: one card replaces the clicked message; several go out as new follow-ups.
    UpdateCards(Vec<Card>),
}

fn command(name: &str, description: &str, options: Vec<CommandOption>) -> Command {
    Command {
        application_id: None,
        contexts: None,
        default_member_permissions: None,
        description: description.to_owned(),
        description_localizations: None,
        #[expect(deprecated, reason = "the field must still be given")]
        dm_permission: None,
        guild_id: None,
        id: None,
        integration_types: None,
        kind: CommandType::ChatInput,
        name: name.to_owned(),
        name_localizations: None,
        nsfw: None,
        options,
        version: Id::new(1),
    }
}

/// `/who [name]`, `/online`, `/gmotd`, worded as in Scala.
#[must_use]
pub fn definitions() -> Vec<Command> {
    let name = CommandOption {
        autocomplete: Some(true),
        channel_types: None,
        choices: None,
        description: "Character name".to_owned(),
        description_localizations: None,
        file_types: None,
        kind: CommandOptionType::String,
        max_length: Some(16),
        max_value: None,
        min_length: None,
        min_value: None,
        name: "name".to_owned(),
        name_localizations: None,
        options: None,
        required: Some(false),
    };
    vec![
        command(
            "who",
            "Look up a player, or list online guild members when no name is given",
            vec![name],
        ),
        command("online", "List online guild members", Vec::new()),
        command("gmotd", "Show the guild message of the day", Vec::new()),
    ]
}

/// The parts of an interaction the bridge needs; `None` for interactions the bot did not create.
#[must_use]
pub fn to_slash(i: &Interaction) -> Option<SlashCommand> {
    let (name, option, kind) = match (&i.kind, i.data.as_ref()?) {
        (
            InteractionType::ApplicationCommand | InteractionType::ApplicationCommandAutocomplete,
            InteractionData::ApplicationCommand(d),
        ) => {
            let option = d
                .options
                .iter()
                .find(|o| o.name == "name")
                .and_then(|o| match &o.value {
                    CommandOptionValue::String(s) | CommandOptionValue::Focused(s, _) => {
                        Some(s.trim().to_owned())
                    }
                    _ => None,
                });
            let kind = if i.kind == InteractionType::ApplicationCommandAutocomplete {
                Kind::Autocomplete
            } else {
                Kind::Run
            };
            (d.name.clone(), option, kind)
        }
        (InteractionType::MessageComponent, InteractionData::MessageComponent(d))
            if d.custom_id == REFRESH_ONLINE =>
        {
            ("online".to_owned(), None, Kind::Refresh)
        }
        _ => return None,
    };
    Some(SlashCommand {
        id: i.id.get(),
        app_id: i.application_id.get(),
        token: i.token.clone(),
        guild: i.guild_id.map(Id::get),
        channel_name: i
            .channel
            .as_ref()
            .and_then(|c| c.name.as_ref())
            .map(|n| n.to_lowercase()),
        name,
        option: option.filter(|o| !o.is_empty() || kind == Kind::Autocomplete),
        kind,
    })
}

fn data() -> InteractionResponseData {
    InteractionResponseData {
        allowed_mentions: Some(relay_mentions()),
        ..InteractionResponseData::default()
    }
}

async fn respond(
    http: &Client,
    app: u64,
    id: u64,
    token: &str,
    kind: InteractionResponseType,
    data: InteractionResponseData,
) {
    let (Some(app), Some(id)) = (Id::new_checked(app), Id::new_checked(id)) else {
        return;
    };
    let response = InteractionResponse {
        kind,
        data: Some(data),
    };
    if let Err(e) = http.interaction(app).create_response(id, token, &response).await {
        error!("Discord command reply failed: {e}");
    }
}

async fn followup_cards(http: &Client, app: u64, token: &str, cards: &[Card]) {
    let Some(app) = Id::new_checked(app) else { return };
    let mentions = relay_mentions();
    let client = http.interaction(app);
    for card in cards {
        let request = client
            .create_followup(token)
            .flags(MessageFlags::IS_COMPONENTS_V2)
            .components(std::slice::from_ref(card))
            .allowed_mentions(Some(&mentions));
        if let Err(e) = request.await {
            error!("Discord command follow-up failed: {e}");
        }
    }
}

/// Executes one reply; replies to one interaction arrive in order.
pub async fn reply(http: &Client, app: u64, id: u64, token: &str, reply: CommandReply) {
    match reply {
        CommandReply::Ephemeral(text) => {
            let d = InteractionResponseData {
                content: Some(text),
                flags: Some(MessageFlags::EPHEMERAL),
                ..data()
            };
            respond(
                http,
                app,
                id,
                token,
                InteractionResponseType::ChannelMessageWithSource,
                d,
            )
            .await;
        }
        CommandReply::Defer => {
            respond(
                http,
                app,
                id,
                token,
                InteractionResponseType::DeferredChannelMessageWithSource,
                data(),
            )
            .await;
        }
        CommandReply::Followup(cards) => followup_cards(http, app, token, &cards).await,
        CommandReply::FollowupText(text) => {
            let Some(app) = Id::new_checked(app) else { return };
            let mentions = relay_mentions();
            let client = http.interaction(app);
            let request = client
                .create_followup(token)
                .content(&text)
                .allowed_mentions(Some(&mentions));
            if let Err(e) = request.await {
                error!("Discord command follow-up failed: {e}");
            }
        }
        CommandReply::Choices(names) => {
            let choices = names
                .into_iter()
                .take(MAX_CHOICES)
                .map(|n| CommandOptionChoice {
                    name: n.clone(),
                    name_localizations: None,
                    value: CommandOptionChoiceValue::String(n),
                })
                .collect();
            let d = InteractionResponseData {
                choices: Some(choices),
                ..InteractionResponseData::default()
            };
            respond(
                http,
                app,
                id,
                token,
                InteractionResponseType::ApplicationCommandAutocompleteResult,
                d,
            )
            .await;
        }
        CommandReply::UpdateCards(cards) if cards.len() == 1 => {
            let d = InteractionResponseData {
                components: Some(cards),
                flags: Some(MessageFlags::IS_COMPONENTS_V2),
                ..data()
            };
            respond(http, app, id, token, InteractionResponseType::UpdateMessage, d).await;
        }
        CommandReply::UpdateCards(cards) => {
            respond(
                http,
                app,
                id,
                token,
                InteractionResponseType::DeferredChannelMessageWithSource,
                data(),
            )
            .await;
            followup_cards(http, app, token, &cards).await;
        }
    }
}

/// Registers the commands in one Discord server; overwriting keeps them in sync.
pub async fn register(http: &Client, app: u64, guild: u64, guild_name: &str) {
    let (Some(app), Some(guild)) = (Id::new_checked(app), Id::new_checked(guild)) else {
        return;
    };
    match http
        .interaction(app)
        .set_guild_commands(guild, &definitions())
        .await
    {
        Ok(_) => tracing::info!("Registered slash commands in Discord server {guild_name}"),
        Err(e) => warn!(
            "Failed to register slash commands in Discord server {guild_name} (was the bot invited with the applications.commands scope?): {e}"
        ),
    }
}
