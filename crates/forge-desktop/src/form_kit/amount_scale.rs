use crate::form_kit::option_choices::ChoiceOption;
use std::ops::RangeInclusive;

use forge_components::tr;
use forge_registry::{
    DURATION_UNIT_DAYS, DURATION_UNIT_HOURS, DURATION_UNIT_MILLISECONDS, DURATION_UNIT_MINUTES,
    DURATION_UNIT_SECONDS, DurationBounds, FormField, UnitAmountBounds,
};
use forge_types::{SubActionConfig, Variant};

use crate::form_kit::option_labels::shared_option_label;

const DURATION_UNIT_PICKER_SUFFIX: &str = "#unit";

#[derive(Debug, Clone, Copy)]
pub(crate) enum AmountScale {
    StoredUnit {
        unit_key: &'static str,
        bounds: UnitAmountBounds,
    },
    Duration(DurationBounds),
}

pub(crate) struct AmountSeed {
    pub(crate) unit: String,
    pub(crate) amount: String,
}

impl AmountScale {
    pub(crate) fn of(spec: &FormField) -> Option<Self> {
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

    pub(crate) fn unit_options(&self) -> Vec<ChoiceOption> {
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

    pub(crate) fn seed(&self, key: &str, config: &SubActionConfig) -> AmountSeed {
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
        .map(crate::form_kit::config_text::editable_line)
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

    #[test]
    fn a_stored_duration_seeds_in_the_largest_unit_that_shows_it_exactly() {
        for (scale, millis, expected) in [
            (POLL, 500, pair(DURATION_UNIT_MILLISECONDS, "500")),
            (TIMEOUT, 30_000, pair(DURATION_UNIT_SECONDS, "30")),
            (TIMEOUT, 120_000, pair(DURATION_UNIT_MINUTES, "2")),
            (TIMEOUT, 1_500, pair(DURATION_UNIT_MILLISECONDS, "1500")),
            (TIMEOUT, 0, pair(DURATION_UNIT_MILLISECONDS, "0")),
            (BAN, 600, pair(DURATION_UNIT_MINUTES, "10")),
            (BAN, 86_400, pair(DURATION_UNIT_DAYS, "1")),
            (BAN, 0, pair(DURATION_UNIT_SECONDS, "0")),
            (INTERVAL, 90, pair(DURATION_UNIT_MINUTES, "90")),
            (INTERVAL, 120, pair(DURATION_UNIT_HOURS, "2")),
        ] {
            assert_eq!(
                shown(scale, Some(Variant::Int(millis))),
                expected,
                "{millis} in {scale:?}"
            );
        }
    }

    #[test]
    fn a_duration_stored_as_numeric_text_seeds_like_the_number() {
        assert_eq!(
            shown(TIMEOUT, Some(Variant::String(" 2000 ".to_owned()))),
            pair(DURATION_UNIT_SECONDS, "2")
        );
    }

    #[test]
    fn a_missing_or_non_numeric_duration_seeds_verbatim_in_the_first_unit() {
        for (value, amount) in [
            (None, ""),
            (Some(Variant::String("%delay%".to_owned())), "%delay%"),
        ] {
            assert_eq!(
                shown(TIMEOUT, value.clone()),
                pair(DURATION_UNIT_MILLISECONDS, amount),
                "stored {value:?}"
            );
        }
    }

    #[test]
    fn switching_a_duration_unit_converts_the_typed_amount_to_the_nearest_whole_amount() {
        for (typed, from, to, expected) in [
            (
                "2",
                DURATION_UNIT_SECONDS,
                DURATION_UNIT_MILLISECONDS,
                "2000",
            ),
            (" 3 ", DURATION_UNIT_MINUTES, DURATION_UNIT_SECONDS, "180"),
            (
                "1500",
                DURATION_UNIT_MILLISECONDS,
                DURATION_UNIT_SECONDS,
                "2",
            ),
        ] {
            assert_eq!(
                TIMEOUT.amount_after_unit_switch(typed, from, to),
                Some(expected.to_owned()),
                "{typed:?} {from} -> {to}"
            );
        }
    }

    #[test]
    fn switching_units_leaves_non_numeric_text_and_stored_unit_amounts_untouched() {
        for (scale, typed) in [(TIMEOUT, "%delay%"), (TIMEOUT, ""), (STORED_UNIT, "2")] {
            assert_eq!(
                scale.amount_after_unit_switch(typed, "seconds", "minutes"),
                None,
                "{scale:?} typed {typed:?}"
            );
        }
    }

    #[test]
    fn a_duration_stores_only_its_base_unit_amount_under_its_own_key() {
        for (scale, unit, amount, expected) in [
            (TIMEOUT, DURATION_UNIT_MINUTES, 2, 120_000),
            (BAN, DURATION_UNIT_MINUTES, 2, 120),
            (INTERVAL, DURATION_UNIT_HOURS, 24, 1_440),
        ] {
            assert_eq!(
                scale.stored_values(KEY, unit, Some(amount)),
                [(KEY.to_owned(), Variant::Int(expected))],
                "{amount} {unit} in {scale:?}"
            );
        }
    }

    #[test]
    fn a_duration_with_no_parsed_amount_stores_nothing() {
        assert!(
            TIMEOUT
                .stored_values(KEY, DURATION_UNIT_SECONDS, None)
                .is_empty()
        );
    }

    #[test]
    fn a_unit_amount_stores_its_unit_and_its_amount_under_their_own_keys() {
        for (amount, expected) in [
            (
                Some(2),
                vec![
                    (UNIT_KEY.to_owned(), Variant::String("minutes".to_owned())),
                    (KEY.to_owned(), Variant::Int(2)),
                ],
            ),
            (
                None,
                vec![(UNIT_KEY.to_owned(), Variant::String("minutes".to_owned()))],
            ),
        ] {
            assert_eq!(
                STORED_UNIT.stored_values(KEY, "minutes", amount),
                expected,
                "amount {amount:?}"
            );
        }
    }

    #[test]
    fn saving_an_unedited_duration_writes_back_the_same_stored_amount() {
        for (scale, millis) in [
            (POLL, 100),
            (POLL, 500),
            (POLL, 30_000),
            (TIMEOUT, 1_500),
            (TIMEOUT, 90_000),
            (TIMEOUT, 120_000),
            (TIMEOUT, 600_000),
            (TIMEOUT, 0),
            (BAN, 1),
            (BAN, 90),
            (BAN, 3_600),
            (BAN, 1_209_600),
            (BAN, 0),
            (INTERVAL, 1),
            (INTERVAL, 30),
            (INTERVAL, 90),
            (INTERVAL, 1_440),
        ] {
            let AmountSeed { unit, amount } = scale.seed(KEY, &stored(Some(Variant::Int(millis))));
            let amount = amount.parse::<i64>().ok();

            assert_eq!(
                scale.stored_values(KEY, &unit, amount),
                [(KEY.to_owned(), Variant::Int(millis))],
                "{millis} in {scale:?} shown as {amount:?} {unit}"
            );
        }
    }

    #[test]
    fn stored_delay_units_read_in_ukrainian_instead_of_the_wire_value() {
        crate::app::i18n::install_language(forge_storage::Language::Uk);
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
