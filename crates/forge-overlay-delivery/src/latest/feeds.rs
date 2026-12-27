use std::collections::BTreeMap;

use forge_events::{DonationReceived, Event, NowPlaying, PlaybackState, TypedEvent};
use forge_types::{
    CurrencyCode, LatestValue, MICROS_PER_MAJOR_UNIT, MoneyAmount, PlatformId, Variant,
    latest_fields,
};
use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SlotReading {
    Value(LatestValue),
    Ended { platform: String },
}

pub(crate) struct FeedContext<'a> {
    pub anonymous_name: &'a str,
}

pub(crate) const SUPER_CHAT_KIND: &str = "youtube.chat.super_chat";
pub(crate) const SUPER_STICKER_KIND: &str = "youtube.chat.super_sticker";
pub(crate) const CHEER_KIND: &str = "twitch.channel.cheer";

pub(crate) const BITS_UNIT: &str = "BITS";

const DONATION_KIND_DONATION: &str = "donation";
const DONATION_KIND_SUPER_CHAT: &str = "super_chat";
const DONATION_KIND_SUPER_STICKER: &str = "super_sticker";
const DONATION_KIND_CHEER: &str = "cheer";

const YOUTUBE_AUTHOR: &str = "author";
const YOUTUBE_AMOUNT_MICROS: &str = "amount_micros";
const YOUTUBE_CURRENCY: &str = "currency";
const TWITCH_BITS: &str = "bits";
const TWITCH_IS_ANONYMOUS: &str = "is_anonymous";
const TWITCH_USER: &str = "user";
const TWITCH_LOGIN: &str = "login";
const DISPLAY_NAME: &str = "display_name";

struct ShownAmount {
    micros: u64,
    major_units: f64,
    formatted: String,
    unit: String,
}

impl ShownAmount {
    fn money(amount: &MoneyAmount) -> Self {
        Self {
            micros: amount.micros(),
            major_units: amount.major_units(),
            formatted: amount.formatted(),
            unit: amount.currency().as_str().to_owned(),
        }
    }

    fn bits(bits: u64) -> Option<Self> {
        Some(Self {
            micros: bits.checked_mul(MICROS_PER_MAJOR_UNIT)?,
            major_units: bits as f64,
            formatted: format!("{bits} {BITS_UNIT}"),
            unit: BITS_UNIT.to_owned(),
        })
    }
}

fn donation_value(
    platform: &str,
    occurred_at: OffsetDateTime,
    donor_name: String,
    donation_kind: &str,
    amount: ShownAmount,
) -> SlotReading {
    let fields = BTreeMap::from([
        (
            latest_fields::USER_NAME.to_owned(),
            Variant::String(donor_name),
        ),
        (
            latest_fields::AMOUNT.to_owned(),
            Variant::Float(amount.major_units),
        ),
        (
            latest_fields::AMOUNT_MICROS.to_owned(),
            Variant::Int(i64::try_from(amount.micros).unwrap_or(i64::MAX)),
        ),
        (
            latest_fields::AMOUNT_FORMATTED.to_owned(),
            Variant::String(amount.formatted),
        ),
        (
            latest_fields::CURRENCY.to_owned(),
            Variant::String(amount.unit),
        ),
        (
            latest_fields::DONATION_KIND.to_owned(),
            Variant::String(donation_kind.to_owned()),
        ),
    ]);
    SlotReading::Value(LatestValue::new(platform, occurred_at, fields))
}

fn shown_name(name: Option<&str>, context: &FeedContext<'_>) -> String {
    name.map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(context.anonymous_name)
        .to_owned()
}

pub(crate) fn read_donation(event: &Event, _context: &FeedContext<'_>) -> Option<SlotReading> {
    let donation = DonationReceived::from_event(event)?;
    if event.is_rehearsal() || donation.amount_micros == 0 {
        return None;
    }
    let amount = ShownAmount::money(&donation.amount());
    Some(donation_value(
        donation.provider.as_str(),
        donation.occurred_at,
        donation.donor_name,
        DONATION_KIND_DONATION,
        amount,
    ))
}

