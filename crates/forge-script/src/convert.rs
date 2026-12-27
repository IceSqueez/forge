use crate::error::ScriptError;
use std::collections::BTreeMap;

use forge_types::{VARIANT_MAX_COLLECTION_LEN, VARIANT_MAX_DEPTH, Variant, datetime_to_text};
use time::OffsetDateTime;

const DATETIME_TYPE_NAME: &str = "datetime";

pub(crate) fn register_variant_types(engine: &mut rhai::Engine) {
    engine.register_type_with_name::<OffsetDateTime>(DATETIME_TYPE_NAME);
    engine.register_fn("to_string", |dt: &mut OffsetDateTime| datetime_to_text(dt));
    engine.register_fn("to_debug", |dt: &mut OffsetDateTime| datetime_to_text(dt));
    engine.register_fn("==", |a: OffsetDateTime, b: OffsetDateTime| a == b);
    engine.register_fn("!=", |a: OffsetDateTime, b: OffsetDateTime| a != b);
    engine.register_fn("<", |a: OffsetDateTime, b: OffsetDateTime| a < b);
    engine.register_fn("<=", |a: OffsetDateTime, b: OffsetDateTime| a <= b);
    engine.register_fn(">", |a: OffsetDateTime, b: OffsetDateTime| a > b);
    engine.register_fn(">=", |a: OffsetDateTime, b: OffsetDateTime| a >= b);
}

pub(crate) fn variant_to_dynamic(v: Variant) -> rhai::Dynamic {
    match v {
        Variant::Int(i) => rhai::Dynamic::from(i),
        Variant::Float(f) => rhai::Dynamic::from(f),
        Variant::Bool(b) => rhai::Dynamic::from(b),
        Variant::String(s) => rhai::Dynamic::from(s),
        Variant::Datetime(dt) => rhai::Dynamic::from(dt),
        Variant::Array(arr) => {
            let a: rhai::Array = arr.into_iter().map(variant_to_dynamic).collect();
            rhai::Dynamic::from(a)
        }
        Variant::Object(obj) => {
            let m: rhai::Map = obj
                .into_iter()
                .map(|(k, v)| (k.into(), variant_to_dynamic(v)))
                .collect();
            rhai::Dynamic::from(m)
        }
    }
}

pub(crate) fn dynamic_to_variant(d: rhai::Dynamic) -> Result<Variant, ScriptError> {
    dynamic_to_variant_at(d, 0)
}

fn dynamic_to_variant_at(d: rhai::Dynamic, depth: u8) -> Result<Variant, ScriptError> {
    if depth > VARIANT_MAX_DEPTH {
        return Err(ScriptError::NestedTooDeep);
    }
    let d = d.flatten();
    if d.is::<i64>() {
        return Ok(Variant::Int(d.cast::<i64>()));
    }
    if d.is::<f64>() {
        return Variant::float(d.cast::<f64>())
            .map_err(|e| ScriptError::NonFiniteFloat(e.to_string()));
    }
    if d.is::<bool>() {
        return Ok(Variant::Bool(d.cast::<bool>()));
    }
    if d.is::<rhai::ImmutableString>() {
        return Ok(Variant::String(
            d.cast::<rhai::ImmutableString>().to_string(),
        ));
    }
    if d.is::<char>() {
        return Ok(Variant::String(d.cast::<char>().to_string()));
    }
    if d.is::<OffsetDateTime>() {
        return Ok(Variant::Datetime(d.cast::<OffsetDateTime>()));
    }
    if d.is::<rhai::Array>() {
        return array_to_variant(d.cast::<rhai::Array>(), depth);
    }
    if d.is::<rhai::Map>() {
        return map_to_variant(d.cast::<rhai::Map>(), depth);
    }
    Err(ScriptError::UnsupportedType(d.type_name().to_owned()))
}

fn array_to_variant(items: rhai::Array, depth: u8) -> Result<Variant, ScriptError> {
    if items.len() > VARIANT_MAX_COLLECTION_LEN {
        return Err(ScriptError::ArrayTooLong);
    }
    items
        .into_iter()
        .map(|item| dynamic_to_variant_at(item, depth + 1))
        .collect::<Result<Vec<_>, _>>()
        .map(Variant::Array)
}

