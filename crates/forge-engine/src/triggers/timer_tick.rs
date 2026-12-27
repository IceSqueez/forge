use std::time::Duration;

use forge_events::{Event, EventSource, TimerTick, TypedEvent};
use forge_registry::{
    DurationBounds, EventFilter, FormField, KindPlatformContract, SubActionConfigExt,
    TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor, TriggerVariables,
    joined_condition,
};
use forge_types::{
    DeclaredVariable, MessageRef, SynthesisHint, TriggerConfig, TriggerInstanceId, UserText,
    Variant, VariantKind,
};

use crate::engine_messages;

pub const TIMER_TICK_KIND: &str = TimerTick::KIND;

const INSTANCE_ID_FIELD: &str = "instance_id";
const INTERVAL_MINUTES_FIELD: &str = "interval_minutes";
const MESSAGE_COUNT_FIELD: &str = "message_count";

const INTERVAL_MINUTES_KEY: &str = "interval_minutes";
const ONLY_WHILE_LIVE_KEY: &str = "only_while_live";
const MIN_CHAT_MESSAGES_KEY: &str = "min_chat_messages";

const MIN_INTERVAL_MINUTES: i64 = 1;
const MAX_INTERVAL_MINUTES: i64 = 1440;
const DEFAULT_INTERVAL_MINUTES: i64 = 30;
const MAX_MIN_CHAT_MESSAGES: i64 = 1000;
const SYNTHESIZED_MESSAGE_COUNT_CEILING: i64 = 50;
const SECONDS_PER_MINUTE: u64 = 60;

pub fn timer_every_message(interval_minutes: u32) -> MessageRef {
    engine_messages::condition_timer_every(i64::from(interval_minutes))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimerSchedule {
    pub interval_minutes: u32,
    pub only_while_live: bool,
    pub min_chat_messages: u32,
}

impl TimerSchedule {
    pub fn from_config(config: &TriggerConfig) -> Self {
        let interval_minutes = config
            .int(INTERVAL_MINUTES_KEY)
            .unwrap_or(DEFAULT_INTERVAL_MINUTES)
            .clamp(MIN_INTERVAL_MINUTES, MAX_INTERVAL_MINUTES);
        let min_chat_messages = config
            .int(MIN_CHAT_MESSAGES_KEY)
            .unwrap_or(0)
            .clamp(0, MAX_MIN_CHAT_MESSAGES);
        Self {
            interval_minutes: u32::try_from(interval_minutes).unwrap_or(u32::MAX),
            only_while_live: config.bool(ONLY_WHILE_LIVE_KEY).unwrap_or(false),
            min_chat_messages: u32::try_from(min_chat_messages).unwrap_or(u32::MAX),
        }
    }

    pub fn interval(&self) -> Duration {
        Duration::from_secs(u64::from(self.interval_minutes) * SECONDS_PER_MINUTE)
    }

    pub fn tick_event(&self, instance: TriggerInstanceId, message_count: u32) -> Event {
        TimerTick {
            instance_id: instance,
            interval_minutes: self.interval_minutes,
            message_count,
        }
        .into_event(EventSource::Timer, None)
    }
}

pub struct TimerTickDescriptor;

impl TriggerCatalogEntry for TimerTickDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Timer
    }

    fn label(&self) -> &str {
        "Interval timer"
    }

    fn summary(&self) -> &str {
        "Fires every N minutes, optionally only while live and after enough chat activity"
    }

    fn search_text(&self) -> &str {
        "timer interval every minutes repeat schedule reminder timed live chat activity"
    }

    fn icon_name(&self) -> &str {
        "clock"
    }
}

impl TriggerKindDescriptor for TimerTickDescriptor {
    fn id(&self) -> &str {
        TIMER_TICK_KIND
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::Universal
    }

    fn default_config(&self) -> TriggerConfig {
        let mut config = TriggerConfig::new();
        config.insert(
            INTERVAL_MINUTES_KEY.to_owned(),
            Variant::Int(DEFAULT_INTERVAL_MINUTES),
        );
        config.insert(ONLY_WHILE_LIVE_KEY.to_owned(), Variant::Bool(false));
        config.insert(MIN_CHAT_MESSAGES_KEY.to_owned(), Variant::Int(0));
        config
    }

    fn config_fields(&self) -> Vec<FormField> {
        vec![
            FormField::Duration {
                key: INTERVAL_MINUTES_KEY,
                label: "Interval",
                bounds: DurationBounds::in_minutes(MIN_INTERVAL_MINUTES, MAX_INTERVAL_MINUTES),
            },
            FormField::Toggle {
                key: ONLY_WHILE_LIVE_KEY,
                label: "Only while live",
            },
            FormField::Integer {
                key: MIN_CHAT_MESSAGES_KEY,
                label: "Minimum chat messages since last fire",
                min: 0,
                max: MAX_MIN_CHAT_MESSAGES,
            },
        ]
    }

