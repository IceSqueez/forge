mod accent_split;
mod fields;
mod keys;
mod validation;

use forge_types::Variant;

use crate::catalog::descriptor::OverlayConfig;

pub use accent_split::with_split_accent;
pub(crate) use fields::*;
pub use keys::*;
pub use validation::{effective_overlay_config, hex_color_channels, validate_overlay_config};

pub(crate) fn read_str<'a>(config: &'a OverlayConfig, key: &str) -> &'a str {
    config
        .get(key)
        .and_then(Variant::as_str)
        .unwrap_or_default()
}

pub(crate) fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::validation::check_field;
    use super::*;
    use crate::catalog::descriptor::{
        ConfigSection, DeliveryDisposition, OverlayKindDescriptor, SectionedField,
    };
    use crate::error::OverlayError;
    use crate::files::assets::PageAssets;
    use crate::kinds::alert::AlertOverlayKind;
    use crate::kinds::chat::ChatOverlayKind;
    use crate::motion;
    use crate::render::preview::{PreviewComposition, PreviewShape, compose};
    use forge_registry::{AmountUnit, DurationBounds, FormField, UnitAmountBounds};
    use forge_types::MessageCode;
    use rstest::rstest;

    const PROBE_CODE: MessageCode = MessageCode::from_static("probe", "kind");

    const PROBE_TOGGLE: &str = "probe.toggle";
    const PROBE_INTEGER: &str = "probe.integer";
    const PROBE_OPTIONAL: &str = "probe.optional";
    const PROBE_INNER: &str = "probe.inner";
    const PROBE_INNER_OPTIONS: &[&str] = &["left", "right"];
    const PROBE_AMOUNT: &str = "probe.amount";
    const PROBE_AMOUNT_UNIT: &str = "probe.amount_unit";
    const PROBE_DURATION: &str = "probe.duration";
    const PROBE_DURATION_BOUNDS: DurationBounds = DurationBounds::in_millis(100, 600_000);
    const PROBE_AMOUNT_BOUNDS: UnitAmountBounds = UnitAmountBounds {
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
    };

    struct FieldProbeKind;

    impl OverlayKindDescriptor for FieldProbeKind {
        fn id(&self) -> &str {
            "probe"
        }

        fn label(&self) -> MessageCode {
            PROBE_CODE
        }

        fn summary(&self) -> MessageCode {
            PROBE_CODE
        }

        fn icon_name(&self) -> &str {
            ""
        }

        fn delivery_disposition(&self) -> DeliveryDisposition {
            DeliveryDisposition::Transient
        }

        fn order_sensitive(&self) -> bool {
            false
        }

        fn config_schema_version(&self) -> u32 {
            1
        }

        fn default_config(&self) -> OverlayConfig {
            OverlayConfig::new()
        }

        fn config_fields(&self) -> Vec<SectionedField> {
            vec![
                in_section(
                    ConfigSection::Timing,
                    FormField::Toggle {
                        key: PROBE_TOGGLE,
                        label: "Toggle",
                    },
                ),
                in_section(
                    ConfigSection::Timing,
                    FormField::Integer {
                        key: PROBE_INTEGER,
                        label: "Integer",
                        min: 0,
                        max: 10,
                    },
                ),
                in_section(
                    ConfigSection::Timing,
                    FormField::UnitAmount {
                        key: PROBE_AMOUNT,
                        label: "Amount",
                        unit_key: PROBE_AMOUNT_UNIT,
                        bounds: PROBE_AMOUNT_BOUNDS,
                    },
                ),
                in_section(
                    ConfigSection::Timing,
                    FormField::Duration {
                        key: PROBE_DURATION,
                        label: "Duration",
                        bounds: PROBE_DURATION_BOUNDS,
                    },
                ),
                in_section(
                    ConfigSection::Timing,
                    FormField::Optional {
                        key: PROBE_OPTIONAL,
                        label: "Optional",
                        inner: Box::new(FormField::Select {
                            key: PROBE_INNER,
                            label: "Inner",
                            options: PROBE_INNER_OPTIONS,
                        }),
                    },
                ),
            ]
        }

        fn preview(
            &self,
            config: &OverlayConfig,
            _: forge_types::NamesLanguage,
        ) -> PreviewComposition {
            compose(PreviewShape::Strip, None, config)
        }
        fn page_assets(&self) -> PageAssets {
            PageAssets {
                markup: "",
                style: "",
                behavior: "",
            }
        }
    }

    fn one(key: &str, value: Variant) -> OverlayConfig {
        OverlayConfig::from([(key.to_owned(), value)])
    }

    fn amount_in(amount: i64, unit: Option<&str>) -> OverlayConfig {
        let mut config = one(PROBE_AMOUNT, Variant::Int(amount));
        if let Some(unit) = unit {
            config.insert(PROBE_AMOUNT_UNIT.to_owned(), text(unit));
        }
        config
    }

    mod effective {
        use super::*;

        #[test]
        fn stored_value_wins_over_default() {
            let stored = one(HEADLINE, text("Custom headline"));

            let effective = effective_overlay_config(&AlertOverlayKind, &stored);

            assert_eq!(effective.get(HEADLINE), Some(&text("Custom headline")));
        }

        #[test]
        fn omitted_key_falls_back_to_default() {
            let defaults = AlertOverlayKind.default_config();

            let effective = effective_overlay_config(&AlertOverlayKind, &OverlayConfig::new());

            assert_eq!(effective.get(TEXT_COLOR), defaults.get(TEXT_COLOR));
        }

        #[test]
        fn keeps_key_from_newer_build() {
            let stored = one("vendor.future_key", Variant::Bool(true));

            let effective = effective_overlay_config(&AlertOverlayKind, &stored);

            assert_eq!(
                effective.get("vendor.future_key"),
                Some(&Variant::Bool(true))
            );
        }

        enum Expected {
            KindDefault,
            Stored(&'static str),
        }

        #[rstest]
        #[case::nothing_stored(&[], Expected::KindDefault, Expected::KindDefault)]
        #[case::only_legacy_accent(&[(ACCENT, "red")], Expected::Stored("red"), Expected::Stored("red"))]
        #[case::accent_with_text_color(
            &[(ACCENT, "red"), (TEXT_COLOR, "sky")],
            Expected::Stored("sky"),
            Expected::Stored("red")
        )]
        #[case::accent_with_border_color(
            &[(ACCENT, "red"), (BORDER_COLOR, "#102030")],
            Expected::Stored("red"),
            Expected::Stored("#102030")
        )]
        #[case::only_border_color(
            &[(BORDER_COLOR, "green")],
            Expected::KindDefault,
            Expected::Stored("green")
        )]
        fn color_resolves_stored_key_then_accent_then_default(
            #[case] stored: &[(&str, &str)],
            #[case] expected_text: Expected,
            #[case] expected_border: Expected,
        ) {
            let defaults = AlertOverlayKind.default_config();
            let resolve = |expected: Expected, key: &str| match expected {
                Expected::KindDefault => defaults.get(key).cloned(),
                Expected::Stored(value) => Some(text(value)),
            };
            let stored: OverlayConfig = stored
                .iter()
                .map(|(key, value)| ((*key).to_owned(), text(value)))
                .collect();

            let effective = effective_overlay_config(&AlertOverlayKind, &stored);

            assert_eq!(
                (
                    effective.get(TEXT_COLOR).cloned(),
                    effective.get(BORDER_COLOR).cloned()
                ),
                (
                    resolve(expected_text, TEXT_COLOR),
                    resolve(expected_border, BORDER_COLOR)
                )
            );
        }
    }

    mod validate {
        use super::*;

        #[test]
        fn accepts_empty_config() {
            assert!(validate_overlay_config(&AlertOverlayKind, &OverlayConfig::new()).is_ok());
        }

        #[test]
        fn ignores_undeclared_keys() {
            let config = one(
                "vendor.future_key",
                Variant::Array(vec![Variant::Int(1), Variant::Bool(false)]),
            );

            assert!(validate_overlay_config(&AlertOverlayKind, &config).is_ok());
        }

        #[rstest]
        #[case::alert_text_color(&AlertOverlayKind, TEXT_COLOR, "teal")]
        #[case::alert_border_color(&AlertOverlayKind, BORDER_COLOR, "teal")]
        #[case::alert_font(&AlertOverlayKind, FONT, "Comic Sans")]
        #[case::alert_entrance(&AlertOverlayKind, motion::ENTRANCE, "shatter")]
        #[case::alert_exit(&AlertOverlayKind, motion::EXIT, "typewriter")]
        #[case::alert_text_effect(&AlertOverlayKind, motion::TEXT_EFFECT, "burst")]
        #[case::alert_intensity(&AlertOverlayKind, motion::INTENSITY, "extreme")]
        #[case::chat_entrance(&ChatOverlayKind, motion::ENTRANCE, "explode")]
        #[case::empty_text_color(&AlertOverlayKind, TEXT_COLOR, "")]
        #[case::empty_border_color(&AlertOverlayKind, BORDER_COLOR, "")]
        #[case::chat_position(&ChatOverlayKind, POSITION, "diagonal")]
        #[case::chat_retired_center_position(&ChatOverlayKind, POSITION, "center")]
        fn rejects_unlisted_choice(
            #[case] descriptor: &dyn OverlayKindDescriptor,
            #[case] key: &str,
            #[case] value: &str,
        ) {
            let err = validate_overlay_config(descriptor, &one(key, text(value)))
                .expect_err("an unlisted choice must be rejected");

            assert!(
                matches!(&err, OverlayError::UnknownChoice { key: k, value: v } if k == key && v == value),
                "{err:?}"
            );
        }

        #[rstest]
        #[case::headline_int(&AlertOverlayKind, HEADLINE, Variant::Int(1))]
        #[case::text_color_bool(&AlertOverlayKind, TEXT_COLOR, Variant::Bool(true))]
        #[case::border_color_bool(&AlertOverlayKind, BORDER_COLOR, Variant::Bool(true))]
        #[case::font_array(&AlertOverlayKind, FONT, Variant::Array(Vec::new()))]
        #[case::duration_text(&AlertOverlayKind, DURATION, text("5"))]
        #[case::duration_float(&AlertOverlayKind, DURATION, Variant::Float(5.0))]
        #[case::toggle_text(&FieldProbeKind, PROBE_TOGGLE, text("yes"))]
        #[case::integer_bool(&FieldProbeKind, PROBE_INTEGER, Variant::Bool(true))]
        #[case::optional_int(&FieldProbeKind, PROBE_OPTIONAL, Variant::Int(1))]
        #[case::amount_text(&FieldProbeKind, PROBE_AMOUNT, text("2"))]
        #[case::amount_unit_int(&FieldProbeKind, PROBE_AMOUNT_UNIT, Variant::Int(60))]
        #[case::millis_duration_text(&FieldProbeKind, PROBE_DURATION, text("2000"))]
        fn rejects_wrong_value_type(
            #[case] descriptor: &dyn OverlayKindDescriptor,
            #[case] key: &str,
            #[case] value: Variant,
        ) {
            let err = validate_overlay_config(descriptor, &one(key, value))
                .expect_err("a value of the wrong shape must be rejected");

            assert!(
                matches!(&err, OverlayError::WrongType { key: k, .. } if k == key),
                "{err:?}"
            );
        }

        #[rstest]
        #[case::min(DURATION_MIN_SECS)]
        #[case::min_plus_one(DURATION_MIN_SECS + 1)]
        #[case::max_minus_one(DURATION_MAX_SECS - 1)]
        #[case::max(DURATION_MAX_SECS)]
        fn accepts_duration_inside_bounds(#[case] seconds: i64) {
            assert!(
                validate_overlay_config(&AlertOverlayKind, &one(DURATION, Variant::Int(seconds)))
                    .is_ok()
            );
        }

        #[rstest]
        #[case::min_minus_one(DURATION_MIN_SECS - 1)]
        #[case::max_plus_one(DURATION_MAX_SECS + 1)]
        #[case::i64_min(i64::MIN)]
        #[case::i64_max(i64::MAX)]
        fn rejects_duration_outside_bounds(#[case] seconds: i64) {
            let err =
                validate_overlay_config(&AlertOverlayKind, &one(DURATION, Variant::Int(seconds)))
                    .expect_err("a duration outside the slider range must be rejected");

            assert!(
                matches!(&err, OverlayError::OutOfRange { key, .. } if key == DURATION),
                "{err:?}"
            );
        }

        #[rstest]
        #[case::seconds_at_max(120, Some("seconds"))]
        #[case::seconds_at_min(1, Some("seconds"))]
        #[case::minutes_at_max(2, Some("minutes"))]
        #[case::minutes_at_min(1, Some("minutes"))]
        #[case::no_unit_reads_as_base(120, None)]
        #[case::unknown_unit_reads_as_base(120, Some("hours"))]
        fn accepts_unit_amount_within_unit_bound(#[case] amount: i64, #[case] unit: Option<&str>) {
            assert!(validate_overlay_config(&FieldProbeKind, &amount_in(amount, unit)).is_ok());
        }

        #[rstest]
        #[case::seconds_over_max(121, Some("seconds"), 120)]
        #[case::minutes_over_max(3, Some("minutes"), 2)]
        #[case::minutes_under_min(0, Some("minutes"), 2)]
        #[case::no_unit_over_base_max(121, None, 120)]
        #[case::unknown_unit_over_base_max(121, Some("hours"), 120)]
        fn rejects_unit_amount_past_unit_bound(
            #[case] amount: i64,
            #[case] unit: Option<&str>,
            #[case] expected_max: i64,
        ) {
            let err = validate_overlay_config(&FieldProbeKind, &amount_in(amount, unit))
                .expect_err("an amount outside its unit's range must be rejected");

            assert!(
                matches!(
                    &err,
                    OverlayError::OutOfRange { key, min: 1, max } if key == PROBE_AMOUNT && *max == expected_max
                ),
                "{err:?}"
            );
        }

        #[rstest]
        #[case::at_min(100)]
        #[case::at_max(600_000)]
        fn accepts_millisecond_duration_inside_bounds(#[case] millis: i64) {
            assert!(
                validate_overlay_config(
                    &FieldProbeKind,
                    &one(PROBE_DURATION, Variant::Int(millis))
                )
                .is_ok()
            );
        }

        #[rstest]
        #[case::below_min(99)]
        #[case::above_max(600_001)]
        #[case::i64_min(i64::MIN)]
        fn rejects_millisecond_duration_outside_bounds(#[case] millis: i64) {
            let err = validate_overlay_config(
                &FieldProbeKind,
                &one(PROBE_DURATION, Variant::Int(millis)),
            )
            .expect_err("a duration outside its bounds must be rejected");

            assert!(
                matches!(
                    &err,
                    OverlayError::OutOfRange { key, min: 100, max: 600_000 } if key == PROBE_DURATION
                ),
                "{err:?}"
            );
        }

        #[test]
        fn rejects_invalid_value_inside_optional() {
            let config = OverlayConfig::from([
                (PROBE_OPTIONAL.to_owned(), Variant::Bool(true)),
                (PROBE_INNER.to_owned(), text("sideways")),
            ]);

            let err = validate_overlay_config(&FieldProbeKind, &config)
                .expect_err("the wrapped field keeps its own constraints");

            assert!(
                matches!(&err, OverlayError::UnknownChoice { key, .. } if key == PROBE_INNER),
                "{err:?}"
            );
        }
    }

    mod check_field {
        use super::*;

        #[rstest]
        #[case::below_zero(-1, false)]
        #[case::zero(0, true)]
        #[case::count_minus_one(15, true)]
        #[case::count(16, false)]
        fn one_based_integer_accepts_zero_to_count_minus_one(
            #[case] stored: i64,
            #[case] accepted: bool,
        ) {
            let field = FormField::OneBasedInteger {
                key: PROBE_INTEGER,
                label: "Channel",
                count: 16,
            };

            assert_eq!(
                check_field(&field, &one(PROBE_INTEGER, Variant::Int(stored))).is_ok(),
                accepted
            );
        }
    }
}
