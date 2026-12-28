use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::bus::EventBus;
use crate::delivery::EVENT_TRAIL;
use forge_events::Delivery;
use forge_events::Event;
use forge_net::TaskOwner;
use forge_types::RedactedText;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

const TARGET: &str = "forge::event";

const MAX_DEPTH: usize = 6;
const MAX_ENTRIES: usize = 12;
const DIGEST_BYTES: usize = 6;

const MAX_TOKEN_LEN: usize = 64;

const HANDLE_KEYS: &[&str] = &[
    "author",
    "display_name",
    "handle",
    "login",
    "nick",
    "user_login",
    "user_name",
    "username",
];

pub fn spawn_event_log_bridge(bus: Arc<EventBus>, tasks: &TaskOwner) {
    let subscription = bus.subscribe_observer(EVENT_TRAIL);
    tasks.spawn_until_stopped(async move {
        let mut subscription = subscription;
        loop {
            match subscription.next().await {
                Delivery::Event(event) => emit(&event),
                Delivery::Skipped(missed) => {
                    tracing::warn!(
                        target: TARGET,
                        missed,
                        "event trail has a gap; the bridge fell behind the bus"
                    );
                }
                Delivery::Closed => break,
            }
        }
    });
}

fn emit(event: &Event) {
    tracing::debug!(
        target: TARGET,
        kind = event.kind.as_str(),
        id = %event.id,
        caused_by = event.caused_by.map(tracing::field::display),
        source = ?event.source,
        replay = event.replay,
        payload = %Projection(&event.payload),
    );
}

fn salt() -> &'static [u8; 32] {
    static SALT: OnceLock<[u8; 32]> = OnceLock::new();
    SALT.get_or_init(rand::random)
}

pub fn identity_digest(handle: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(salt());
    hasher.update(handle.as_bytes());
    let digest = hasher.finalize();
    forge_types::to_lower_hex(&digest[..DIGEST_BYTES])
}

fn is_token(value: &str) -> bool {
    value.len() <= MAX_TOKEN_LEN && !value.chars().any(char::is_whitespace)
}

fn is_opaque_id_key(key: &str) -> bool {
    key == "id" || key.ends_with("_id")
}

fn is_handle_key(key: &str) -> bool {
    HANDLE_KEYS.contains(&key)
}

struct Projection<'a>(&'a Value);

impl fmt::Display for Projection<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_value(f, self.0, None, 0)
    }
}

fn write_value(
    f: &mut fmt::Formatter<'_>,
    value: &Value,
    key: Option<&str>,
    depth: usize,
) -> fmt::Result {
    match value {
        Value::Null => f.write_str("null"),
        Value::Bool(b) => write!(f, "{b}"),
        Value::Number(n) => write!(f, "{n}"),
        Value::String(s) => write_string(f, s, key),
        Value::Array(items) => write_array(f, items, depth),
        Value::Object(map) => write_object(f, map, depth),
    }
}

fn write_string(f: &mut fmt::Formatter<'_>, value: &str, key: Option<&str>) -> fmt::Result {
    match key {
        Some(k) if is_opaque_id_key(k) && is_token(value) => f.write_str(value),
        Some(k) if is_handle_key(k) => write!(f, "<redacted digest={}>", identity_digest(value)),
        _ => write!(f, "{:?}", RedactedText::new(value)),
    }
}

fn write_array(f: &mut fmt::Formatter<'_>, items: &[Value], depth: usize) -> fmt::Result {
    if depth >= MAX_DEPTH {
        return write!(f, "[{} items]", items.len());
    }
    f.write_str("[")?;
    for (position, item) in items.iter().take(MAX_ENTRIES).enumerate() {
        if position > 0 {
            f.write_str(", ")?;
        }
        write_value(f, item, None, depth + 1)?;
    }
    if let Some(elided) = items.len().checked_sub(MAX_ENTRIES).filter(|n| *n > 0) {
        write!(f, ", +{elided} more")?;
    }
    f.write_str("]")
}