fn read_youtube_support(
    event: &Event,
    context: &FeedContext<'_>,
    donation_kind: &str,
) -> Option<SlotReading> {
    let payload = &event.payload;
    let micros = payload.get(YOUTUBE_AMOUNT_MICROS)?.as_u64()?;
    if micros == 0 {
        return None;
    }
    let currency = CurrencyCode::parse(payload.get(YOUTUBE_CURRENCY)?.as_str()?).ok()?;
    let amount = MoneyAmount::from_micros(micros, currency);
    let author = payload
        .get(YOUTUBE_AUTHOR)
        .and_then(|author| author.get(DISPLAY_NAME))
        .and_then(|name| name.as_str());
    Some(donation_value(
        PlatformId::YouTube.as_str(),
        event.timestamp,
        shown_name(author, context),
        donation_kind,
        ShownAmount::money(&amount),
    ))
}

pub(crate) fn read_super_chat(event: &Event, context: &FeedContext<'_>) -> Option<SlotReading> {
    read_youtube_support(event, context, DONATION_KIND_SUPER_CHAT)
}

pub(crate) fn read_super_sticker(event: &Event, context: &FeedContext<'_>) -> Option<SlotReading> {
    read_youtube_support(event, context, DONATION_KIND_SUPER_STICKER)
}

pub(crate) fn read_cheer(event: &Event, context: &FeedContext<'_>) -> Option<SlotReading> {
    let payload = &event.payload;
    let bits = payload
        .get(TWITCH_BITS)?
        .as_u64()
        .filter(|bits| *bits > 0)?;
    let anonymous = payload
        .get(TWITCH_IS_ANONYMOUS)
        .and_then(|flag| flag.as_bool())
        .unwrap_or(false);
    let user = payload.get(TWITCH_USER);
    let display_name = user
        .and_then(|user| user.get(DISPLAY_NAME))
        .and_then(|name| name.as_str())
        .filter(|name| !name.trim().is_empty())
        .or_else(|| {
            user.and_then(|user| user.get(TWITCH_LOGIN))
                .and_then(|login| login.as_str())
        });
    let name = if anonymous { None } else { display_name };
    Some(donation_value(
        PlatformId::Twitch.as_str(),
        event.timestamp,
        shown_name(name, context),
        DONATION_KIND_CHEER,
        ShownAmount::bits(bits)?,
    ))
}

pub(crate) fn read_now_playing(event: &Event, _context: &FeedContext<'_>) -> Option<SlotReading> {
    let now_playing = NowPlaying::from_event(event)?;
    let platform = now_playing.producer.as_str().to_owned();
    if now_playing.state == PlaybackState::Stopped {
        return Some(SlotReading::Ended { platform });
    }
    let fields = BTreeMap::from([
        (
            latest_fields::TITLE.to_owned(),
            Variant::String(now_playing.title),
        ),
        (
            latest_fields::ARTIST.to_owned(),
            Variant::String(now_playing.artist),
        ),
        (
            latest_fields::ALBUM.to_owned(),
            Variant::String(now_playing.album.unwrap_or_default()),
        ),
        (
            latest_fields::ART.to_owned(),
            Variant::String(now_playing.art.unwrap_or_default()),
        ),
    ]);
    Some(SlotReading::Value(LatestValue::new(
        platform,
        now_playing.occurred_at,
        fields,
    )))
}

#[cfg(test)]
mod tests {
    use forge_events::EventSource;
    use forge_types::{DonorVisibility, IntegrationId};
    use rstest::rstest;
    use serde_json::{Value, json};

    use super::*;

