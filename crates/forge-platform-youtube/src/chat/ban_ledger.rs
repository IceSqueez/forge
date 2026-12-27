use forge_storage::{BanLedgerEntry, BanLedgerKey, BanOrigin};
use forge_types::PlatformId;
use serde_json::Value;
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};

pub(crate) const USER_BANNED_EVENT_TYPE: &str = "userBannedEvent";
const TEMPORARY_BAN_TYPE: &str = "temporary";

pub(crate) fn ban_ledger_key(
    broadcaster_channel_id: &str,
    viewer_channel_id: &str,
) -> BanLedgerKey {
    BanLedgerKey {
        platform: PlatformId::YouTube,
        channel_id: broadcaster_channel_id.to_owned(),
        viewer_id: viewer_channel_id.to_owned(),
    }
}

pub(crate) fn expiry_after(banned_at: OffsetDateTime, seconds: u64) -> Option<OffsetDateTime> {
    banned_at.checked_add(Duration::seconds(i64::try_from(seconds).ok()?))
}

pub(crate) fn observed_ban(
    item: &Value,
    broadcaster_channel_id: &str,
    now: OffsetDateTime,
) -> Option<BanLedgerEntry> {
    if broadcaster_channel_id.is_empty() {
        return None;
    }
    let snippet = item.get("snippet")?;
    let details = snippet.get("userBannedDetails")?;
    let banned_user = details.get("bannedUserDetails")?;
    let viewer_id = non_empty_str(banned_user, "channelId")?;
    let banned_at = non_empty_str(snippet, "publishedAt")
        .and_then(|raw| OffsetDateTime::parse(raw, &Rfc3339).ok())
        .unwrap_or(now);
    let is_temporary = non_empty_str(details, "banType")
        .is_some_and(|ban_type| ban_type.eq_ignore_ascii_case(TEMPORARY_BAN_TYPE));
    let expires_at = if is_temporary {
        Some(expiry_after(banned_at, ban_duration_seconds(details)?)?)
    } else {
        None
    };
    Some(BanLedgerEntry {
        key: ban_ledger_key(broadcaster_channel_id, viewer_id),
        viewer_name: non_empty_str(banned_user, "displayName")
            .unwrap_or(viewer_id)
            .to_owned(),
        reason: None,
        moderator: item
            .get("authorDetails")
            .and_then(|author| non_empty_str(author, "displayName"))
            .map(str::to_owned),
        banned_at,
        expires_at,
        platform_ban_id: None,
        origin: BanOrigin::Observed,
    })
}

