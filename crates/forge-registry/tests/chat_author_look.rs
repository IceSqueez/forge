use forge_events::{Event, EventSource};
use forge_registry::{
    TriggerVariables, USER_AVATAR_VARIABLE, USER_BADGE_IMAGES_VARIABLE, USER_BADGES_VARIABLE,
    USER_COLOR_VARIABLE, message_badge_images,
};
use forge_types::{
    ArgStack, AuthorAccount, BadgeImage, ChatPayload, UserBadge, Variant, VariantKind,
};
use rstest::rstest;
use serde_json::{Value, json};

const LOOK_NAMES: [&str; 3] = [
    USER_BADGES_VARIABLE,
    USER_COLOR_VARIABLE,
    USER_AVATAR_VARIABLE,
];

fn envelope(badges: Vec<UserBadge>, author_color: Option<&str>) -> Value {
    pictured(badges, author_color, Vec::new())
}

fn pictured(
    badges: Vec<UserBadge>,
    author_color: Option<&str>,
    badge_images: Vec<BadgeImage>,
) -> Value {
    serde_json::to_value(ChatPayload {
        badge_images,
        platform_msg_id: "m-1".to_owned(),
        author: "viewer".to_owned(),
        author_color: author_color.map(str::to_owned),
        segments: Vec::new(),
        badges,
        is_event: false,
        event_detail: None,
        moderation: Default::default(),
        author_account: AuthorAccount::default(),
        mirrored: false,
    })
    .unwrap_or(Value::Null)
}

fn chat_line(chat: Value) -> Event {
    Event::new(
        EventSource::Twitch,
        "twitch.channel.chat.message",
        json!({ ChatPayload::KEY: chat }),
    )
}

fn look_of(event: &Event, avatar: Option<&'static str>) -> ArgStack {
    TriggerVariables::new()
        .chat_author_look(move |_| avatar.map(str::to_owned))
        .arg_stack(event)
}

fn text(value: &str) -> Option<Variant> {
    Some(Variant::String(value.to_owned()))
}

fn badge_image(title: &str, url: &str) -> BadgeImage {
    BadgeImage {
        title: title.to_owned(),
        url: url.to_owned(),
    }
}

fn no_envelope_line() -> Event {
    Event::new(EventSource::Kick, "kick.chat.message.sent", json!({}))
}

mod badges {
    use super::*;

    #[test]
    fn read_as_labels_in_order_platform_sent_them() {
        let badges = vec![
            UserBadge::Broadcaster,
            UserBadge::Moderator,
            UserBadge::Vip,
            UserBadge::Subscriber { months: 14 },
            UserBadge::Member {
                level: "gold".to_owned(),
            },
            UserBadge::Bot,
            UserBadge::Partner,
            UserBadge::Premium,
            UserBadge::Founder,
            UserBadge::Turbo,
            UserBadge::HypeTrain,
            UserBadge::Bits { amount: 1000 },
            UserBadge::BitsLeader { rank: 1 },
        ];

        let stack = look_of(&chat_line(envelope(badges, None)), None);

        assert_eq!(
            stack.get(USER_BADGES_VARIABLE).cloned(),
            text(
                "BROADCASTER MOD VIP SUB MEMBER BOT PARTNER PRIME FOUNDER TURBO HYPE BITS BITS-LEADER"
            )
        );
    }

    #[test]
    fn publish_empty_list_when_chatter_has_none() {
        let stack = look_of(&chat_line(envelope(Vec::new(), None)), None);

        assert_eq!(stack.get(USER_BADGES_VARIABLE).cloned(), text(""));
    }
}

mod name_color {
    use super::*;

    #[test]
    fn is_chat_envelope_author_color() {
        let stack = look_of(&chat_line(envelope(Vec::new(), Some("#1E90FF"))), None);

        assert_eq!(stack.get(USER_COLOR_VARIABLE).cloned(), text("#1E90FF"));
    }

