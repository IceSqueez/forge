use forge_types::{
    AuthorAccount, ChatEventDetail, ChatPayload, ChatSegment, ModerationMarks, UserBadge,
};

const ANONYMOUS_AUTHOR: &str = "anonymous";

pub(crate) fn map_fragments(fragments: Option<&serde_json::Value>) -> Vec<ChatSegment> {
    let arr = match fragments.and_then(|v| v.as_array()) {
        Some(a) => a,
        None => return Vec::new(),
    };
    arr.iter()
        .filter_map(|frag| {
            let frag_type = frag.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let text = frag
                .get("text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            match frag_type {
                "text" => Some(ChatSegment::Text { text }),
                "emote" => {
                    let id = frag
                        .get("emote")
                        .and_then(|e| e.get("id"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned();
                    Some(ChatSegment::Emote { id, name: text })
                }
                "mention" => {
                    let username = frag
                        .get("mention")
                        .and_then(|m| m.get("user_login"))
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_owned();
                    Some(ChatSegment::Mention { username })
                }
                "cheermote" => {
                    let id = frag
                        .get("cheermote")
                        .and_then(|c| c.get("prefix"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned();
                    if id.is_empty() {
                        None
                    } else {
                        Some(ChatSegment::Emote { id, name: text })
                    }
                }
                _ => None,
            }
        })
        .collect()
}

pub(crate) fn map_badges(badges: Option<&serde_json::Value>) -> Vec<UserBadge> {
    let arr = match badges.and_then(|v| v.as_array()) {
        Some(a) => a,
        None => return Vec::new(),
    };
    arr.iter()
        .filter_map(|badge| {
            let set_id = badge.get("set_id").and_then(|v| v.as_str()).unwrap_or("");
            let info = badge.get("info").and_then(|v| v.as_str()).unwrap_or("");
            match set_id {
                "broadcaster" => Some(UserBadge::Broadcaster),
                "moderator" => Some(UserBadge::Moderator),
                "vip" => Some(UserBadge::Vip),
                "subscriber" => {
                    let months: u32 = info.parse().unwrap_or(0);
                    Some(UserBadge::Subscriber { months })
                }
                "partner" => Some(UserBadge::Partner),
                "premium" => Some(UserBadge::Premium),
                "founder" => Some(UserBadge::Founder),
                "turbo" => Some(UserBadge::Turbo),
                "hype-train" => Some(UserBadge::HypeTrain),
                "bits" => Some(UserBadge::Bits {
                    amount: info.parse().unwrap_or(0),
                }),
                "bits-leader" => Some(UserBadge::BitsLeader {
                    rank: info.parse().unwrap_or(0),
                }),
                _ => None,
            }
        })
        .collect()
}

pub(crate) fn tier_str_to_u8(tier: &str) -> u8 {
    match tier {
        "1000" => 1,
        "2000" => 2,
        "3000" => 3,
        _ => 0,
    }
}

pub(crate) fn build_chat_message_chat_payload(event_data: &serde_json::Value) -> ChatPayload {
    let platform_msg_id = event_data
        .get("message_id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let author = event_data
        .get("chatter_user_name")
        .and_then(|v| v.as_str())
        .or_else(|| {
            event_data
                .get("chatter_user_login")
                .and_then(|v| v.as_str())
        })
        .unwrap_or("")
        .to_owned();
    let author_color = event_data
        .get("color")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let segments = map_fragments(event_data.get("message").and_then(|m| m.get("fragments")));
    let badges = map_badges(event_data.get("badges"));
    ChatPayload {
        badge_images: Vec::new(),
        platform_msg_id,
        author,
        author_color,
        segments,
        badges,
        is_event: false,
        event_detail: None,
        moderation: ModerationMarks::default(),
        author_account: AuthorAccount::default(),
        mirrored: false,
    }
}

pub(crate) fn build_subscribe_chat_payload(
    event_data: &serde_json::Value,
    frame_msg_id: &str,
) -> ChatPayload {
    let author = event_data
        .get("user_name")
        .and_then(|v| v.as_str())
        .or_else(|| event_data.get("user_login").and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_owned();
    let tier = tier_str_to_u8(
        event_data
            .get("tier")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
    );
    ChatPayload {
        badge_images: Vec::new(),
        platform_msg_id: format!("twitch.support.subscriber:{frame_msg_id}"),
        author,
        author_color: None,
        segments: Vec::new(),
        badges: vec![UserBadge::Subscriber { months: 1 }],
        is_event: true,
        event_detail: Some(ChatEventDetail::Subscription {
            tier,
            months: None,
            message: None,
        }),
        moderation: ModerationMarks::default(),
        author_account: AuthorAccount::default(),
        mirrored: false,
    }
}

pub(crate) fn build_resubscribe_chat_payload(
    event_data: &serde_json::Value,
    frame_msg_id: &str,
) -> ChatPayload {
    let author = event_data
        .get("user_name")
        .and_then(|v| v.as_str())
        .or_else(|| event_data.get("user_login").and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_owned();
    let tier = tier_str_to_u8(
        event_data
            .get("tier")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
    );
    let months = event_data
        .get("cumulative_months")
        .and_then(|v| v.as_u64())
        .map(|n| u32::try_from(n).unwrap_or(u32::MAX));
    let sub_message = event_data
        .get("message")
        .and_then(|m| m.get("text"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let segments = sub_message
        .as_deref()
        .map(|text| {
            vec![ChatSegment::Text {
                text: text.to_owned(),
            }]
        })
        .unwrap_or_default();
    ChatPayload {
        badge_images: Vec::new(),
        platform_msg_id: format!("twitch.support.resubscriber:{frame_msg_id}"),
        author,
        author_color: None,
        segments,
        badges: vec![UserBadge::Subscriber {
            months: months.unwrap_or(1),
        }],
        is_event: true,
        event_detail: Some(ChatEventDetail::Subscription {
            tier,
            months,
            message: sub_message,
        }),
        moderation: ModerationMarks::default(),
        author_account: AuthorAccount::default(),
        mirrored: false,
    }
}

pub(crate) fn build_gift_sub_chat_payload(
    event_data: &serde_json::Value,
    frame_msg_id: &str,
) -> ChatPayload {
    let is_anonymous = event_data
        .get("is_anonymous")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let author = if is_anonymous {
        ANONYMOUS_AUTHOR.to_owned()
    } else {
        event_data
            .get("user_name")
            .and_then(|v| v.as_str())
            .or_else(|| event_data.get("user_login").and_then(|v| v.as_str()))
            .unwrap_or(ANONYMOUS_AUTHOR)
            .to_owned()
    };
    let tier = tier_str_to_u8(
        event_data
            .get("tier")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
    );
    ChatPayload {
        badge_images: Vec::new(),
        platform_msg_id: format!("twitch.support.gift_sub:{frame_msg_id}"),
        author,
        author_color: None,
        segments: Vec::new(),
        badges: vec![],
        is_event: true,
        event_detail: Some(ChatEventDetail::Subscription {
            tier,
            months: None,
            message: None,
        }),
        moderation: ModerationMarks::default(),
        author_account: AuthorAccount::default(),
        mirrored: false,
    }
}

pub(crate) fn build_cheer_chat_payload(
    event_data: &serde_json::Value,
    frame_msg_id: &str,
) -> ChatPayload {
    let is_anonymous = event_data
        .get("is_anonymous")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let author = if is_anonymous {
        ANONYMOUS_AUTHOR.to_owned()
    } else {
        event_data
            .get("user_name")
            .and_then(|v| v.as_str())
            .or_else(|| event_data.get("user_login").and_then(|v| v.as_str()))
            .unwrap_or(ANONYMOUS_AUTHOR)
            .to_owned()
    };
    let bits = event_data.get("bits").and_then(|v| v.as_u64()).unwrap_or(0);
    let message = event_data
        .get("message")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let segments = message
        .as_deref()
        .map(|text| {
            vec![ChatSegment::Text {
                text: text.to_owned(),
            }]
        })
        .unwrap_or_default();
    ChatPayload {
        badge_images: Vec::new(),
        platform_msg_id: format!("twitch.support.cheer:{frame_msg_id}"),
        author,
        author_color: None,
        segments,
        badges: vec![],
        is_event: true,
        event_detail: Some(ChatEventDetail::Cheer { bits, message }),
        moderation: ModerationMarks::default(),
        author_account: AuthorAccount::default(),
        mirrored: false,
    }
}

pub(crate) fn build_raid_chat_payload(
    event_data: &serde_json::Value,
    frame_msg_id: &str,
) -> ChatPayload {
    let author = event_data
        .get("from_broadcaster_user_name")
        .and_then(|v| v.as_str())
        .or_else(|| {
            event_data
                .get("from_broadcaster_user_login")
                .and_then(|v| v.as_str())
        })
        .unwrap_or("")
        .to_owned();
    let viewer_count = event_data
        .get("viewers")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    ChatPayload {
        badge_images: Vec::new(),
        platform_msg_id: format!("twitch.channel.raid_received:{frame_msg_id}"),
        author,
        author_color: None,
        segments: vec![],
        badges: vec![],
        is_event: true,
        event_detail: Some(ChatEventDetail::Raid { viewer_count }),
        moderation: ModerationMarks::default(),
        author_account: AuthorAccount::default(),
        mirrored: false,
    }
}

#[cfg(test)]
mod tests {
    use forge_types::ChatEventDetail;
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    mod map_fragments {
        use super::*;

        fn emote(id: &str, name: &str) -> Vec<ChatSegment> {
            vec![ChatSegment::Emote {
                id: id.to_owned(),
                name: name.to_owned(),
            }]
        }

        #[rstest]
        #[case::emote(
            json!([{"type": "emote", "text": "KEKW", "emote": {"id": "12345"}}]),
            emote("12345", "KEKW")
        )]
        #[case::mention(
            json!([{"type": "mention", "text": "@foo", "mention": {"user_login": "foo"}}]),
            vec![ChatSegment::Mention { username: "foo".to_owned() }]
        )]
        #[case::text(
            json!([{"type": "text", "text": "hello"}]),
            vec![ChatSegment::Text { text: "hello".to_owned() }]
        )]
        #[case::cheermote_as_prefix_emote(
            json!([{"type": "cheermote", "text": "Cheer100", "cheermote": {"prefix": "Cheer", "bits": 100, "tier": 1}}]),
            emote("Cheer", "Cheer100")
        )]
        #[case::unknown_type_dropped(json!([{"type": "future_unknown", "text": "x"}]), vec![])]
        #[case::cheermote_without_prefix_dropped(
            json!([{"type": "cheermote", "text": "x", "cheermote": {}}]),
            vec![]
        )]
        fn maps_fragment_to_segment(
            #[case] fragments: serde_json::Value,
            #[case] expected: Vec<ChatSegment>,
        ) {
            assert_eq!(map_fragments(Some(&fragments)), expected);
        }

        #[test]
        fn returns_empty_when_fragments_absent() {
            assert!(map_fragments(None).is_empty());
        }
    }

    mod map_badges {
        use super::*;

        #[test]
        fn maps_every_known_set_id_to_its_badge() {
            let badges = json!([
                { "set_id": "moderator", "id": "1", "info": "" },
                { "set_id": "vip", "id": "1", "info": "" },
                { "set_id": "broadcaster", "id": "1", "info": "" },
                { "set_id": "partner", "id": "1", "info": "" },
                { "set_id": "premium", "id": "1", "info": "" },
                { "set_id": "founder", "id": "1", "info": "" },
                { "set_id": "turbo", "id": "1", "info": "" },
                { "set_id": "hype-train", "id": "1", "info": "" },
                { "set_id": "bits", "id": "1", "info": "10000" },
                { "set_id": "bits-leader", "id": "1", "info": "2" },
                { "set_id": "subscriber", "id": "1", "info": "36" },
            ]);

            assert_eq!(
                map_badges(Some(&badges)),
                vec![
                    UserBadge::Moderator,
                    UserBadge::Vip,
                    UserBadge::Broadcaster,
                    UserBadge::Partner,
                    UserBadge::Premium,
                    UserBadge::Founder,
                    UserBadge::Turbo,
                    UserBadge::HypeTrain,
                    UserBadge::Bits { amount: 10000 },
                    UserBadge::BitsLeader { rank: 2 },
                    UserBadge::Subscriber { months: 36 },
                ]
            );
        }

        #[test]
        fn skips_unknown_set_id_keeping_known_one() {
            let badges = json!([
                { "set_id": "totally-unknown-set-id", "id": "1", "info": "" },
                { "set_id": "moderator", "id": "1", "info": "" }
            ]);

            assert_eq!(map_badges(Some(&badges)), vec![UserBadge::Moderator]);
        }
    }

    mod tier_str_to_u8 {
        use super::*;

        #[rstest]
        #[case::tier_one("1000", 1)]
        #[case::tier_two("2000", 2)]
        #[case::tier_three("3000", 3)]
        #[case::unknown_is_zero("4000", 0)]
        fn parses_wire_tier(#[case] tier: &str, #[case] expected: u8) {
            assert_eq!(tier_str_to_u8(tier), expected);
        }
    }

    mod chat_message {
        use super::*;

        #[rstest]
        #[case::wire_color("#FF0000", Some("#FF0000"))]
        #[case::blank_is_none("", None)]
        fn author_color_follows_wire_color(#[case] color: &str, #[case] expected: Option<&str>) {
            let event_data = json!({
                "message_id": "x",
                "chatter_user_name": "Viewer",
                "chatter_user_login": "viewer",
                "color": color,
                "message": { "text": "hi", "fragments": [] },
                "badges": []
            });

            let payload = build_chat_message_chat_payload(&event_data);

            assert_eq!(payload.author_color.as_deref(), expected);
        }
    }

    mod cheer {
        use super::*;

        #[test]
        fn carries_bits_amount() {
            let event_data = json!({
                "user_name": "cheerer",
                "user_login": "cheerer",
                "is_anonymous": false,
                "bits": 100u64,
                "message": "PogChamp"
            });

            let payload = build_cheer_chat_payload(&event_data, "meta-001");

            assert!(matches!(
                payload.event_detail,
                Some(ChatEventDetail::Cheer { bits: 100, .. })
            ));
        }
    }

    mod raid {
        use super::*;

        fn raid_payload() -> ChatPayload {
            build_raid_chat_payload(
                &json!({
                    "from_broadcaster_user_id": "666",
                    "from_broadcaster_user_login": "big_streamer",
                    "from_broadcaster_user_name": "BigStreamer",
                    "viewers": 250u64
                }),
                "meta-002",
            )
        }

        #[test]
        fn viewer_count_comes_from_viewers_field() {
            assert!(matches!(
                raid_payload().event_detail,
                Some(ChatEventDetail::Raid { viewer_count: 250 })
            ));
        }

        #[test]
        fn author_is_source_display_name() {
            assert_eq!(raid_payload().author, "BigStreamer");
        }
    }

    mod subscribe {
        use super::*;

        fn subscribe_payload() -> ChatPayload {
            build_subscribe_chat_payload(
                &json!({
                    "user_id": "111",
                    "user_login": "newbie",
                    "user_name": "Newbie",
                    "tier": "1000",
                    "is_gift": false
                }),
                "meta-003",
            )
        }

        #[test]
        fn is_flagged_as_event() {
            assert!(subscribe_payload().is_event);
        }

        #[test]
        fn author_is_subscriber_display_name() {
            assert_eq!(subscribe_payload().author, "Newbie");
        }

        #[test]
        fn carries_tier_without_months_or_message() {
            assert!(matches!(
                subscribe_payload().event_detail,
                Some(ChatEventDetail::Subscription {
                    tier: 1,
                    months: None,
                    message: None,
                })
            ));
        }
    }

    mod gift_sub {
        use super::*;

        #[test]
        fn author_is_anonymous_when_gifter_is_anonymous() {
            let event_data = json!({
                "user_id": "0",
                "user_login": "",
                "user_name": "",
                "tier": "1000",
                "is_anonymous": true,
                "total": 1
            });

            let payload = build_gift_sub_chat_payload(&event_data, "meta-004");

            assert_eq!(payload.author, "anonymous");
        }
    }
}