fn ban_duration_seconds(details: &Value) -> Option<u64> {
    let raw = details.get("banDurationSeconds")?;
    raw.as_u64()
        .or_else(|| raw.as_str().and_then(|text| text.parse().ok()))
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

    use rstest::rstest;

    use super::*;

    const BROADCASTER: &str = "UCbroadcaster";
    const PUBLISHED_AT: &str = "2026-10-06T18:30:00Z";
    const BANNED_USER: &str = "/snippet/userBannedDetails/bannedUserDetails";

    fn now() -> OffsetDateTime {
        OffsetDateTime::parse("2026-10-06T20:00:00Z", &Rfc3339).unwrap()
    }

    fn published_at() -> OffsetDateTime {
        OffsetDateTime::parse(PUBLISHED_AT, &Rfc3339).unwrap()
    }

    fn ban_item() -> Value {
        json!({
            "id": "msg-1",
            "snippet": {
                "type": "userBannedEvent",
                "publishedAt": PUBLISHED_AT,
                "userBannedDetails": {
                    "bannedUserDetails": {
                        "channelId": "UCviewer",
                        "displayName": "Troll"
                    },
                    "banType": "permanent"
                }
            },
            "authorDetails": {
                "channelId": "UCmod",
                "displayName": "ModAlice"
            }
        })
    }

    fn with(mut item: Value, pointer: &str, value: Value) -> Value {
        *item.pointer_mut(pointer).expect("an existing field") = value;
        item
    }

    fn details(item: Value, ban_type: &str, duration: Option<Value>) -> Value {
        let mut item = with(item, "/snippet/userBannedDetails/banType", json!(ban_type));
        if let Some(duration) = duration {
            item["snippet"]["userBannedDetails"]["banDurationSeconds"] = duration;
        }
        item
    }

    mod observed_ban {
        use super::*;

        #[test]
        fn maps_permanent_ban_to_observed_row() {
            let entry = observed_ban(&ban_item(), BROADCASTER, now()).unwrap();

            assert_eq!(
                entry,
                BanLedgerEntry {
                    key: ban_ledger_key(BROADCASTER, "UCviewer"),
                    viewer_name: "Troll".to_owned(),
                    reason: None,
                    moderator: Some("ModAlice".to_owned()),
                    banned_at: published_at(),
                    expires_at: None,
                    platform_ban_id: None,
                    origin: BanOrigin::Observed,
                }
            );
        }
        #[rstest]
        #[case::empty_viewer_id(with(ban_item(), &format!("{BANNED_USER}/channelId"), json!("")), BROADCASTER)]
        #[case::null_viewer_id(with(ban_item(), &format!("{BANNED_USER}/channelId"), json!(null)), BROADCASTER)]
        #[case::missing_viewer_id(with(ban_item(), BANNED_USER, json!({"displayName": "Troll"})), BROADCASTER)]
        #[case::missing_details(with(ban_item(), "/snippet/userBannedDetails", json!(null)), BROADCASTER)]
        #[case::empty_broadcaster(ban_item(), "")]
        fn is_skipped_without_viewer_or_broadcaster(
            #[case] item: Value,
            #[case] broadcaster: &str,
        ) {
            assert!(observed_ban(&item, broadcaster, now()).is_none());
        }
        #[rstest]
        #[case::empty(json!(""))]
        #[case::null(json!(null))]
        fn name_falls_back_to_viewer_channel_id(#[case] missing: Value) {
            let item = with(ban_item(), &format!("{BANNED_USER}/displayName"), missing);

            let entry = observed_ban(&item, BROADCASTER, now()).unwrap();

            assert_eq!(entry.viewer_name, "UCviewer");
        }
        #[rstest]
        #[case::null(json!(null))]
        #[case::no_name(json!({"channelId": "UCmod"}))]
        #[case::blank_name(json!({"displayName": ""}))]
        fn has_no_moderator_when_author_is_missing(#[case] author: Value) {
            let item = with(ban_item(), "/authorDetails", author);

            let entry = observed_ban(&item, BROADCASTER, now()).unwrap();

            assert_eq!(entry.moderator, None);
        }
        #[rstest]
        #[case::empty(json!(""))]
        #[case::null(json!(null))]
        #[case::text(json!("yesterday"))]
        #[case::number(json!(1_790_000_000))]
        fn time_falls_back_to_now_when_published_at_is_unusable(#[case] published: Value) {
            let item = with(ban_item(), "/snippet/publishedAt", published);

            let entry = observed_ban(&item, BROADCASTER, now()).unwrap();

            assert_eq!(entry.banned_at, now());
        }
        #[rstest]
        #[case::integer("temporary", json!(600))]
        #[case::numeric_text("temporary", json!("600"))]
        #[case::uppercase_type("TEMPORARY", json!(600))]
        fn temporary_expires_duration_after_publication(
            #[case] ban_type: &str,
            #[case] duration: Value,
        ) {
            let item = details(ban_item(), ban_type, Some(duration));

            let entry = observed_ban(&item, BROADCASTER, now()).unwrap();

            assert_eq!(
                entry.expires_at,
                Some(published_at() + Duration::seconds(600))
            );
        }
        #[rstest]
        #[case::missing(None)]
        #[case::null(Some(json!(null)))]
        #[case::empty(Some(json!("")))]
        #[case::text(Some(json!("ten minutes")))]
        #[case::negative(Some(json!(-5)))]
        #[case::fractional(Some(json!(1.5)))]
        fn temporary_without_usable_duration_is_skipped(#[case] duration: Option<Value>) {
            let item = details(ban_item(), "temporary", duration);

            assert!(observed_ban(&item, BROADCASTER, now()).is_none());
        }

        #[test]
        fn permanent_ignores_duration() {
            let item = details(ban_item(), "permanent", Some(json!(600)));

            let entry = observed_ban(&item, BROADCASTER, now()).unwrap();

            assert_eq!(entry.expires_at, None);
        }
    }

    mod expiry_after {
        use super::*;

        #[rstest]
        #[case::zero(0, Some(now()))]
        #[case::ten_minutes(600, Some(now() + Duration::seconds(600)))]
        fn adds_term(#[case] seconds: u64, #[case] expected: Option<OffsetDateTime>) {
            assert_eq!(expiry_after(now(), seconds), expected);
        }

        #[rstest]
        #[case::i64_max(u64::try_from(i64::MAX).unwrap())]
        #[case::i64_max_plus_one(u64::try_from(i64::MAX).unwrap() + 1)]
        #[case::u64_max(u64::MAX)]
        fn rejects_overflow(#[case] seconds: u64) {
            assert_eq!(expiry_after(now(), seconds), None);
        }
    }
}
