use forge_events::{Event, EventSeverity, EventSource};
use forge_types::{DataOrigin, EventId};
use serde::Deserialize;
use serde_json::Value;
use time::OffsetDateTime;

#[derive(Deserialize)]
struct PushFrame {
    #[serde(rename = "timeStamp", with = "time::serde::rfc3339")]
    time_stamp: OffsetDateTime,
    event: PushEnvelope,
    data: Value,
}

#[derive(Deserialize)]
struct PushEnvelope {
    source: EventSource,
    #[serde(rename = "type")]
    kind: String,
    id: EventId,
    #[serde(rename = "causedBy", default)]
    caused_by: Option<EventId>,
    replay: bool,
}

pub(crate) fn decode_push(frame: Value) -> Result<Event, serde_json::Error> {
    let PushFrame {
        time_stamp,
        event,
        data,
    } = serde_json::from_value(frame)?;
    Ok(Event {
        id: event.id,
        source: event.source,
        kind: event.kind,
        timestamp: time_stamp,
        payload: data,
        caused_by: event.caused_by,
        replay: event.replay,
        causation_depth: 0,
        severity: EventSeverity::Neutral,
        data_origin: event.source.platform_origin_or(match event.caused_by {
            Some(_) => DataOrigin::Unattributed,
            None => DataOrigin::Local,
        }),
    })
}

pub(crate) fn decode_history_entry(entry: Value) -> Result<Event, serde_json::Error> {
    serde_json::from_value(entry)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use time::format_description::well_known::Rfc3339;
    use time::macros::datetime;

    use super::*;
    use forge_events::{ActionDone, TypedEvent};
    use forge_platform_twitch::vocabulary::event_kinds::CHANNEL_CHAT_MESSAGE;
    use forge_types::PlatformId;
    use rstest::rstest;

    fn push_frame(event: &Event) -> Value {
        let mut envelope = json!({
            "source": event.source,
            "type": event.kind,
            "id": event.id,
            "replay": event.replay,
        });
        if let Some(cause) = event.caused_by {
            envelope["causedBy"] = json!(cause);
        }
        json!({
            "timeStamp": event.timestamp.format(&Rfc3339).unwrap(),
            "event": envelope,
            "data": event.payload,
        })
    }

    fn platform_root() -> Event {
        Event {
            id: EventId::new(),
            source: EventSource::Twitch,
            kind: CHANNEL_CHAT_MESSAGE.to_owned(),
            timestamp: datetime!(2026-09-13 12:00:00 UTC),
            payload: json!({ "user": { "login": "лісоруб" }, "text": "привіт 👋" }),
            caused_by: None,
            replay: false,
            causation_depth: 0,
            severity: Default::default(),
            data_origin: DataOrigin::Platform(PlatformId::Twitch),
        }
    }

    fn replayed_effect() -> Event {
        Event {
            id: EventId::new(),
            source: EventSource::YouTube,
            kind: ActionDone::KIND.to_owned(),
            timestamp: datetime!(2026-09-13 12:00:00.123456789 UTC),
            payload: Value::Null,
            caused_by: Some(EventId::new()),
            replay: true,
            causation_depth: 0,
            severity: Default::default(),
            data_origin: DataOrigin::Platform(PlatformId::YouTube),
        }
    }

    fn local_root() -> Event {
        Event {
            id: EventId::new(),
            source: EventSource::Core,
            kind: ActionDone::KIND.to_owned(),
            timestamp: datetime!(2026-09-13 12:00:01 UTC),
            payload: Value::Null,
            caused_by: None,
            replay: false,
            causation_depth: 0,
            severity: Default::default(),
            data_origin: DataOrigin::Local,
        }
    }

    fn unattributed_effect() -> Event {
        Event {
            caused_by: Some(EventId::new()),
            data_origin: DataOrigin::Unattributed,
            ..local_root()
        }
    }

    fn via_push_frame(event: &Event) -> Event {
        decode_push(push_frame(event)).unwrap()
    }

    fn via_history_entry(event: &Event) -> Event {
        decode_history_entry(serde_json::to_value(event).unwrap()).unwrap()
    }

    mod decode {
        use super::*;

        #[rstest]
        fn yields_event_from(
            #[values(via_push_frame, via_history_entry)] decode: fn(&Event) -> Event,
            #[values(
                platform_root(),
                replayed_effect(),
                local_root(),
                unattributed_effect()
            )]
            event: Event,
        ) {
            let expected = serde_json::to_value(&event).unwrap();
            assert_eq!(serde_json::to_value(decode(&event)).unwrap(), expected);
        }

        #[rstest]
        #[case::empty_timestamp(|f: &mut Value| f["timeStamp"] = json!(""))]
        #[case::unknown_source(|f: &mut Value| f["event"]["source"] = json!("trovo"))]
        #[case::snake_case_kind_key(|f: &mut Value| {
            let kind = f["event"]["type"].take();
            f["event"]["kind"] = kind;
            f["event"].as_object_mut().unwrap().remove("type");
        })]
        #[case::missing_id(|f: &mut Value| {
            f["event"].as_object_mut().unwrap().remove("id");
        })]
        #[case::non_ulid_cause(|f: &mut Value| f["event"]["causedBy"] = json!("not-an-id"))]
        #[case::missing_data(|f: &mut Value| {
            f.as_object_mut().unwrap().remove("data");
        })]
        fn rejects_push_frame(#[case] mutate: fn(&mut Value)) {
            let mut frame = push_frame(&platform_root());
            mutate(&mut frame);
            assert!(decode_push(frame).is_err());
        }
    }
}