    type Read = fn(&Event, &FeedContext<'_>) -> Option<SlotReading>;

    const ANONYMOUS: &str = "Anonymous donor";
    const PRIVATE_MESSAGE: &str = "my private message";

    fn context() -> FeedContext<'static> {
        FeedContext {
            anonymous_name: ANONYMOUS,
        }
    }

    fn occurred_at() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_790_000_000).unwrap()
    }

    fn event_at(source: EventSource, kind: &str, payload: Value) -> Event {
        let mut event = Event::new(source, kind, payload);
        event.timestamp = occurred_at() + time::Duration::seconds(5);
        event
    }

    fn donation_event(amount_micros: u64) -> Event {
        DonationReceived {
            provider: IntegrationId::new("donatello"),
            donation_id: "dl-1".to_owned(),
            donor_name: "Olena".to_owned(),
            donor_visibility: DonorVisibility::Named,
            message: Some(PRIVATE_MESSAGE.to_owned()),
            amount_micros,
            currency: CurrencyCode::parse("UAH").unwrap(),
            occurred_at: occurred_at(),
            is_test: false,
        }
        .into_event(EventSource::Donation, None)
    }

    fn youtube_event(kind: &str, micros: u64, currency: &str) -> Event {
        event_at(
            EventSource::YouTube,
            kind,
            json!({
                "amount_micros": micros,
                "currency": currency,
                "message": PRIVATE_MESSAGE,
                "author": { "channel_id": "UC1", "display_name": "Mykola" },
            }),
        )
    }

    fn cheer_event(bits: u64, anonymous: bool, display_name: &str, login: &str) -> Event {
        event_at(
            EventSource::Twitch,
            CHEER_KIND,
            json!({
                "bits": bits,
                "is_anonymous": anonymous,
                "message": PRIVATE_MESSAGE,
                "user": { "id": "1", "login": login, "display_name": display_name },
            }),
        )
    }

    fn value_of(reading: Option<SlotReading>) -> LatestValue {
        match reading {
            Some(SlotReading::Value(value)) => value,
            other => panic!("expected a recorded value, got {other:?}"),
        }
    }

    fn text(value: &LatestValue, field: &str) -> String {
        match value.fields().get(field) {
            Some(Variant::String(text)) => text.clone(),
            other => panic!("{field} is not a string: {other:?}"),
        }
    }

    fn later() -> OffsetDateTime {
        occurred_at() + time::Duration::seconds(5)
    }

    fn donation() -> (Event, Read) {
        (donation_event(12_500_000), read_donation)
    }

    fn super_chat() -> (Event, Read) {
        (
            youtube_event(SUPER_CHAT_KIND, 5_000_000, "USD"),
            read_super_chat,
        )
    }

    fn super_sticker() -> (Event, Read) {
        (
            youtube_event(SUPER_STICKER_KIND, 2_000_000, "EUR"),
            read_super_sticker,
        )
    }

    fn cheer() -> (Event, Read) {
        (
            cheer_event(500, false, "GenerousOne", "generous_one"),
            read_cheer,
        )
    }

    type Recorded = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        i64,
        OffsetDateTime,
    );

    #[rstest]
    #[case::donation(
        donation(),
        ("donatello", "Olena", "\u{20b4}12.50", "UAH", "donation", 12_500_000, occurred_at())
    )]
    #[case::super_chat(
        super_chat(),
        ("youtube", "Mykola", "$5", "USD", "super_chat", 5_000_000, later())
    )]
    #[case::super_sticker(
        super_sticker(),
        ("youtube", "Mykola", "\u{20ac}2", "EUR", "super_sticker", 2_000_000, later())
    )]
    #[case::cheer(
        cheer(),
        ("twitch", "GenerousOne", "500 BITS", "BITS", "cheer", 500_000_000, later())
    )]
    fn records_platform_donor_amount_and_kind(
        #[case] (event, read): (Event, Read),
        #[case] expected: Recorded,
    ) {
        let (platform, name, formatted, unit, kind, micros, when) = expected;
        let value = value_of(read(&event, &context()));

        assert_eq!(
            (
                value.platform(),
                text(&value, latest_fields::USER_NAME).as_str(),
                text(&value, latest_fields::AMOUNT_FORMATTED).as_str(),
                text(&value, latest_fields::CURRENCY).as_str(),
                text(&value, latest_fields::DONATION_KIND).as_str(),
                value.fields().get(latest_fields::AMOUNT_MICROS),
                value.occurred_at(),
            ),
            (
                platform,
                name,
                formatted,
                unit,
                kind,
                Some(&Variant::Int(micros)),
                when
            )
        );
    }

    #[test]
    fn cheer_amount_counts_bits_as_major_units() {
        let value = value_of(read_cheer(
            &cheer_event(500, false, "GenerousOne", "generous_one"),
            &context(),
        ));

        assert_eq!(
            value.fields().get(latest_fields::AMOUNT),
            Some(&Variant::Float(500.0))
        );
    }

    #[rstest]
    #[case::donation(donation_event(0), read_donation)]
    #[case::super_chat(youtube_event(SUPER_CHAT_KIND, 0, "USD"), read_super_chat)]
    #[case::super_sticker(youtube_event(SUPER_STICKER_KIND, 0, "USD"), read_super_sticker)]
    #[case::cheer(cheer_event(0, false, "GenerousOne", "generous_one"), read_cheer)]
    fn skips_zero_amount(#[case] event: Event, #[case] read: Read) {
        assert_eq!(read(&event, &context()), None);
    }

    #[test]
    fn skips_donation_marked_as_test() {
        let mut event = donation_event(12_500_000);
        event.payload["test"] = json!(true);

        assert_eq!(read_donation(&event, &context()), None);
    }

    #[rstest]
    #[case::empty(json!(""))]
    #[case::digit(json!("U5D"))]
    #[case::short(json!("US"))]
    #[case::word(json!("DOLLARS"))]
    #[case::missing(Value::Null)]
    fn skips_super_chat_without_valid_currency(#[case] currency: Value) {
        let mut event = youtube_event(SUPER_CHAT_KIND, 5_000_000, "USD");
        event.payload["currency"] = currency;

        assert_eq!(read_super_chat(&event, &context()), None);
    }

    #[rstest]
    #[case::anonymous(true, "GenerousOne", "generous_one", ANONYMOUS)]
    #[case::empty_display_name(false, "", "generous_one", "generous_one")]
    #[case::blank_display_name(false, "   ", "generous_one", "generous_one")]
    #[case::no_names(false, "", "", ANONYMOUS)]
    fn cheer_donor_name_falls_back_from_display_name_to_login(
        #[case] anonymous: bool,
        #[case] display_name: &str,
        #[case] login: &str,
        #[case] expected: &str,
    ) {
        let value = value_of(read_cheer(
            &cheer_event(100, anonymous, display_name, login),
            &context(),
        ));

        assert_eq!(text(&value, latest_fields::USER_NAME), expected);
    }

    #[test]
    fn super_chat_without_author_name_is_anonymous() {
        let mut event = youtube_event(SUPER_CHAT_KIND, 5_000_000, "USD");
        event.payload["author"] = json!({ "channel_id": "UC1" });

        let value = value_of(read_super_chat(&event, &context()));

        assert_eq!(text(&value, latest_fields::USER_NAME), ANONYMOUS);
    }

    #[rstest]
    #[case::donation(donation())]
    #[case::super_chat(super_chat())]
    #[case::super_sticker(super_sticker())]
    #[case::cheer(cheer())]
    fn recorded_value_omits_donor_message(#[case] (event, read): (Event, Read)) {
        let stored = value_of(read(&event, &context())).to_variant().to_json();

        assert!(!stored.to_string().contains(PRIVATE_MESSAGE));
    }
}