    #[test]
    fn is_empty_when_chatter_never_picked_one() {
        let stack = look_of(&chat_line(envelope(Vec::new(), None)), None);

        assert_eq!(stack.get(USER_COLOR_VARIABLE).cloned(), text(""));
    }
}

mod avatar {
    use super::*;

    #[rstest]
    #[case::found(Some("https://cdn.example/a.png"), "https://cdn.example/a.png")]
    #[case::not_found(None, "")]
    fn publishes_what_platform_reader_found(
        #[case] found: Option<&'static str>,
        #[case] published: &str,
    ) {
        let event = chat_line(envelope(Vec::new(), None));

        assert_eq!(
            look_of(&event, found).get(USER_AVATAR_VARIABLE).cloned(),
            text(published)
        );
    }
}

mod look_names {
    use super::*;

    #[rstest]
    #[case::no_envelope(no_envelope_line())]
    #[case::malformed_envelope(chat_line(json!({ "badges": "not-a-list" })))]
    fn publish_empty_without_readable_chat_envelope(#[case] event: Event) {
        let stack = look_of(&event, None);

        for name in LOOK_NAMES {
            assert_eq!(stack.get(name).cloned(), text(""), "'{name}'");
        }
    }

    #[test]
    fn are_declared_as_text_for_variable_picker() {
        let declared: Vec<(String, VariantKind)> = TriggerVariables::new()
            .chat_author_look(|_| None)
            .schema()
            .variables
            .into_iter()
            .map(|variable| (variable.name, variable.kind))
            .collect();

        assert_eq!(
            declared,
            [
                USER_BADGES_VARIABLE,
                USER_BADGE_IMAGES_VARIABLE,
                USER_COLOR_VARIABLE,
                USER_AVATAR_VARIABLE,
            ]
            .map(|name| (name.to_owned(), VariantKind::String))
        );
    }
}

mod badge_pictures {
    use super::*;

    #[test]
    fn travel_from_chat_line_to_overlay_reader_in_order() {
        let pictures = vec![
            badge_image("Broadcaster", "https://static-cdn.jtvnw.net/badges/v1/a/2"),
            badge_image("Subscriber", "https://static-cdn.jtvnw.net/badges/v1/b/2"),
        ];
        let stack = look_of(
            &chat_line(pictured(
                vec![UserBadge::Broadcaster, UserBadge::Subscriber { months: 3 }],
                None,
                pictures.clone(),
            )),
            None,
        );

        assert_eq!(message_badge_images(&stack), pictures);
    }

    #[rstest]
    #[case::no_pictures(chat_line(envelope(vec![UserBadge::Moderator], None)))]
    #[case::no_envelope(no_envelope_line())]
    fn publish_empty_json_list_when_line_has_none(#[case] event: Event) {
        let stack = look_of(&event, None);

        assert_eq!(stack.get(USER_BADGE_IMAGES_VARIABLE).cloned(), text("[]"));
    }

    #[rstest]
    #[case::no_pictures(chat_line(envelope(vec![UserBadge::Moderator], None)))]
    #[case::no_envelope(no_envelope_line())]
    fn read_back_as_empty_when_line_has_none(#[case] event: Event) {
        let stack = look_of(&event, None);

        assert_eq!(message_badge_images(&stack), Vec::new());
    }

    #[rstest]
    #[case::empty("")]
    #[case::not_json("not json")]
    #[case::object_not_list("{\"title\":\"a\"}")]
    #[case::item_missing_url("[{\"title\":\"a\"}]")]
    fn read_as_empty_when_list_is_unreadable(#[case] listed: &str) {
        let stack = ArgStack::new().set(
            USER_BADGE_IMAGES_VARIABLE.to_owned(),
            Variant::String(listed.to_owned()),
        );

        assert_eq!(message_badge_images(&stack), Vec::new());
    }
}
