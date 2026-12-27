use serde_json::Value;

use crate::provider::{ProviderEmote, absolute_https, emote};

pub(crate) const GLOBAL_PATH: &str = "/set/global";
const CHANNEL_PATH_PREFIX: &str = "/room/id/";
const SCALE_PREFERENCE: [&str; 3] = ["2", "1", "4"];

pub(crate) fn channel_path(broadcaster_id: &str) -> String {
    format!("{CHANNEL_PATH_PREFIX}{broadcaster_id}")
}

pub(crate) fn global_emotes(answer: &Value) -> Vec<ProviderEmote> {
    answer["default_sets"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(set_key)
        .flat_map(|key| set_emotes(&answer["sets"][key.as_str()]))
        .collect()
}

pub(crate) fn channel_emotes(answer: &Value) -> Vec<ProviderEmote> {
    answer["sets"]
        .as_object()
        .into_iter()
        .flat_map(|sets| sets.values())
        .flat_map(set_emotes)
        .collect()
}

fn set_key(id: &Value) -> Option<String> {
    id.as_u64()
        .map(|id| id.to_string())
        .or_else(|| id.as_str().map(str::to_owned))
}

fn set_emotes(set: &Value) -> Vec<ProviderEmote> {
    set["emoticons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let url = scaled(&entry["animated"]).or_else(|| scaled(&entry["urls"]))?;
            emote(entry["name"].as_str()?, url)
        })
        .collect()
}

fn scaled(urls: &Value) -> Option<String> {
    SCALE_PREFERENCE
        .iter()
        .find_map(|scale| urls[*scale].as_str())
        .map(absolute_https)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn emoticon(id: u64, name: &str) -> Value {
        json!({
            "id": id,
            "name": name,
            "height": 28,
            "width": 28,
            "public": true,
            "hidden": false,
            "modifier": false,
            "owner": { "_id": 1, "name": "someone", "display_name": "Someone" },
            "urls": {
                "1": format!("https://cdn.frankerfacez.com/emote/{id}/1"),
                "2": format!("https://cdn.frankerfacez.com/emote/{id}/2"),
                "4": format!("https://cdn.frankerfacez.com/emote/{id}/4"),
            },
        })
    }

    fn set(id: u64, emoticons: Vec<Value>) -> Value {
        json!({ "id": id, "_type": 1, "icon": null, "title": "Set", "css": null, "emoticons": emoticons })
    }

    fn single_set(emoticons: Vec<Value>) -> Value {
        json!({ "sets": { "1": set(1, emoticons) } })
    }

    fn codes(emotes: Vec<ProviderEmote>) -> Vec<String> {
        emotes.into_iter().map(|e| e.code).collect()
    }

    fn urls(emotes: Vec<ProviderEmote>) -> Vec<String> {
        emotes.into_iter().map(|e| e.url).collect()
    }

    mod global_answer {
        use super::*;

        #[rstest]
        #[case::numeric_set_id(json!(3))]
        #[case::string_set_id(json!("3"))]
        fn reads_only_default_sets(#[case] default_set: Value) {
            let answer = json!({
                "default_sets": [default_set],
                "sets": {
                    "3": set(3, vec![emoticon(25927, "CatBag")]),
                    "4330": set(4330, vec![emoticon(9, "NotDefault")]),
                },
                "users": { "4330": ["someone"] },
            });

            assert_eq!(codes(global_emotes(&answer)), ["CatBag"]);
        }
    }

    mod emote_url {
        use super::*;

        #[test]
        fn uses_double_size_image() {
            let answer = single_set(vec![emoticon(381875, "KEKW")]);

            assert_eq!(
                urls(channel_emotes(&answer)),
                ["https://cdn.frankerfacez.com/emote/381875/2"]
            );
        }

        #[test]
        fn prefers_animated_image() {
            let mut animated = emoticon(720507, "Wiggle");
            animated["animated"] = json!({
                "1": "https://cdn.frankerfacez.com/emote/720507/animated/1",
                "2": "https://cdn.frankerfacez.com/emote/720507/animated/2",
            });

            assert_eq!(
                urls(channel_emotes(&single_set(vec![animated]))),
                ["https://cdn.frankerfacez.com/emote/720507/animated/2"]
            );
        }

        #[rstest]
        #[case::to_single(
            json!({ "1": "https://cdn.frankerfacez.com/emote/1/1", "4": "https://cdn.frankerfacez.com/emote/1/4" }),
            "https://cdn.frankerfacez.com/emote/1/1"
        )]
        #[case::to_quadruple(
            json!({ "4": "https://cdn.frankerfacez.com/emote/1/4" }),
            "https://cdn.frankerfacez.com/emote/1/4"
        )]
        fn falls_back_when_double_size_missing(#[case] images: Value, #[case] expected: &str) {
            let mut emote = emoticon(1, "Fallback");
            emote["urls"] = images;

            assert_eq!(urls(channel_emotes(&single_set(vec![emote]))), [expected]);
        }

        #[test]
        fn protocol_relative_image_gets_https_scheme() {
            let mut legacy = emoticon(5, "Legacy");
            legacy["urls"] = json!({ "2": "//cdn.frankerfacez.com/emote/5/2" });

            assert_eq!(
                urls(channel_emotes(&single_set(vec![legacy]))),
                ["https://cdn.frankerfacez.com/emote/5/2"]
            );
        }
    }

    #[test]
    fn emote_without_image_is_dropped() {
        let mut none = emoticon(3, "NoImage");
        none["urls"] = json!({});

        assert!(channel_emotes(&single_set(vec![none])).is_empty());
    }

    #[test]
    fn channel_answer_reads_every_set() {
        let answer = json!({
            "room": { "_id": 1, "twitch_id": 12826, "set": 1 },
            "sets": {
                "1": set(1, vec![emoticon(10, "RoomEmote")]),
                "2": set(2, vec![emoticon(11, "ExtraSetEmote")]),
            },
        });

        let mut found = codes(channel_emotes(&answer));
        found.sort();

        assert_eq!(found, ["ExtraSetEmote", "RoomEmote"]);
    }

    mod answer_without_sets {
        use super::*;

        #[rstest]
        #[case::not_found(json!({ "error": "Not Found", "status": 404, "message": "No such room" }))]
        #[case::empty_sets(json!({ "default_sets": [3], "sets": {} }))]
        #[case::null(json!(null))]
        fn yields_no_global_emotes(#[case] answer: Value) {
            assert!(global_emotes(&answer).is_empty());
        }

        #[rstest]
        #[case::not_found(json!({ "error": "Not Found", "status": 404, "message": "No such room" }))]
        #[case::empty_sets(json!({ "default_sets": [3], "sets": {} }))]
        #[case::null(json!(null))]
        fn yields_no_channel_emotes(#[case] answer: Value) {
            assert!(channel_emotes(&answer).is_empty());
        }
    }
}
