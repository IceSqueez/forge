use crate::option_choices::ChoiceOption;
use std::ops::RangeInclusive;

use forge_components::tr;
use forge_registry::{
    DURATION_UNIT_DAYS, DURATION_UNIT_HOURS, DURATION_UNIT_MILLISECONDS, DURATION_UNIT_MINUTES,
    DURATION_UNIT_SECONDS, DurationBounds, FormField, UnitAmountBounds,
};
use forge_types::{SubActionConfig, Variant};

use crate::option_labels::shared_option_label;

const DURATION_UNIT_PICKER_SUFFIX: &str = "#unit";

#[derive(Debug, Clone, Copy)]
pub enum AmountScale {
    StoredUnit {
        unit_key: &'static str,
        bounds: UnitAmountBounds,
    },
    Duration(DurationBounds),
}

pub struct AmountSeed {
    pub unit: String,
    pub amount: String,
}

impl AmountScale {
    pub fn of(spec: &FormField) -> Option<Self> {
        match spec {
            FormField::UnitAmount {
                unit_key, bounds, ..
            } => Some(Self::StoredUnit {
                unit_key,
                bounds: *bounds,
            }),
            FormField::Duration { bounds, .. } => Some(Self::Duration(*bounds)),
            _ => None,
        }
    }

    pub(crate) fn unit_picker_key(&self, key: &str) -> String {
        match self {
            Self::StoredUnit { unit_key, .. } => (*unit_key).to_owned(),
            Self::Duration(_) => format!("{key}{DURATION_UNIT_PICKER_SUFFIX}"),
        }
    }

    pub fn unit_options(&self) -> Vec<ChoiceOption> {
        match self {
            Self::StoredUnit { unit_key, bounds } => bounds
                .units
                .iter()
                .map(|unit| {
                    ChoiceOption::new(unit.value, shared_option_label(unit_key, unit.value))
                })
                .collect(),
            Self::Duration(bounds) => bounds
                .fitting_units()
                .map(|unit| ChoiceOption::new(unit.value, duration_unit_label(unit.value)))
                .collect(),
        }
    }

    pub(crate) fn range_for(&self, unit: &str) -> RangeInclusive<i64> {
        match self {
            Self::StoredUnit { bounds, .. } => bounds.range_for(unit),
            Self::Duration(bounds) => bounds.range_for(unit),
        }
    }

    pub fn seed(&self, key: &str, config: &SubActionConfig) -> AmountSeed {
        let stored_amount = stored_text(config, key);
        match self {
            Self::StoredUnit { unit_key, bounds } => AmountSeed {
                unit: bounds
                    .unit_or_first(&stored_text(config, unit_key))
                    .map(|unit| unit.value.to_owned())
                    .unwrap_or_default(),
                amount: stored_amount,
            },
            Self::Duration(bounds) => {
                let shown = stored_amount
                    .trim()
                    .parse::<i64>()
                    .ok()
                    .and_then(|stored| bounds.in_largest_exact_unit(stored));
                match shown {
                    Some((unit, amount)) => AmountSeed {
                        unit: unit.value.to_owned(),
                        amount: amount.to_string(),
                    },
                    None => AmountSeed {
                        unit: bounds
                            .fitting_units()
                            .next()
                            .map(|unit| unit.value.to_owned())
                            .unwrap_or_default(),
                        amount: stored_amount,
                    },
                }
            }
        }
    }

    pub(crate) fn amount_after_unit_switch(
        &self,
        typed: &str,
        from: &str,
        to: &str,
    ) -> Option<String> {
        let Self::Duration(bounds) = self else {
            return None;
        };
        let amount = typed.trim().parse::<i64>().ok()?;
        Some(bounds.nearest_amount_in(amount, from, to).to_string())
    }

    pub(crate) fn stored_values(
        &self,
        key: &str,
        unit: &str,
        amount: Option<i64>,
    ) -> Vec<(String, Variant)> {
        match self {
            Self::StoredUnit { unit_key, .. } => {
                std::iter::once(((*unit_key).to_owned(), Variant::String(unit.to_owned())))
                    .chain(amount.map(|amount| (key.to_owned(), Variant::Int(amount))))
                    .collect()
            }
            Self::Duration(bounds) => amount
                .map(|amount| {
                    (
                        key.to_owned(),
                        Variant::Int(bounds.stored_amount(unit, amount)),
                    )
                })
                .into_iter()
                .collect(),
        }
    }

    pub(crate) fn stored_keys<'a>(&self, key: &'a str) -> Vec<&'a str> {
        match self {
            Self::StoredUnit { unit_key, .. } => vec![key, unit_key],
            Self::Duration(_) => vec![key],
        }
    }
}

fn stored_text(config: &SubActionConfig, key: &str) -> String {
    config
        .get(key)
        .map(crate::config_text::editable_line)
        .unwrap_or_default()
}