    fn condition_display(&self, config: &TriggerConfig) -> UserText {
        let schedule = TimerSchedule::from_config(config);
        let mut parts = vec![timer_every_message(schedule.interval_minutes)];
        if schedule.only_while_live {
            parts.push(engine_messages::CONDITION_TIMER_LIVE_ONLY.into());
        }
        if schedule.min_chat_messages > 0 {
            parts.push(engine_messages::condition_timer_min_messages(i64::from(
                schedule.min_chat_messages,
            )));
        }
        joined_condition(parts)
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Timer),
            kind_prefix: Some(TIMER_TICK_KIND.to_owned()),
        }
    }

    fn matches_trigger(&self, _config: &TriggerConfig, _event: &Event) -> bool {
        true
    }

    fn targeted_instance_field(&self) -> Option<&'static str> {
        Some(INSTANCE_ID_FIELD)
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .event_specific(
                    DeclaredVariable {
                        name: "timer.interval_minutes".to_owned(),
                        kind: VariantKind::Int,
                        synthesis: Some(SynthesisHint::BoundedInt {
                            min: MIN_INTERVAL_MINUTES,
                            max: MAX_INTERVAL_MINUTES,
                        }),
                    },
                    |event| Variant::Int(payload_int(event, INTERVAL_MINUTES_FIELD)),
                )
                .event_specific(
                    DeclaredVariable {
                        name: "timer.message_count".to_owned(),
                        kind: VariantKind::Int,
                        synthesis: Some(SynthesisHint::BoundedInt {
                            min: 0,
                            max: SYNTHESIZED_MESSAGE_COUNT_CEILING,
                        }),
                    },
                    |event| Variant::Int(payload_int(event, MESSAGE_COUNT_FIELD)),
                ),
        )
    }
}

fn payload_int(event: &Event, field: &str) -> i64 {
    event
        .payload
        .get(field)
        .and_then(serde_json::Value::as_i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use forge_registry::{SynthesisSample, declared_variables, synthesize_args};
    use rstest::rstest;

    use super::*;

    fn config_with(key: &str, value: i64) -> TriggerConfig {
        let mut config = TimerTickDescriptor.default_config();
        config.insert(key.to_owned(), Variant::Int(value));
        config
    }

    mod timer_schedule {
        use super::*;

        #[rstest]
        #[case::below_minimum(0, 1)]
        #[case::minimum(1, 1)]
        #[case::inside_range(30, 30)]
        #[case::maximum(1440, 1440)]
        #[case::above_maximum(1441, 1440)]
        fn clamps_interval_to_one_minute_through_one_day(
            #[case] configured: i64,
            #[case] effective: u64,
        ) {
            let schedule =
                TimerSchedule::from_config(&config_with(INTERVAL_MINUTES_KEY, configured));

            assert_eq!(schedule.interval(), Duration::from_secs(effective * 60));
        }

        #[rstest]
        #[case::below_minimum(-1, 0)]
        #[case::minimum(0, 0)]
        #[case::maximum(1000, 1000)]
        #[case::above_maximum(1001, 1000)]
        fn clamps_min_chat_messages_to_zero_through_one_thousand(
            #[case] configured: i64,
            #[case] effective: u64,
        ) {
            let schedule =
                TimerSchedule::from_config(&config_with(MIN_CHAT_MESSAGES_KEY, configured));

            assert_eq!(u64::from(schedule.min_chat_messages), effective);
        }

        #[test]
        fn falls_back_to_thirty_minutes_when_interval_missing() {
            let schedule = TimerSchedule::from_config(&TriggerConfig::new());

            assert_eq!(schedule.interval(), Duration::from_secs(30 * 60));
        }

        #[test]
        fn tick_event_exposes_schedule_variables() {
            let schedule = TimerSchedule::from_config(&config_with(INTERVAL_MINUTES_KEY, 15));
            let event = schedule.tick_event(TriggerInstanceId::new(), 7);

            let args = TimerTickDescriptor.variables().unwrap().arg_stack(&event);

            assert_eq!(
                (
                    args.get("timer.interval_minutes").cloned(),
                    args.get("timer.message_count").cloned()
                ),
                (Some(Variant::Int(15)), Some(Variant::Int(7)))
            );
        }
    }

    mod config_fields {
        use super::*;

        #[test]
        fn interval_keeps_minute_base_with_one_through_one_day_bounds() {
            let bounds = TimerTickDescriptor
                .config_fields()
                .into_iter()
                .find_map(|field| match field {
                    FormField::Duration { key, bounds, .. } if key == INTERVAL_MINUTES_KEY => {
                        Some(bounds)
                    }
                    _ => None,
                });

            assert_eq!(bounds, Some(DurationBounds::in_minutes(1, 1_440)));
        }
    }

    mod synthesis {
        use super::*;

        #[rstest]
        #[case::interval("timer.interval_minutes", MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES)]
        #[case::message_count("timer.message_count", 0..=SYNTHESIZED_MESSAGE_COUNT_CEILING)]
        fn synthesizes_variable_within_its_bounds(
            #[case] name: &str,
            #[case] bounds: std::ops::RangeInclusive<i64>,
        ) {
            let variables = declared_variables(&TimerTickDescriptor).unwrap();

            let args = synthesize_args(
                &variables,
                &SynthesisSample::stable(TimerTickDescriptor.platform_contract()),
            );

            let value = args.get(name).cloned();
            assert!(
                matches!(value, Some(Variant::Int(n)) if bounds.contains(&n)),
                "{value:?}"
            );
        }
    }
}