fn write_object(f: &mut fmt::Formatter<'_>, map: &Map<String, Value>, depth: usize) -> fmt::Result {
    if depth >= MAX_DEPTH {
        return write!(f, "{{{} fields}}", map.len());
    }
    let entries: Vec<(&String, &Value)> = match depth {
        0 => map.iter().collect(),
        _ => identity_entries(map).unwrap_or_else(|| map.iter().collect()),
    };
    f.write_str("{")?;
    for (position, (key, value)) in entries.iter().take(MAX_ENTRIES).enumerate() {
        if position > 0 {
            f.write_str(", ")?;
        }
        write!(f, "{key}=")?;
        write_value(f, value, Some(key), depth + 1)?;
    }
    if let Some(elided) = entries.len().checked_sub(MAX_ENTRIES).filter(|n| *n > 0) {
        write!(f, ", +{elided} more")?;
    }
    f.write_str("}")
}

fn identity_entries(map: &Map<String, Value>) -> Option<Vec<(&String, &Value)>> {
    let has_handle = map
        .iter()
        .any(|(key, value)| is_handle_key(key) && value.is_string());
    if !has_handle {
        return None;
    }
    let ids: Vec<(&String, &Value)> = map
        .iter()
        .filter(|(key, value)| is_opaque_id_key(key) && !value.is_null())
        .collect();
    if !ids.is_empty() {
        return Some(ids);
    }
    Some(
        map.iter()
            .filter(|(key, value)| is_handle_key(key) && value.is_string())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;
    use serde_json::json;

    fn project(value: Value) -> String {
        Projection(&value).to_string()
    }

    fn single(key: &str, value: Value) -> String {
        project(json!({ key: value }))
    }

    fn redacted_len(key: &str, value: &str) -> String {
        format!("{{{key}=<redacted len={}>}}", value.chars().count())
    }

    fn nest(levels: usize, leaf: Value) -> Value {
        let mut value = leaf;
        for _ in 0..levels {
            value = json!({ "a": value });
        }
        value
    }

    fn nested_leaf(levels: usize, leaf: &str) -> String {
        format!("{}{leaf}{}", "{a=".repeat(levels), "}".repeat(levels))
    }

    #[test]
    fn envelope_scalars_render_verbatim() {
        assert_eq!(
            project(json!({
                "absent": Value::Null,
                "count": 12,
                "enabled": true,
                "muted": false,
                "ratio": 1.5,
                "shift": -3,
            })),
            "{absent=null, count=12, enabled=true, muted=false, ratio=1.5, shift=-3}"
        );
    }

    mod id_key {
        use super::*;

        #[rstest]
        #[case::bare_id("id", "abc-123".to_owned())]
        #[case::suffixed_id("user_id", "42".to_owned())]
        #[case::underscore_only("_id", "abc".to_owned())]
        #[case::at_token_length_cap("message_id", "a".repeat(MAX_TOKEN_LEN))]
        fn discloses_token_value(#[case] key: &str, #[case] value: String) {
            assert_eq!(single(key, json!(value)), format!("{{{key}={value}}}"));
        }

        #[rstest]
        #[case::one_past_token_length_cap("a".repeat(MAX_TOKEN_LEN + 1))]
        #[case::tab("a\tb".to_owned())]
        #[case::newline("a\nb".to_owned())]
        #[case::multibyte_past_byte_cap("а".repeat(MAX_TOKEN_LEN))]
        fn redacts_non_token_value(#[case] value: String) {
            assert_eq!(single("id", json!(value)), redacted_len("id", &value));
        }
    }

    #[rstest]
    #[case::id_prefix("idx")]
    #[case::id_stem("identity")]
    fn key_resembling_id_key_redacts_its_value(#[case] key: &str) {
        assert_eq!(single(key, json!("abc")), redacted_len(key, "abc"));
    }

    #[rstest]
    #[case::snake_case("queue_paused")]
    #[case::kebab_case("ban-evasion-alt-of-bob")]
    #[case::single_word("spam")]
    fn token_shaped_reason_is_still_redacted(#[case] value: &str) {
        assert_eq!(
            single("reason", json!(value)),
            redacted_len("reason", value)
        );
    }

    #[rstest]
    fn handle_key_renders_identity_digest_of_its_value(
        #[values(
            "author",
            "display_name",
            "handle",
            "login",
            "nick",
            "user_login",
            "user_name",
            "username"
        )]
        key: &str,
    ) {
        assert_eq!(
            single(key, json!("bob")),
            format!("{{{key}=<redacted digest={}>}}", identity_digest("bob"))
        );
    }

    #[rstest]
    fn keys_near_handle_roster_are_not_digested(
        #[values("user", "name", "chatter_user_login", "Login", "displayName")] key: &str,
    ) {
        assert_eq!(single(key, json!("bob")), redacted_len(key, "bob"));
    }

    #[rstest]
    #[case::keyed_string(json!({ "message": "hi" }), "{message=<redacted len=2>}")]
    #[case::string_in_array(json!({ "ids": ["abc-123"] }), "{ids=[<redacted len=7>]}")]
    fn strings_outside_allowlist_degrade_to_character_count(
        #[case] payload: Value,
        #[case] expected: &str,
    ) {
        assert_eq!(project(payload), expected);
    }

    mod identity_object {
        use super::*;

        #[rstest]
        #[case::single_id(
            json!({ "user": { "id": "u1", "login": "bob", "display_name": "Bob", "message": "hi" } }),
            "{user={id=u1}}"
        )]
        #[case::two_ids(
            json!({ "user": { "id": "u1", "user_id": "u2", "login": "bob" } }),
            "{user={id=u1, user_id=u2}}"
        )]
        fn collapses_to_its_non_null_ids(#[case] payload: Value, #[case] expected: &str) {
            assert_eq!(project(payload), expected);
        }

        #[rstest]
        #[case::null_id(json!({ "user": { "id": Value::Null, "login": "bob" } }), "user")]
        #[case::no_id(json!({ "moderator": { "login": "bob", "role": "mod" } }), "moderator")]
        fn without_usable_ids_falls_back_to_handle_digests(
            #[case] payload: Value,
            #[case] key: &str,
        ) {
            assert_eq!(
                project(payload),
                format!(
                    "{{{key}={{login=<redacted digest={}>}}}}",
                    identity_digest("bob")
                )
            );
        }
    }

    #[rstest]
    #[case::no_handle_key(json!({ "queue": { "queue_id": "q1", "depth": 5 } }), ["queue_id=q1", "depth=5"])]
    #[case::non_string_handle(json!({ "user": { "login": 42, "depth": 5 } }), ["login=42", "depth=5"])]
    fn object_without_string_handle_key_keeps_every_field(
        #[case] payload: Value,
        #[case] entries: [&str; 2],
    ) {
        let rendered = project(payload);

        assert!(
            entries.iter().all(|entry| rendered.contains(entry)),
            "{rendered}"
        );
    }

    #[test]
    fn root_payload_keeps_every_field_and_digests_top_level_handles() {
        let rendered = project(json!({ "login": "bob", "message": "hi", "channel": "chan" }));
        let digest = format!("login=<redacted digest={}>", identity_digest("bob"));

        assert!(
            [
                digest.as_str(),
                "message=<redacted len=2>",
                "channel=<redacted len=4>"
            ]
            .iter()
            .all(|entry| rendered.contains(entry)),
            "{rendered}"
        );
    }

    mod identity_digest {
        use super::*;

        #[test]
        fn is_stable_within_run() {
            assert_eq!(identity_digest("bob"), identity_digest("bob"));
        }

        #[test]
        fn separates_handles() {
            assert_ne!(identity_digest("bob"), identity_digest("bobb"));
        }

        #[test]
        fn is_salted() {
            let mut unsalted = Sha256::new();
            unsalted.update(b"bob");
            let bare = forge_types::to_lower_hex(&unsalted.finalize()[..DIGEST_BYTES]);

            assert_ne!(identity_digest("bob"), bare);
        }

        #[test]
        fn renders_twelve_hex_digits() {
            assert_eq!(identity_digest("bob").len(), DIGEST_BYTES * 2);
        }
    }

    mod depth_cap {
        use super::*;

        #[rstest]
        #[case::object(json!({ "x": 1, "y": 2 }), "{x=1, y=2}")]
        #[case::array(json!([1, 2, 3]), "[1, 2, 3]")]
        fn container_below_cap_renders_its_content(#[case] leaf: Value, #[case] expected: &str) {
            assert_eq!(
                project(nest(MAX_DEPTH - 1, leaf)),
                nested_leaf(MAX_DEPTH - 1, expected)
            );
        }

        #[rstest]
        #[case::object(json!({ "x": 1, "y": 2 }), "{2 fields}")]
        #[case::array(json!([1, 2, 3]), "[3 items]")]
        fn container_at_cap_summarises_its_size(#[case] leaf: Value, #[case] expected: &str) {
            assert_eq!(
                project(nest(MAX_DEPTH, leaf)),
                nested_leaf(MAX_DEPTH, expected)
            );
        }

        #[test]
        fn nested_arrays_count_toward_cap() {
            let mut value = json!([1, 2, 3]);
            for _ in 0..MAX_DEPTH {
                value = json!([value]);
            }

            assert_eq!(
                project(value),
                format!(
                    "{}[3 items]{}",
                    "[".repeat(MAX_DEPTH),
                    "]".repeat(MAX_DEPTH)
                )
            );
        }
    }

    mod entry_cap {
        use super::*;

        fn elided_suffix(extra: usize) -> String {
            match extra {
                0 => String::new(),
                _ => format!(", +{extra} more"),
            }
        }

        #[rstest]
        #[case::at_cap(0)]
        #[case::one_past_cap(1)]
        fn object_fields_past_cap_are_elided_with_count(#[case] extra: usize) {
            let object: Map<String, Value> = (0..MAX_ENTRIES + extra)
                .map(|n| (format!("k{n:02}"), json!(n)))
                .collect();

            let rendered = project(json!({ "fields": object }));

            assert!(
                rendered.ends_with(&format!("k11=11{}}}}}", elided_suffix(extra))),
                "{rendered}"
            );
        }

        #[rstest]
        #[case::at_cap(0)]
        #[case::one_past_cap(1)]
        fn array_items_past_cap_are_elided_with_count(#[case] extra: usize) {
            let array: Vec<Value> = (0..MAX_ENTRIES + extra).map(|n| json!(n)).collect();

            let rendered = project(json!({ "items": array }));

            assert!(
                rendered.ends_with(&format!("11{}]}}", elided_suffix(extra))),
                "{rendered}"
            );
        }
    }

    #[test]
    fn no_viewer_authored_text_survives_chat_payload_projection() {
        const SENTINELS: &[&str] = &[
            "SENTINEL-CHANNEL",
            "SENTINEL-LOGIN",
            "SENTINEL-DISPLAY",
            "SENTINEL-ROLE",
            "SENTINEL-BODY",
            "SENTINEL-BADGE",
            "SENTINEL-COLOR",
        ];
        let rendered = project(json!({
            "channel": "SENTINEL-CHANNEL",
            "user": {
                "id": "u-1",
                "login": "SENTINEL-LOGIN",
                "display_name": "SENTINEL-DISPLAY",
                "roles": ["SENTINEL-ROLE"],
            },
            "message": "SENTINEL-BODY",
            "badges": ["SENTINEL-BADGE"],
            "color": "SENTINEL-COLOR",
        }));

        assert!(
            SENTINELS
                .iter()
                .all(|sentinel| !rendered.contains(sentinel)),
            "{rendered}"
        );
    }

    #[tokio::test]
    async fn bridge_drains_on_shutdown_while_bus_stays_open() {
        let bus = EventBus::new(
            Arc::new(crate::NullEventLogRepo),
            crate::EventBusConfig::default(),
        );
        let tasks = TaskOwner::new();
        spawn_event_log_bridge(Arc::clone(&bus), &tasks);
        tokio::task::yield_now().await;

        let stopped = tasks.shutdown(std::time::Duration::from_secs(30)).await;

        assert_eq!(stopped, forge_net::TaskShutdown::Drained);
    }
}
