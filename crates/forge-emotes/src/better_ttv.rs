use serde_json::Value;

use crate::provider::{ProviderEmote, emote, is_path_safe_id};

pub(crate) const GLOBAL_PATH: &str = "/cached/emotes/global";
const CHANNEL_PATH_PREFIX: &str = "/cached/users/twitch/";
const IMAGE_BASE: &str = "https://cdn.betterttv.net/emote/";
const IMAGE_SCALE: &str = "2x";
const CHANNEL_LISTS: [&str; 2] = ["channelEmotes", "sharedEmotes"];

pub(crate) fn channel_path(broadcaster_id: &str) -> String {
    format!("{CHANNEL_PATH_PREFIX}{broadcaster_id}")
}

pub(crate) fn global_emotes(answer: &Value) -> Vec<ProviderEmote> {
    list_emotes(answer)
}

pub(crate) fn channel_emotes(answer: &Value) -> Vec<ProviderEmote> {
    CHANNEL_LISTS
        .iter()
        .flat_map(|list| list_emotes(&answer[*list]))
        .collect()
}

fn list_emotes(list: &Value) -> Vec<ProviderEmote> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let id = entry["id"].as_str().filter(|id| is_path_safe_id(id))?;
            emote(
                entry["code"].as_str()?,
                format!("{IMAGE_BASE}{id}/{IMAGE_SCALE}"),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn entry(id: &str, code: &str) -> Value {
        json!({ "id": id, "code": code, "imageType": "png", "animated": false, "userId": "5561169bd6b9d206222a8c19" })
    }

    fn codes(emotes: Vec<ProviderEmote>) -> Vec<String> {
        emotes.into_iter().map(|e| e.code).collect()
    }

    #[test]
    fn global_emote_url_points_at_double_size_cdn_image() {
        let answer = json!([{
            "id": "54fa925e01e468494b85b54d",
            "code": "OhMyGoodness",
            "imageType": "gif",
            "animated": true,
            "userId": "5561169bd6b9d206222a8c19",
            "modifier": false,
        }]);

        assert_eq!(
            global_emotes(&answer),
            [ProviderEmote {
                code: "OhMyGoodness".to_owned(),
                url: "https://cdn.betterttv.net/emote/54fa925e01e468494b85b54d/2x".to_owned(),
            }]
        );
    }

    #[test]
    fn channel_answer_lists_own_emotes_before_shared() {
        let answer = json!({
            "id": "5f1b2d3c4a5e6f7a8b9c0d1e",
            "bots": [],
            "avatar": "https://static-cdn.jtvnw.net/jtv_user_pictures/x-profile_image-300x300.png",
            "channelEmotes": [entry("5e4e7a1f08b4447d56a92967", "ChannelOwn")],
            "sharedEmotes": [{
                "id": "5f1b0186cf6d2144653d2970",
                "code": "SharedOne",
                "imageType": "gif",
                "animated": true,
                "user": { "id": "5561169bd6b9d206222a8c19", "name": "someone", "displayName": "Someone", "providerId": "1" },
            }],
        });

        assert_eq!(codes(channel_emotes(&answer)), ["ChannelOwn", "SharedOne"]);
    }

    mod emote_id {
        use super::*;

        #[rstest]
        #[case::traversal(entry("../../evil", "Dropped"))]
        #[case::slash(entry("a/b", "Dropped"))]
        #[case::query(entry("a?b", "Dropped"))]
        #[case::encoded(entry("a%2Fb", "Dropped"))]
        #[case::empty(entry("", "Dropped"))]
        #[case::past_length_cap(entry(&"a".repeat(65), "Dropped"))]
        #[case::numeric(json!({ "id": 42, "code": "Dropped" }))]
        fn is_dropped_when_unsafe(#[case] listed: Value) {
            assert!(global_emotes(&json!([listed])).is_empty());
        }

        #[rstest]
        #[case::at_length_cap("a".repeat(64))]
        #[case::plain("5e4e7a1f08b4447d56a92967".to_owned())]
        #[case::punctuated("abc_DEF-123".to_owned())]
        fn is_kept_when_safe(#[case] id: String) {
            assert_eq!(codes(global_emotes(&json!([entry(&id, "Kept")]))), ["Kept"]);
        }
    }

    mod non_list_answer {
        use super::*;

        #[rstest]
        #[case::error_object(json!({ "message": "user not found" }))]
        #[case::null(json!(null))]
        #[case::null_lists(json!({ "channelEmotes": null, "sharedEmotes": {} }))]
        fn yields_no_global_emotes(#[case] answer: Value) {
            assert!(global_emotes(&answer).is_empty());
        }

        #[rstest]
        #[case::error_object(json!({ "message": "user not found" }))]
        #[case::null(json!(null))]
        #[case::null_lists(json!({ "channelEmotes": null, "sharedEmotes": {} }))]
        fn yields_no_channel_emotes(#[case] answer: Value) {
            assert!(channel_emotes(&answer).is_empty());
        }
    }
}
