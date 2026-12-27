use serde_json::Value;

use crate::provider::{ProviderEmote, absolute_https, emote};

pub(crate) const GLOBAL_PATH: &str = "/emote-sets/global";
const CHANNEL_PATH_PREFIX: &str = "/users/twitch/";
const PREFERRED_FILE: &str = "2x.webp";
const ANIMATABLE_EXTENSION: &str = ".webp";

pub(crate) fn channel_path(broadcaster_id: &str) -> String {
    format!("{CHANNEL_PATH_PREFIX}{broadcaster_id}")
}

pub(crate) fn global_emotes(answer: &Value) -> Vec<ProviderEmote> {
    set_emotes(answer)
}

pub(crate) fn channel_emotes(answer: &Value) -> Vec<ProviderEmote> {
    set_emotes(&answer["emote_set"])
}

fn set_emotes(set: &Value) -> Vec<ProviderEmote> {
    set["emotes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| emote(entry["name"].as_str()?, image_url(&entry["data"]["host"])?))
        .collect()
}

fn image_url(host: &Value) -> Option<String> {
    let base = host["url"].as_str()?.trim_end_matches('/');
    let names: Vec<&str> = host["files"]
        .as_array()?
        .iter()
        .filter_map(|file| file["name"].as_str())
        .collect();
    let file = names
        .iter()
        .find(|name| **name == PREFERRED_FILE)
        .or_else(|| {
            names
                .iter()
                .find(|name| name.ends_with(ANIMATABLE_EXTENSION))
        })?;
    Some(format!("{}/{file}", absolute_https(base)))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn files(names: &[&str]) -> Value {
        Value::Array(
            names
                .iter()
                .map(|name| {
                    json!({ "name": name, "static_name": name, "width": 64, "height": 64, "format": "WEBP" })
                })
                .collect(),
        )
    }

    fn entry(name: &str, host_url: &str, file_names: &[&str]) -> Value {
        json!({
            "id": "60ae958e229664e8667aea38",
            "name": name,
            "flags": 0,
            "timestamp": 1_621_993_870_000_u64,
            "actor_id": null,
            "data": {
                "id": "60ae958e229664e8667aea38",
                "name": "peepoHey",
                "flags": 0,
                "listed": true,
                "animated": true,
                "host": { "url": host_url, "files": files(file_names) },
            },
        })
    }

    fn emote_set(emotes: Vec<Value>) -> Value {
        json!({
            "id": "62cdd34e72a832540de95857",
            "name": "Global Emotes",
            "flags": 0,
            "immutable": true,
            "privileged": true,
            "emotes": emotes,
            "emote_count": 1,
            "capacity": 1000,
        })
    }

    fn codes_and_urls(emotes: Vec<ProviderEmote>) -> Vec<(String, String)> {
        emotes.into_iter().map(|e| (e.code, e.url)).collect()
    }

    fn codes(emotes: Vec<ProviderEmote>) -> Vec<String> {
        emotes.into_iter().map(|e| e.code).collect()
    }

    fn without_host() -> Value {
        let mut listed = entry("NoHost", "//cdn.7tv.app/emote/a", &["2x.webp"]);
        listed["data"]["host"] = Value::Null;
        listed
    }

    mod emote_url {
        use super::*;

        #[test]
        fn uses_https_host_double_size_webp() {
            let answer = emote_set(vec![entry(
                "peepoHey",
                "//cdn.7tv.app/emote/60ae958e229664e8667aea38",
                &[
                    "1x.avif", "1x.webp", "2x.avif", "2x.webp", "3x.webp", "4x.webp",
                ],
            )]);

            assert_eq!(
                codes_and_urls(global_emotes(&answer)),
                [(
                    "peepoHey".to_owned(),
                    "https://cdn.7tv.app/emote/60ae958e229664e8667aea38/2x.webp".to_owned()
                )]
            );
        }

        #[test]
        fn falls_back_to_other_webp_when_double_size_missing() {
            let answer = emote_set(vec![entry(
                "OnlyOne",
                "//cdn.7tv.app/emote/a/",
                &["1x.avif", "1x.webp"],
            )]);

            assert_eq!(
                codes_and_urls(global_emotes(&answer)),
                [(
                    "OnlyOne".to_owned(),
                    "https://cdn.7tv.app/emote/a/1x.webp".to_owned()
                )]
            );
        }
    }

    #[test]
    fn set_emote_is_listed_under_alias() {
        let answer = emote_set(vec![entry(
            "HeyFriend",
            "//cdn.7tv.app/emote/a",
            &["2x.webp"],
        )]);

        assert_eq!(codes(global_emotes(&answer)), ["HeyFriend"]);
    }

    #[rstest]
    #[case::avif_only(entry("NoWebp", "//cdn.7tv.app/emote/b", &["1x.avif", "2x.avif"]))]
    #[case::no_files(entry("NoFiles", "//cdn.7tv.app/emote/c", &[]))]
    #[case::host_missing(without_host())]
    #[case::name_missing(json!({ "id": "x", "data": { "host": { "url": "//cdn.7tv.app/emote/d", "files": files(&["2x.webp"]) } } }))]
    #[case::name_unusable(entry("two words", "//cdn.7tv.app/emote/b", &["2x.webp"]))]
    fn emote_is_dropped_when_unusable(#[case] listed: Value) {
        assert!(global_emotes(&emote_set(vec![listed])).is_empty());
    }

    #[test]
    fn channel_answer_reads_active_set_emotes() {
        let answer = json!({
            "id": "01FCJ7QDJ80006EHDKGM5M9T6V",
            "platform": "TWITCH",
            "username": "streamer",
            "display_name": "Streamer",
            "linked_at": 1_628_000_000_000_u64,
            "emote_capacity": 600,
            "emote_set_id": null,
            "emote_set": emote_set(vec![entry("ChannelOnly", "//cdn.7tv.app/emote/a", &["2x.webp"])]),
            "user": { "id": "01FCJ7QDJ80006EHDKGM5M9T6V", "username": "streamer" },
        });

        assert_eq!(
            codes_and_urls(channel_emotes(&answer)),
            [(
                "ChannelOnly".to_owned(),
                "https://cdn.7tv.app/emote/a/2x.webp".to_owned()
            )]
        );
    }

    #[rstest]
    #[case::null_set(json!({ "id": "01FCJ7QDJ80006EHDKGM5M9T6V", "platform": "TWITCH", "emote_set": null }))]
    #[case::missing_set(json!({ "id": "01FCJ7QDJ80006EHDKGM5M9T6V", "platform": "TWITCH" }))]
    #[case::null_emotes(json!({ "emote_set": { "id": "x", "emotes": null } }))]
    fn channel_without_active_set_yields_no_emotes(#[case] answer: Value) {
        assert!(channel_emotes(&answer).is_empty());
    }
}
