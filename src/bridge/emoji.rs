//! Emoji in both directions (Discord.scala `sanitizeMessage`, MessageResolver.scala `resolveEmojis`).

use std::sync::LazyLock;

use regex::Regex;

/// Discord.scala `convertEmojisToTextEmoticons`; where the Scala map repeats a key, the later
/// value is kept (`:sleeping:` → `Zzz`).
const EMOTICONS: &[(&str, &str)] = &[
    (":slightly_smiling:", ":)"),
    (":smile:", ":D"),
    (":grinning:", ":D"),
    (":smiley:", ":)"),
    (":laughing:", ":D"),
    (":satisfied:", ":D"),
    (":joy:", "xD"),
    (":rofl:", "ROFL"),
    (":relaxed:", ":)"),
    (":blush:", "^^"),
    (":innocent:", "O:)"),
    (":smiling_face_with_3_hearts:", "<3"),
    (":heart:", "<3"),
    (":kissing_heart:", ":*"),
    (":kissing:", ":*"),
    (":wink:", ";)"),
    (":stuck_out_tongue:", ":P"),
    (":stuck_out_tongue_winking_eye:", ";P"),
    (":stuck_out_tongue_closed_eyes:", "xP"),
    (":zany_face:", ":P"),
    (":yum:", ":P"),
    (":disappointed:", ":("),
    (":worried:", ":("),
    (":cry:", ":'("),
    (":sob:", "T_T"),
    (":frowning:", ":("),
    (":anguished:", "D:"),
    (":pleading_face:", ":("),
    (":frowning_face:", ":("),
    (":slightly_frowning_face:", ":("),
    (":confused:", ":/"),
    (":upside_down_face:", "(:"),
    (":money_mouth_face:", "$_$"),
    (":open_mouth:", ":O"),
    (":hushed:", ":O"),
    (":astonished:", ":O"),
    (":flushed:", "O_O"),
    (":scream:", "D:"),
    (":fearful:", "D:"),
    (":cold_sweat:", "o_O"),
    (":disappointed_relieved:", "u_u"),
    (":sweat:", "^^'"),
    (":neutral_face:", ":|"),
    (":expressionless:", "-_-"),
    (":no_mouth:", ":-"),
    (":thinking:", "o.O"),
    (":thinking_face:", "o.O"),
    (":face_with_raised_eyebrow:", "o.O"),
    (":unamused:", "-_-"),
    (":rolling_eyes:", "-_-"),
    (":grimacing:", ":S"),
    (":lying_face:", ":L"),
    (":relieved:", "phew"),
    (":pensive:", ":(("),
    (":sleepy:", "zzz"),
    (":sleeping:", "Zzz"),
    (":drooling_face:", ":P"),
    (":sunglasses:", "B)"),
    (":smirk:", ";)"),
    (":nerd_face:", "8)"),
    (":angry:", ">:("),
    (":rage:", ">:O"),
    (":face_with_symbols_on_mouth:", "@#$%!"),
    (":triumph:", ">:("),
    (":heartbeat:", "<3"),
    (":heartpulse:", "<3"),
    (":sparkling_heart:", "<3"),
    (":two_hearts:", "<3<3"),
    (":revolving_hearts:", "<3"),
    (":cupid:", "<3"),
    (":gift_heart:", "<3"),
    (":broken_heart:", "</3"),
    (":thumbsup:", "+1"),
    (":+1:", "+1"),
    (":thumbsdown:", "-1"),
    (":-1:", "-1"),
    (":ok_hand:", "OK"),
    (":v:", "V"),
    (":clap:", "*clap*"),
    (":wave:", "*wave*"),
    (":point_right:", "->"),
    (":point_left:", "<-"),
    (":point_up:", "^"),
    (":point_down:", "v"),
    (":100:", "100%"),
    (":fire:", "*fire*"),
    (":star:", "*"),
    (":star2:", "*"),
    (":sparkles:", "*sparkle*"),
    (":tada:", "*party*"),
    (":skull:", "X_X"),
    (":skull_and_crossbones:", "X_X"),
    (":poop:", "poop"),
    (":hankey:", "poop"),
    (":ghost:", "BOO!"),
    (":alien:", "ET"),
    (":robot:", "[O_O]"),
    (":jack_o_lantern:", "o'-'o"),
    (":pray:", "*pray*"),
    (":handshake:", "*handshake*"),
    (":muscle:", "*flex*"),
    (":raised_hand:", "o/"),
    (":vulcan_salute:", "\\\\//"),
    (":shrug:", "¯\\_(ツ)_/¯"),
];

const MAX_EMOJI_CHARS: usize = 10;

fn is_skin_tone(c: char) -> bool {
    ('\u{1F3FB}'..='\u{1F3FF}').contains(&c)
}

/// The longest emoji starting the text: (its byte length, shortcode).
fn emoji_at(s: &str) -> Option<(usize, &'static str)> {
    let ends: Vec<usize> = s
        .char_indices()
        .skip(1)
        .map(|(i, _)| i)
        .chain([s.len()])
        .take(MAX_EMOJI_CHARS)
        .collect();
    ends.iter().rev().find_map(|&end| {
        let candidate = &s[..end];
        let found = emojis::get(candidate).or_else(|| emojis::get(candidate.trim_end_matches('\u{FE0F}')))?;
        Some((end, found.shortcode()?))
    })
}

/// Discord→WoW: emoji become `:shortcode:` (skin tones dropped), then WoW emoticons.
#[must_use]
pub fn to_wow(message: &str) -> String {
    let plain: String = message.chars().filter(|c| !is_skin_tone(*c)).collect();
    let mut out = String::with_capacity(plain.len());
    let mut rest = plain.as_str();
    while let Some(c) = rest.chars().next() {
        if !c.is_ascii()
            && let Some((len, code)) = emoji_at(rest)
        {
            out.push(':');
            out.push_str(code);
            out.push(':');
            rest = &rest[len..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    EMOTICONS
        .iter()
        .fold(out, |acc, (code, emoticon)| acc.replace(code, emoticon))
}

static CUSTOM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r":([^:\s]+):").unwrap_or_else(|_| unreachable!("fixed pattern")));

/// WoW→Discord: `:name:` of a server emoji (any case) becomes the emoji; `lookup` takes the
/// lower-cased name and gives (id, animated).
#[must_use]
pub fn resolve_custom(message: &str, lookup: impl Fn(&str) -> Option<(u64, bool)>) -> String {
    CUSTOM
        .replace_all(message, |c: &regex::Captures<'_>| {
            let name = &c[1];
            match lookup(&name.to_lowercase()) {
                Some((id, true)) => format!("<a:{name}:{id}>"),
                Some((id, false)) => format!("<:{name}:{id}>"),
                None => c[0].to_owned(),
            }
        })
        .into_owned()
}