fn duration_unit_label(unit: &str) -> String {
    match unit {
        DURATION_UNIT_MILLISECONDS => tr!("config_form_duration_unit_ms"),
        DURATION_UNIT_SECONDS => tr!("config_form_duration_unit_seconds"),
        DURATION_UNIT_MINUTES => tr!("config_form_duration_unit_minutes"),
        DURATION_UNIT_HOURS => tr!("config_form_duration_unit_hours"),
        DURATION_UNIT_DAYS => tr!("config_form_duration_unit_days"),
        _ => unit.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_registry::{AmountUnit, UnitAmountBounds};
    use rstest::rstest;

    const KEY: &str = "timeout_ms";
    const UNIT_KEY: &str = "delay_unit";
    const POLL: AmountScale = AmountScale::Duration(DurationBounds::in_millis(100, 30_000));
    const TIMEOUT: AmountScale = AmountScale::Duration(DurationBounds::in_millis(100, 600_000));
    const BAN: AmountScale = AmountScale::Duration(DurationBounds::in_seconds(1, 1_209_600));
    const INTERVAL: AmountScale = AmountScale::Duration(DurationBounds::in_minutes(1, 1_440));
    const STORED_UNIT: AmountScale = AmountScale::StoredUnit {
        unit_key: UNIT_KEY,
        bounds: UnitAmountBounds {
            min: 1,
            max_base_units: 120,
            units: &[
                AmountUnit {
                    value: "seconds",
                    base_units: 1,
                },
                AmountUnit {
                    value: "minutes",
                    base_units: 60,
                },
            ],
        },
    };

    fn stored(value: Option<Variant>) -> SubActionConfig {
        value
            .map(|value| (KEY.to_owned(), value))
            .into_iter()
            .collect()
    }

    fn shown(scale: AmountScale, value: Option<Variant>) -> (String, String) {
        let AmountSeed { unit, amount } = scale.seed(KEY, &stored(value));
        (unit, amount)
    }

    fn pair(unit: &str, amount: &str) -> (String, String) {
        (unit.to_owned(), amount.to_owned())
    }

    mod seed {
        use super::*;

        #[rstest]
        #[case::poll_millis(POLL, 500, DURATION_UNIT_MILLISECONDS, "500")]
        #[case::timeout_seconds(TIMEOUT, 30_000, DURATION_UNIT_SECONDS, "30")]
        #[case::timeout_minutes(TIMEOUT, 120_000, DURATION_UNIT_MINUTES, "2")]
        #[case::timeout_inexact_seconds_stay_millis(
            TIMEOUT,
            1_500,
            DURATION_UNIT_MILLISECONDS,
            "1500"
        )]
        #[case::timeout_zero(TIMEOUT, 0, DURATION_UNIT_MILLISECONDS, "0")]
        #[case::ban_minutes(BAN, 600, DURATION_UNIT_MINUTES, "10")]
        #[case::ban_days(BAN, 86_400, DURATION_UNIT_DAYS, "1")]
        #[case::ban_zero(BAN, 0, DURATION_UNIT_SECONDS, "0")]
        #[case::interval_inexact_hours_stay_minutes(INTERVAL, 90, DURATION_UNIT_MINUTES, "90")]
        #[case::interval_hours(INTERVAL, 120, DURATION_UNIT_HOURS, "2")]
        fn picks_largest_exact_unit(
            #[case] scale: AmountScale,
            #[case] stored_amount: i64,
            #[case] unit: &str,
            #[case] amount: &str,
        ) {
            assert_eq!(
                shown(scale, Some(Variant::Int(stored_amount))),
                pair(unit, amount)
            );
        }

        #[test]
        fn reads_numeric_text_like_number() {
            assert_eq!(
                shown(TIMEOUT, Some(Variant::String(" 2000 ".to_owned()))),
                pair(DURATION_UNIT_SECONDS, "2")
            );
        }

        #[rstest]
        #[case::missing(None, "")]
        #[case::placeholder(Some(Variant::String("%delay%".to_owned())), "%delay%")]
        fn keeps_non_number_verbatim_in_first_unit(
            #[case] value: Option<Variant>,
            #[case] amount: &str,
        ) {
            assert_eq!(
                shown(TIMEOUT, value),
                pair(DURATION_UNIT_MILLISECONDS, amount)
            );
        }
    }

    mod amount_after_unit_switch {
        use super::*;

        #[rstest]
        #[case::seconds_to_millis("2", DURATION_UNIT_SECONDS, DURATION_UNIT_MILLISECONDS, "2000")]
        #[case::padded_minutes_to_seconds(
            " 3 ",
            DURATION_UNIT_MINUTES,
            DURATION_UNIT_SECONDS,
            "180"
        )]
        #[case::millis_rounded_to_seconds(
            "1500",
            DURATION_UNIT_MILLISECONDS,
            DURATION_UNIT_SECONDS,
            "2"
        )]
        fn converts_to_nearest_whole_amount(
            #[case] typed: &str,
            #[case] from: &str,
            #[case] to: &str,
            #[case] expected: &str,
        ) {
            assert_eq!(
                TIMEOUT.amount_after_unit_switch(typed, from, to),
                Some(expected.to_owned())
            );
        }

        #[rstest]
        #[case::placeholder(TIMEOUT, "%delay%")]
        #[case::empty(TIMEOUT, "")]
        #[case::stored_unit_scale(STORED_UNIT, "2")]
        fn leaves_amount_untouched(#[case] scale: AmountScale, #[case] typed: &str) {
            assert_eq!(
                scale.amount_after_unit_switch(typed, "seconds", "minutes"),
                None
            );
        }
    }

    mod stored_values {
        use super::*;

        #[rstest]
        #[case::timeout_minutes(TIMEOUT, DURATION_UNIT_MINUTES, 2, 120_000)]
        #[case::ban_minutes(BAN, DURATION_UNIT_MINUTES, 2, 120)]
        #[case::interval_hours(INTERVAL, DURATION_UNIT_HOURS, 24, 1_440)]
        fn duration_stores_base_unit_amount_under_own_key(
            #[case] scale: AmountScale,
            #[case] unit: &str,
            #[case] amount: i64,
            #[case] expected: i64,
        ) {
            assert_eq!(
                scale.stored_values(KEY, unit, Some(amount)),
                [(KEY.to_owned(), Variant::Int(expected))]
            );
        }

        #[test]
        fn duration_without_parsed_amount_stores_nothing() {
            assert!(
                TIMEOUT
                    .stored_values(KEY, DURATION_UNIT_SECONDS, None)
                    .is_empty()
            );
        }

        #[test]
        fn unit_amount_stores_unit_beside_amount() {
            assert_eq!(
                STORED_UNIT.stored_values(KEY, "minutes", Some(2)),
                vec![
                    (UNIT_KEY.to_owned(), Variant::String("minutes".to_owned())),
                    (KEY.to_owned(), Variant::Int(2)),
                ]
            );
        }

        #[test]
        fn unit_amount_without_amount_stores_only_unit() {
            assert_eq!(
                STORED_UNIT.stored_values(KEY, "minutes", None),
                vec![(UNIT_KEY.to_owned(), Variant::String("minutes".to_owned()))]
            );
        }

        #[rstest]
        #[case::poll_min(POLL, 100)]
        #[case::poll_mid(POLL, 500)]
        #[case::poll_max(POLL, 30_000)]
        #[case::timeout_inexact(TIMEOUT, 1_500)]
        #[case::timeout_ninety_seconds(TIMEOUT, 90_000)]
        #[case::timeout_two_minutes(TIMEOUT, 120_000)]
        #[case::timeout_max(TIMEOUT, 600_000)]
        #[case::timeout_zero(TIMEOUT, 0)]
        #[case::ban_min(BAN, 1)]
        #[case::ban_ninety_seconds(BAN, 90)]
        #[case::ban_hour(BAN, 3_600)]
        #[case::ban_max(BAN, 1_209_600)]
        #[case::ban_zero(BAN, 0)]
        #[case::interval_min(INTERVAL, 1)]
        #[case::interval_half_hour(INTERVAL, 30)]
        #[case::interval_ninety_minutes(INTERVAL, 90)]
        #[case::interval_max(INTERVAL, 1_440)]
        fn unedited_duration_writes_back_stored_amount(
            #[case] scale: AmountScale,
            #[case] stored_amount: i64,
        ) {
            let AmountSeed { unit, amount } =
                scale.seed(KEY, &stored(Some(Variant::Int(stored_amount))));
            let amount = amount.parse::<i64>().ok();

            assert_eq!(
                scale.stored_values(KEY, &unit, amount),
                [(KEY.to_owned(), Variant::Int(stored_amount))]
            );
        }
    }

    mod unit_options {
        use super::*;

        #[test]
        fn stored_delay_units_read_in_ukrainian() {
            crate::test_support::install_language(forge_storage::Language::Uk);
            let delay = AmountScale::StoredUnit {
                unit_key: UNIT_KEY,
                bounds: UnitAmountBounds {
                    min: 1,
                    max_base_units: 1_440,
                    units: &[
                        AmountUnit {
                            value: "minutes",
                            base_units: 1,
                        },
                        AmountUnit {
                            value: "hours",
                            base_units: 60,
                        },
                        AmountUnit {
                            value: "days",
                            base_units: 1_440,
                        },
                    ],
                },
            };

            assert_eq!(
                delay.unit_options(),
                vec![
                    ChoiceOption::new("minutes", "Хвилини"),
                    ChoiceOption::new("hours", "Години"),
                    ChoiceOption::new("days", "Дні"),
                ]
            );
        }
    }
}
