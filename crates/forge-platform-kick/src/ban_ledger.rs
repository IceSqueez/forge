use forge_storage::{BanLedgerEntry, BanLedgerKey, BanOrigin};
use forge_types::PlatformId;
use serde_json::Value;
use time::{Duration, OffsetDateTime};

use crate::vocabulary::fields::{entity, moderation};

pub(crate) fn ban_ledger_key(broadcaster_user_id: u64, viewer_user_id: &str) -> BanLedgerKey {
    BanLedgerKey {
        platform: PlatformId::Kick,
        channel_id: broadcaster_user_id.to_string(),
        viewer_id: viewer_user_id.to_owned(),
    }
}

pub(crate) fn timeout_term_minutes(minutes: u32) -> Duration {
    Duration::minutes(i64::from(minutes))
}

pub(crate) fn issued_ban(
    key: BanLedgerKey,
    viewer_name: String,
    reason: Option<String>,
    banned_at: OffsetDateTime,
    term: Option<Duration>,
) -> BanLedgerEntry {
    BanLedgerEntry {
        key,
        viewer_name,
        reason,
        moderator: None,
        banned_at,
        expires_at: term.and_then(|term| banned_at.checked_add(term)),
        platform_ban_id: None,
        origin: BanOrigin::IssuedByForge,
    }
}

pub(crate) fn observed_ban(
    payload: &Value,
    broadcaster_user_id: u64,
    banned_at: OffsetDateTime,
) -> Option<BanLedgerEntry> {
    let banned_user = payload.get(moderation::BANNED_USER)?;
    let viewer_id = banned_user.get(entity::ID)?.as_u64()?.to_string();
    let expires_at = match payload
        .get(moderation::DURATION_SECONDS)
        .and_then(Value::as_u64)
    {
        Some(seconds) => {
            Some(banned_at.checked_add(Duration::seconds(i64::try_from(seconds).ok()?))?)
        }
        None => None,
    };
    Some(BanLedgerEntry {
        viewer_name: non_empty_str(banned_user, entity::USERNAME)
            .unwrap_or(&viewer_id)
            .to_owned(),
        key: ban_ledger_key(broadcaster_user_id, &viewer_id),
        reason: non_empty_str(payload, moderation::REASON).map(str::to_owned),
        moderator: payload
            .get(moderation::MODERATOR)
            .and_then(|moderator| non_empty_str(moderator, entity::USERNAME))
            .map(str::to_owned),
        banned_at,
        expires_at,
        platform_ban_id: None,
        origin: BanOrigin::Observed,
    })
}

fn non_empty_str<'a>(object: &'a Value, field: &str) -> Option<&'a str> {
    object
        .get(field)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::pusher::chat::build_event;
    use crate::pusher::normalize::ChatAuthors;

    fn banned_at() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_791_316_800).unwrap()
    }

    fn observed_from_wire(raw: Value) -> Option<BanLedgerEntry> {
        let event = build_event(
            "App\\Events\\UserBannedEvent",
            raw,
            ChatAuthors::of_streamer(42),
        )
        .unwrap();
        observed_ban(&event.payload, 42, banned_at())
    }

    mod observed_ban {
        use super::*;

        use rstest::rstest;

        #[test]
        fn records_full_entry_under_broadcaster() {
            let entry = observed_from_wire(json!({
                "user": { "id": 77, "username": "Troll" },
                "banned_by": { "id": 2, "username": "ModAlice" },
                "permanent_ban_reason": "spam"
            }));

            assert_eq!(
                entry,
                Some(BanLedgerEntry {
                    key: BanLedgerKey {
                        platform: PlatformId::Kick,
                        channel_id: "42".to_owned(),
                        viewer_id: "77".to_owned(),
                    },
                    viewer_name: "Troll".to_owned(),
                    reason: Some("spam".to_owned()),
                    moderator: Some("ModAlice".to_owned()),
                    banned_at: banned_at(),
                    expires_at: None,
                    platform_ban_id: None,
                    origin: BanOrigin::Observed,
                })
            );
        }

        #[rstest]
        #[case::permanent(None, None)]
        #[case::one_second(Some(1), Some(Duration::seconds(1)))]
        #[case::five_minutes(Some(300), Some(Duration::minutes(5)))]
        #[case::one_week(Some(604_800), Some(Duration::days(7)))]
        fn expires_duration_seconds_after_ban(
            #[case] duration: Option<i64>,
            #[case] expected_after: Option<Duration>,
        ) {
            let mut raw = json!({ "user": { "id": 77, "username": "Troll" } });
            if let Some(seconds) = duration {
                raw["duration"] = json!(seconds);
            }

            let entry = observed_from_wire(raw).unwrap();

            assert_eq!(
                entry.expires_at,
                expected_after.map(|after| banned_at() + after)
            );
        }

        fn ban_with_blank_names() -> BanLedgerEntry {
            observed_from_wire(json!({
                "user": { "id": 77, "username": "" },
                "banned_by": { "id": 2, "username": "" },
                "permanent_ban_reason": ""
            }))
            .unwrap()
        }

        #[test]
        fn name_falls_back_to_viewer_id() {
            assert_eq!(ban_with_blank_names().viewer_name, "77");
        }

        #[test]
        fn drops_empty_moderator_with_reason() {
            let entry = ban_with_blank_names();
            assert_eq!((entry.moderator, entry.reason), (None, None));
        }

        #[rstest]
        #[case::missing_id(json!({ "user": { "username": "Troll" } }))]
        #[case::string_id(json!({ "user": { "id": "77", "username": "Troll" } }))]
        #[case::no_user(json!({ "banned_by": { "id": 2, "username": "ModAlice" } }))]
        fn is_skipped_without_numeric_viewer_id(#[case] raw: Value) {
            assert_eq!(observed_from_wire(raw), None);
        }
    }
}