fn map_to_variant(entries: rhai::Map, depth: u8) -> Result<Variant, ScriptError> {
    if entries.len() > VARIANT_MAX_COLLECTION_LEN {
        return Err(ScriptError::MapTooLong);
    }
    entries
        .into_iter()
        .map(|(key, value)| dynamic_to_variant_at(value, depth + 1).map(|v| (key.to_string(), v)))
        .collect::<Result<BTreeMap<_, _>, _>>()
        .map(Variant::Object)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Engine, EngineConfig};
    use forge_types::Variant;
    use rstest::rstest;
    use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

    fn at(year: i32, nanos: u32, offset: (i8, i8, i8)) -> OffsetDateTime {
        PrimitiveDateTime::new(
            Date::from_calendar_date(year, Month::March, 5).unwrap(),
            Time::from_hms_nano(14, 7, 9, nanos).unwrap(),
        )
        .assume_offset(UtcOffset::from_hms(offset.0, offset.1, offset.2).unwrap())
    }

    fn engine() -> Engine {
        Engine::new(crate::EngineSetup {
            config: EngineConfig {
                wall_time_ms: 30_000,
                ..EngineConfig::default()
            },
            ..crate::EngineSetup::default()
        })
    }

    fn eval_with(
        bindings: &[(&str, Variant)],
        body: &str,
    ) -> Result<Option<Variant>, crate::ScriptError> {
        let mut scope = rhai::Scope::new();
        for (name, value) in bindings {
            scope.push_dynamic(*name, variant_to_dynamic(value.clone()));
        }
        engine().eval_script_with_scope_as_variant(body, &mut scope)
    }

    fn moment() -> OffsetDateTime {
        at(2026, 500_000_000, (-5, -30, 0))
    }

    fn text(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    fn object(entries: &[(&str, Variant)]) -> Variant {
        Variant::Object(
            entries
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        )
    }

    fn nested_arrays(levels: u8) -> rhai::Dynamic {
        let mut value = rhai::Dynamic::from(rhai::ImmutableString::from("leaf"));
        for _ in 0..levels {
            value = rhai::Dynamic::from(vec![value]);
        }
        value
    }

    fn array_of(len: usize) -> rhai::Dynamic {
        let items: rhai::Array = (0..len as i64).map(rhai::Dynamic::from).collect();
        rhai::Dynamic::from(items)
    }

    fn map_of(len: usize) -> rhai::Dynamic {
        let entries: rhai::Map = (0..len as i64)
            .map(|i| (i.to_string().into(), rhai::Dynamic::from(i)))
            .collect();
        rhai::Dynamic::from(entries)
    }

    #[rstest]
    #[case::int(Variant::Int(42), "i64")]
    #[case::float(Variant::Float(2.5), "f64")]
    #[case::bool(Variant::Bool(true), "bool")]
    #[case::string(text("hello"), "string")]
    #[case::datetime(Variant::Datetime(moment()), "datetime")]
    #[case::array(Variant::Array(vec![Variant::Int(1)]), "array")]
    #[case::object(object(&[("key", Variant::Int(99))]), "map")]
    fn variant_reaches_script_as_its_rhai_type(#[case] value: Variant, #[case] type_name: &str) {
        assert_eq!(
            eval_with(&[("value", value)], "type_of(value)").unwrap(),
            Some(text(type_name))
        );
    }

    #[rstest]
    #[case::int(Variant::Int(-7))]
    #[case::float(Variant::Float(2.5))]
    #[case::bool(Variant::Bool(false))]
    #[case::empty_string(text(""))]
    #[case::unicode_string(text("привіт"))]
    #[case::datetime(Variant::Datetime(moment()))]
    #[case::empty_array(Variant::Array(vec![]))]
    #[case::empty_object(object(&[]))]
    #[case::nested_array(Variant::Array(vec![
        Variant::Int(1),
        Variant::Datetime(moment()),
        Variant::Array(vec![Variant::Array(vec![]), text("deep")]),
        object(&[("k", Variant::Bool(true))]),
    ]))]
    #[case::nested_object(object(&[
        ("when", Variant::Datetime(moment())),
        ("list", Variant::Array(vec![Variant::Float(0.5), object(&[])])),
        ("inner", object(&[("n", Variant::Int(3))])),
    ]))]
    fn variant_survives_trip_through_script_unchanged(#[case] value: Variant) {
        let back = eval_with(&[("value", value.clone())], "let copy = value; copy").unwrap();
        assert_eq!(back, Some(value));
    }

    #[rstest]
    #[case::empty_array("[]", Variant::Array(vec![]))]
    #[case::empty_map("#{}", object(&[]))]
    #[case::char("'x'", text("x"))]
    #[case::mixed_array(
        r#"[1, 2.5, true, "s", 'c', [[]]]"#,
        Variant::Array(vec![
            Variant::Int(1),
            Variant::Float(2.5),
            Variant::Bool(true),
            text("s"),
            text("c"),
            Variant::Array(vec![Variant::Array(vec![])]),
        ])
    )]
    #[case::nested_map(
        r#"#{name: "ana", tags: ["a"], meta: #{level: 2}}"#,
        object(&[
            ("name", text("ana")),
            ("tags", Variant::Array(vec![text("a")])),
            ("meta", object(&[("level", Variant::Int(2))])),
        ])
    )]
    fn value_script_builds_converts_to_matching_variant(
        #[case] body: &str,
        #[case] expected: Variant,
    ) {
        assert_eq!(eval_with(&[], body).unwrap(), Some(expected));
    }

    #[rstest]
    #[case::utc(at(2026, 0, (0, 0, 0)), "2026-03-05T14:07:09Z")]
    #[case::offset(at(2026, 0, (-5, -30, 0)), "2026-03-05T14:07:09-05:30")]
    #[case::fraction(at(2026, 500_000_000, (0, 0, 0)), "2026-03-05T14:07:09.5Z")]
    #[case::negative_year(at(-1, 0, (0, 0, 0)), "-0001-03-05 14:07:09.0 +00:00:00")]
    fn datetime_renders_in_script_as_same_text_every_other_renderer_uses(
        #[case] value: OffsetDateTime,
        #[case] expected: &str,
        #[values("value.to_string()", "`${value}`")] body: &str,
    ) {
        let rendered = eval_with(&[("value", Variant::Datetime(value))], body).unwrap();
        assert_eq!(rendered, Some(text(expected)));
    }

    #[rstest]
    #[case::less_than_holds("a < b", true)]
    #[case::less_than_fails("b < a", false)]
    #[case::at_most_holds_for_earlier("a <= b", true)]
    #[case::at_most_holds_for_same("a <= a", true)]
    #[case::at_most_fails("b <= a", false)]
    #[case::greater_than_holds("b > a", true)]
    #[case::greater_than_fails("a > b", false)]
    #[case::at_least_holds_for_later("b >= a", true)]
    #[case::at_least_holds_for_same("a >= a", true)]
    #[case::at_least_fails("a >= b", false)]
    #[case::equal_across_offsets("a == a_shifted", true)]
    #[case::equal_fails("a == b", false)]
    #[case::not_equal_holds("a != b", true)]
    #[case::not_equal_fails_across_offsets("a != a_shifted", false)]
    fn datetimes_compare_by_instant_in_scripts(#[case] body: &str, #[case] expected: bool) {
        let bindings = [
            ("a", Variant::Datetime(at(2026, 0, (0, 0, 0)))),
            ("b", Variant::Datetime(at(2026, 1, (0, 0, 0)))),
            (
                "a_shifted",
                Variant::Datetime(
                    at(2026, 0, (0, 0, 0)).to_offset(UtcOffset::from_hms(3, 0, 0).unwrap()),
                ),
            ),
        ];
        assert_eq!(
            eval_with(&bindings, body).unwrap(),
            Some(Variant::Bool(expected))
        );
    }

    mod dynamic_to_variant {
        use super::*;

        #[rstest]
        #[case::depth(nested_arrays(VARIANT_MAX_DEPTH))]
        #[case::array_length(array_of(VARIANT_MAX_COLLECTION_LEN))]
        #[case::map_keys(map_of(VARIANT_MAX_COLLECTION_LEN))]
        fn accepts_value_sitting_exactly_on_limit(#[case] value: rhai::Dynamic) {
            assert!(dynamic_to_variant(value).is_ok());
        }

        #[rstest]
        #[case::unit(rhai::Dynamic::UNIT)]
        #[case::nan(rhai::Dynamic::from(f64::NAN))]
        #[case::unit_inside_array(rhai::Dynamic::from(vec![
            rhai::Dynamic::from(1_i64),
            rhai::Dynamic::UNIT,
        ]))]
        #[case::depth(nested_arrays(VARIANT_MAX_DEPTH + 1))]
        #[case::array_length(array_of(VARIANT_MAX_COLLECTION_LEN + 1))]
        #[case::map_keys(map_of(VARIANT_MAX_COLLECTION_LEN + 1))]
        fn rejects_value_it_cannot_store(#[case] value: rhai::Dynamic) {
            assert!(dynamic_to_variant(value).is_err());
        }
    }

    #[rstest]
    #[case::nested_too_deep(
        ScriptError::NestedTooDeep,
        format!("value nested deeper than {VARIANT_MAX_DEPTH} levels cannot be stored")
    )]
    #[case::non_finite_float(
        ScriptError::NonFiniteFloat("float is not finite".to_owned()),
        "float is not finite".to_owned()
    )]
    #[case::unsupported_type(
        ScriptError::UnsupportedType("Fn".to_owned()),
        "unsupported rhai type for Variant conversion: Fn".to_owned()
    )]
    #[case::array_too_long(
        ScriptError::ArrayTooLong,
        format!("array with more than {VARIANT_MAX_COLLECTION_LEN} items cannot be stored")
    )]
    #[case::map_too_long(
        ScriptError::MapTooLong,
        format!("map with more than {VARIANT_MAX_COLLECTION_LEN} keys cannot be stored")
    )]
    fn refused_conversion_message_names_refused_limit(
        #[case] error: ScriptError,
        #[case] expected: String,
    ) {
        assert_eq!(error.to_string(), expected);
    }
}
