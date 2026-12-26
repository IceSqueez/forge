use super::*;

pub(super) fn item_type(item: &serde_json::Value) -> &str {
    item.get("snippet")
        .and_then(|s| s.get("type"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
}

pub(super) fn extract_author(author_details: Option<&serde_json::Value>) -> String {
    author_details
        .and_then(|ad| ad.get("displayName"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned()
}

pub(super) fn extract_author_channel_id(
    author_details: Option<&serde_json::Value>,
) -> Option<String> {
    author_details
        .and_then(|ad| ad.get("channelId"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

pub(super) fn classify_author(
    own_channel_id: &str,
    author_details: Option<&serde_json::Value>,
) -> AuthorAccount {
    match extract_author_channel_id(author_details) {
        Some(author_channel_id)
            if !own_channel_id.is_empty() && author_channel_id != own_channel_id =>
        {
            AuthorAccount::Other
        }
        _ => AuthorAccount::Streamer,
    }
}

pub(super) fn extract_author_avatar_url(
    author_details: Option<&serde_json::Value>,
) -> Option<String> {
    author_details
        .and_then(|ad| ad.get("profileImageUrl"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

pub(super) fn non_empty(s: String) -> Option<String> {
    if s.is_empty() { None } else { Some(s) }
}

pub(super) fn entity_json(
    channel_id: Option<String>,
    display_name: Option<String>,
) -> serde_json::Value {
    serde_json::json!({
        (entity::CHANNEL_ID): channel_id,
        (entity::DISPLAY_NAME): display_name,
    })
}

pub(super) fn author_json(author_details: Option<&serde_json::Value>) -> serde_json::Value {
    entity_json(
        extract_author_channel_id(author_details),
        non_empty(extract_author(author_details)),
    )
}

pub(super) fn extract_badges(author_details: Option<&serde_json::Value>) -> Vec<UserBadge> {
    let ad = match author_details {
        Some(v) => v,
        None => return Vec::new(),
    };
    let mut badges = Vec::new();
    if ad
        .get("isChatOwner")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        badges.push(UserBadge::Broadcaster);
    }
    if ad
        .get("isChatModerator")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        badges.push(UserBadge::Moderator);
    }
    if ad
        .get("isChatSponsor")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        badges.push(UserBadge::Member {
            level: "member".to_owned(),
        });
    }
    badges
}
