use crate::error::TypesError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

use crate::datetime_text::datetime_to_text;
use crate::redaction::RedactedText;

pub const MAX_COLLECTION_LEN: usize = 10_000;
pub const MAX_DEPTH: u8 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VariantKind {
    Int,
    Float,
    Bool,
    String,
    Datetime,
    Array,
    Object,
}

impl VariantKind {
    pub const ALL: [Self; 7] = [
        Self::Int,
        Self::Float,
        Self::Bool,
        Self::String,
        Self::Datetime,
        Self::Array,
        Self::Object,
    ];

    pub fn from_variant(v: &Variant) -> Self {
        match v {
            Variant::Int(_) => Self::Int,
            Variant::Float(_) => Self::Float,
            Variant::Bool(_) => Self::Bool,
            Variant::String(_) => Self::String,
            Variant::Datetime(_) => Self::Datetime,
            Variant::Array(_) => Self::Array,
            Variant::Object(_) => Self::Object,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Int => "INT",
            Self::Float => "FLOAT",
            Self::Bool => "BOOL",
            Self::String => "STR",
            Self::Datetime => "TIME",
            Self::Array => "ARR",
            Self::Object => "OBJ",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Int => "Int",
            Self::Float => "Float",
            Self::Bool => "Bool",
            Self::String => "String",
            Self::Datetime => "Datetime",
            Self::Array => "Array",
            Self::Object => "Object",
        }
    }

    pub fn contract_name(self) -> &'static str {
        match self {
            Self::Int => "int",
            Self::Float => "float",
            Self::Bool => "bool",
            Self::String => "string",
            Self::Datetime => "datetime",
            Self::Array => "array",
            Self::Object => "object",
        }
    }

    pub fn from_contract_name(name: &str) -> Option<Self> {
        match name {
            "int" => Some(Self::Int),
            "float" => Some(Self::Float),
            "bool" => Some(Self::Bool),
            "string" => Some(Self::String),
            "datetime" => Some(Self::Datetime),
            "array" => Some(Self::Array),
            "object" => Some(Self::Object),
            _ => None,
        }
    }
}

impl fmt::Display for VariantKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.contract_name())
    }
}

impl std::str::FromStr for VariantKind {
    type Err = TypesError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_contract_name(s).ok_or_else(|| TypesError::UnknownTypeTag(s.to_owned()))
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "lowercase")]
pub enum Variant {
    Int(i64),
    Float(f64),
    Bool(bool),
    String(std::string::String),
    #[serde(with = "time::serde::rfc3339")]
    Datetime(time::OffsetDateTime),
    Array(Vec<Variant>),
    Object(BTreeMap<std::string::String, Variant>),
}

impl fmt::Debug for Variant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => write!(f, "Variant::Int({v})"),
            Self::Float(v) => write!(f, "Variant::Float({v})"),
            Self::Bool(v) => write!(f, "Variant::Bool({v})"),
            Self::String(v) => write!(f, "Variant::String({:?})", RedactedText::new(v)),
            Self::Datetime(v) => write!(f, "Variant::Datetime({v})"),
            Self::Array(v) => write!(f, "Variant::Array([{} items])", v.len()),
            Self::Object(v) => write!(f, "Variant::Object({{{} keys}})", v.len()),
        }
    }
}

impl fmt::Display for Variant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => write!(f, "{v}"),
            Self::Float(v) => write!(f, "{v}"),
            Self::Bool(v) => write!(f, "{v}"),
            Self::String(v) => write!(f, "{v}"),
            Self::Datetime(v) => f.write_str(&datetime_to_text(v)),
            Self::Array(v) => write!(f, "[{} items]", v.len()),
            Self::Object(v) => write!(f, "{{{} keys}}", v.len()),
        }
    }
}

pub(crate) fn array_summary(items: &[Variant]) -> String {
    let uniform = items.first().map(VariantKind::from_variant).filter(|kind| {
        items
            .iter()
            .all(|item| VariantKind::from_variant(item) == *kind)
    });
    match uniform {
        Some(kind) => format!("{}[{}]", kind.contract_name(), items.len()),
        None => format!("[{}]", items.len()),
    }
}

pub fn display_scalar(value: &Variant) -> String {
    match value {
        Variant::Array(items) => array_summary(items),
        Variant::Object(map) => format!("object{{{}}}", map.len()),
        scalar => scalar.to_string(),
    }
}

impl Variant {
    pub fn float(f: f64) -> Result<Self, TypesError> {
        if f.is_nan() {
            return Err(TypesError::InvalidFloat { reason: "NaN" });
        }
        if f.is_infinite() {
            return Err(TypesError::InvalidFloat { reason: "infinite" });
        }
        Ok(Self::Float(f))
    }

    pub fn type_tag(&self) -> VariantKind {
        VariantKind::from_variant(self)
    }

    pub fn is_string(&self) -> bool {
        matches!(self, Self::String(_))
    }

    pub fn is_object(&self) -> bool {
        matches!(self, Self::Object(_))
    }

    pub fn as_int(&self) -> Option<i64> {
        if let Self::Int(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    pub fn as_float(&self) -> Option<f64> {
        if let Self::Float(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        if let Self::Bool(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        if let Self::String(v) = self {
            Some(v.as_str())
        } else {
            None
        }
    }

    pub fn as_datetime(&self) -> Option<&time::OffsetDateTime> {
        if let Self::Datetime(v) = self {
            Some(v)
        } else {
            None
        }
    }

    pub fn as_array(&self) -> Option<&[Variant]> {
        if let Self::Array(v) = self {
            Some(v.as_slice())
        } else {
            None
        }
    }

    pub fn as_object(&self) -> Option<&BTreeMap<std::string::String, Variant>> {
        if let Self::Object(v) = self {
            Some(v)
        } else {
            None
        }
    }

    pub fn from_json(value: serde_json::Value) -> Result<Self, TypesError> {
        from_json_inner(value, 0, JsonForm::Tagged)
    }

    pub fn from_plain_json(value: serde_json::Value) -> Result<Self, TypesError> {
        from_json_inner(value, 0, JsonForm::Plain)
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    pub fn to_plain_json(&self) -> serde_json::Value {
        match self {
            Variant::Int(n) => serde_json::Value::from(*n),
            Variant::Float(f) => serde_json::Number::from_f64(*f)
                .map(serde_json::Value::Number)
                .unwrap_or(serde_json::Value::Null),
            Variant::Bool(b) => serde_json::Value::Bool(*b),
            Variant::String(s) => serde_json::Value::String(s.clone()),
            Variant::Datetime(dt) => serde_json::Value::String(datetime_to_text(dt)),
            Variant::Array(items) => {
                serde_json::Value::Array(items.iter().map(Variant::to_plain_json).collect())
            }
            Variant::Object(map) => serde_json::Value::Object(
                map.iter()
                    .map(|(k, v)| (k.clone(), v.to_plain_json()))
                    .collect(),
            ),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum JsonForm {
    Tagged,
    Plain,
}

fn from_json_inner(
    value: serde_json::Value,
    depth: u8,
    form: JsonForm,
) -> Result<Variant, TypesError> {
    if depth > MAX_DEPTH {
        return Err(TypesError::JsonConversion(
            "depth limit exceeded".to_owned(),
        ));
    }

    match value {
        serde_json::Value::Null => Err(TypesError::NullNotSupported),

        serde_json::Value::Bool(b) => Ok(Variant::Bool(b)),

        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(Variant::Int(i))
            } else if let Some(f) = n.as_f64() {
                Variant::float(f)
            } else {
                Err(TypesError::JsonConversion(
                    "numeric value out of range".to_owned(),
                ))
            }
        }

        serde_json::Value::String(s) => Ok(Variant::String(s)),

        serde_json::Value::Array(arr) => {
            if arr.len() > MAX_COLLECTION_LEN {
                return Err(TypesError::JsonConversion(
                    "array element count limit exceeded".to_owned(),
                ));
            }
            let items = arr
                .into_iter()
                .map(|v| from_json_inner(v, depth + 1, form))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Variant::Array(items))
        }

        serde_json::Value::Object(mut map) => {
            let is_tagged_pair =
                map.len() == 2 && map.contains_key("type") && map.contains_key("value");

            if form == JsonForm::Tagged && is_tagged_pair {
                let tag = map.get("type").and_then(serde_json::Value::as_str);
                return match (tag, map.get("value")) {
                    (Some("array"), Some(serde_json::Value::Array(_))) => map
                        .remove("value")
                        .map_or(Err(TypesError::NullNotSupported), |items| {
                            from_json_inner(items, depth, form)
                        }),
                    (Some("object"), Some(serde_json::Value::Object(_))) => {
                        match map.remove("value") {
                            Some(serde_json::Value::Object(entries)) => {
                                object_entries(entries, depth, form)
                            }
                            _ => Err(TypesError::NullNotSupported),
                        }
                    }
                    _ => serde_json::from_value::<Variant>(serde_json::Value::Object(map))
                        .map_err(|e| TypesError::JsonConversion(e.to_string())),
                };
            }

            object_entries(map, depth, form)
        }
    }
}

fn object_entries(
    map: serde_json::Map<String, serde_json::Value>,
    depth: u8,
    form: JsonForm,
) -> Result<Variant, TypesError> {
    if map.len() > MAX_COLLECTION_LEN {
        return Err(TypesError::JsonConversion(
            "object key count limit exceeded".to_owned(),
        ));
    }
    let entries = map
        .into_iter()
        .map(|(k, v)| from_json_inner(v, depth + 1, form).map(|vv| (k, vv)))
        .collect::<Result<BTreeMap<_, _>, _>>()?;
    Ok(Variant::Object(entries))
}

pub fn variant_preview(value: &Variant) -> String {
    const MAX_CHARS: usize = 800;
    let rendered = match value {
        Variant::Array(items) => return array_summary(items),
        Variant::Object(_) => serde_json::to_string_pretty(&value.to_plain_json())
            .unwrap_or_else(|_| value.to_string()),
        Variant::String(s) if !s.contains('\n') => {
            serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""))
        }
        scalar => scalar.to_string(),
    };
    if rendered.chars().count() <= MAX_CHARS {
        return rendered;
    }
    let clipped: String = rendered.chars().take(MAX_CHARS).collect();
    let clipped = match clipped.rfind('\n') {
        Some(pos) => &clipped[..pos],
        None => clipped.as_str(),
    };
    format!("{clipped}\n...")
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    fn nested_arrays(depth: u8) -> serde_json::Value {
        let mut value = json!("leaf");
        for _ in 0..depth {
            value = json!([value]);
        }
        value
    }

    fn array_of(len: usize) -> serde_json::Value {
        serde_json::Value::Array((0..len).map(|i| json!(i)).collect())
    }

    fn object_of(len: usize) -> serde_json::Value {
        serde_json::Value::Object((0..len).map(|i| (i.to_string(), json!(i))).collect())
    }

    fn tagged_array(len: usize) -> serde_json::Value {
        json!({ "type": "array", "value": vec![json!({ "type": "int", "value": 1 }); len] })
    }

    fn tagged_object(len: usize) -> serde_json::Value {
        let entries: serde_json::Map<String, serde_json::Value> = (0..len)
            .map(|i| (format!("k{i}"), json!({ "type": "int", "value": 1 })))
            .collect();
        json!({ "type": "object", "value": entries })
    }

    fn nested_tagged_arrays(depth: u8) -> serde_json::Value {
        let mut value = json!({ "type": "int", "value": 1 });
        for _ in 0..depth {
            value = json!({ "type": "array", "value": [value] });
        }
        value
    }

    fn nested_objects(depth: u8) -> serde_json::Value {
        let mut value = json!("leaf");
        for _ in 0..depth {
            value = json!({ "k": value });
        }
        value
    }

    fn nested_variant_arrays(depth: u8) -> Variant {
        let mut value = Variant::Int(1);
        for _ in 0..depth {
            value = Variant::Array(vec![value]);
        }
        value
    }

    fn is_conversion_error(result: Result<Variant, TypesError>) -> bool {
        matches!(result, Err(TypesError::JsonConversion(_)))
    }

    fn object(fields: &[(&str, Variant)]) -> Variant {
        Variant::Object(
            fields
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        )
    }

    #[rstest]
    #[case::nan(f64::NAN, "NaN")]
    #[case::positive_infinity(f64::INFINITY, "infinite")]
    #[case::negative_infinity(f64::NEG_INFINITY, "infinite")]
    fn float_rejects_non_finite_value_naming_reason(
        #[case] value: f64,
        #[case] expected: &'static str,
    ) {
        assert_eq!(
            Variant::float(value),
            Err(TypesError::InvalidFloat { reason: expected })
        );
    }

    mod tagged_json {
        use super::*;

        #[rstest]
        #[case::int(Variant::Int(42), json!({ "type": "int", "value": 42 }))]
        #[case::float(Variant::float(1.25).unwrap(), json!({ "type": "float", "value": 1.25 }))]
        #[case::bool(Variant::Bool(false), json!({ "type": "bool", "value": false }))]
        #[case::string(Variant::String("hello".into()), json!({ "type": "string", "value": "hello" }))]
        #[case::datetime(
            Variant::Datetime(time::OffsetDateTime::UNIX_EPOCH),
            json!({ "type": "datetime", "value": "1970-01-01T00:00:00Z" })
        )]
        #[case::array(
            Variant::Array(vec![Variant::Int(1), Variant::Bool(true)]),
            json!({ "type": "array", "value": [
                { "type": "int", "value": 1 },
                { "type": "bool", "value": true },
            ] })
        )]
        #[case::object(
            object(&[("x", Variant::Int(99))]),
            json!({ "type": "object", "value": { "x": { "type": "int", "value": 99 } } })
        )]
        fn each_kind_round_trips_through_adjacently_tagged_wire_shape(
            #[case] value: Variant,
            #[case] wire: serde_json::Value,
        ) {
            assert_eq!(
                (value.to_json(), Variant::from_json(wire.clone()).unwrap()),
                (wire, value)
            );
        }

        #[test]
        fn from_json_rejects_null() {
            assert_eq!(
                Variant::from_json(json!(null)),
                Err(TypesError::NullNotSupported)
            );
        }

        #[test]
        fn from_json_keeps_rfc3339_looking_string_as_string() {
            assert_eq!(
                Variant::from_json(json!("2026-05-16T00:00:00Z")),
                Ok(Variant::String("2026-05-16T00:00:00Z".into()))
            );
        }

        #[rstest]
        #[case::depth(nested_arrays(MAX_DEPTH))]
        #[case::array_length(array_of(MAX_COLLECTION_LEN))]
        #[case::object_keys(object_of(MAX_COLLECTION_LEN))]
        #[case::tagged_array_length(tagged_array(MAX_COLLECTION_LEN))]
        #[case::tagged_object_keys(tagged_object(MAX_COLLECTION_LEN))]
        fn from_json_accepts_value_exactly_on_limit(#[case] value: serde_json::Value) {
            assert!(Variant::from_json(value).is_ok());
        }

        #[rstest]
        #[case::depth(nested_arrays(MAX_DEPTH + 1))]
        #[case::array_length(array_of(MAX_COLLECTION_LEN + 1))]
        #[case::object_keys(object_of(MAX_COLLECTION_LEN + 1))]
        #[case::tagged_array_length(tagged_array(MAX_COLLECTION_LEN + 1))]
        #[case::tagged_object_keys(tagged_object(MAX_COLLECTION_LEN + 1))]
        #[case::tagged_depth(nested_tagged_arrays(MAX_DEPTH + 1))]
        #[case::object_depth(nested_objects(MAX_DEPTH + 1))]
        fn from_json_rejects_value_one_past_limit(#[case] value: serde_json::Value) {
            assert!(is_conversion_error(Variant::from_json(value)));
        }

        #[test]
        fn value_on_depth_limit_survives_round_trip() {
            let value = nested_variant_arrays(MAX_DEPTH);
            assert_eq!(Variant::from_json(value.to_json()).unwrap(), value);
        }

        #[test]
        fn object_with_type_and_value_keys_survives_round_trip() {
            let value = object(&[
                ("type", Variant::String("array".to_owned())),
                ("value", Variant::Int(7)),
            ]);
            assert_eq!(Variant::from_json(value.to_json()).unwrap(), value);
        }

        #[rstest]
        #[case::value_key_alone(json!({ "value": 1 }), object(&[("value", Variant::Int(1))]))]
        #[case::type_and_value_beside_third_key(
            json!({ "type": "int", "value": 1, "extra": 2 }),
            object(&[
                ("extra", Variant::Int(2)),
                ("type", Variant::String("int".to_owned())),
                ("value", Variant::Int(1)),
            ])
        )]
        fn from_json_reads_object_short_of_exact_tagged_pair_as_plain_object(
            #[case] wire: serde_json::Value,
            #[case] expected: Variant,
        ) {
            assert_eq!(Variant::from_json(wire), Ok(expected));
        }

        #[rstest]
        #[case::array_tag_on_scalar(json!({ "type": "array", "value": 1 }))]
        #[case::object_tag_on_array(json!({ "type": "object", "value": [] }))]
        #[case::unknown_tag(json!({ "type": "unheard_of", "value": 1 }))]
        fn from_json_refuses_malformed_tagged_pair(#[case] bad: serde_json::Value) {
            assert!(is_conversion_error(Variant::from_json(bad)));
        }
    }

    mod plain_json {
        use super::*;

        #[rstest]
        #[case::depth(nested_arrays(MAX_DEPTH + 1))]
        #[case::array_length(array_of(MAX_COLLECTION_LEN + 1))]
        #[case::object_keys(object_of(MAX_COLLECTION_LEN + 1))]
        fn from_plain_json_rejects_value_one_past_limit(#[case] value: serde_json::Value) {
            assert!(is_conversion_error(Variant::from_plain_json(value)));
        }

        #[test]
        fn from_plain_json_keeps_type_value_pair_as_plain_object() {
            assert_eq!(
                Variant::from_plain_json(json!({ "type": "int", "value": 7 })),
                Ok(object(&[
                    ("type", Variant::String("int".into())),
                    ("value", Variant::Int(7)),
                ]))
            );
        }

        #[test]
        fn from_plain_json_keeps_type_value_pair_plain_below_top_level() {
            let value = json!({
                "payload": [{ "type": "datetime", "value": "1970-01-01T00:00:00Z" }]
            });

            let parsed = Variant::from_plain_json(value).unwrap();
            let inner = &parsed.as_object().unwrap()["payload"].as_array().unwrap()[0];

            assert!(inner.is_object(), "{inner:?}");
        }

        #[rstest]
        #[case::top_level(json!(null))]
        #[case::array_item(json!([1, null]))]
        #[case::nested_field(json!({ "a": { "b": null } }))]
        fn from_plain_json_rejects_null_wherever_it_appears(#[case] value: serde_json::Value) {
            assert_eq!(
                Variant::from_plain_json(value),
                Err(TypesError::NullNotSupported)
            );
        }

        #[rstest]
        #[case::zero("0", 0)]
        #[case::negative("-3", -3)]
        #[case::largest("9223372036854775807", i64::MAX)]
        #[case::smallest("-9223372036854775808", i64::MIN)]
        fn from_plain_json_reads_whole_numbers_as_int(#[case] raw: &str, #[case] expected: i64) {
            let value: serde_json::Value = serde_json::from_str(raw).unwrap();
            assert_eq!(Variant::from_plain_json(value), Ok(Variant::Int(expected)));
        }

        #[rstest]
        #[case::integral_fraction("1.0", 1.0)]
        #[case::negative_fraction("-0.5", -0.5)]
        #[case::exponent("1e3", 1000.0)]
        #[case::past_i64("9223372036854775808", 9223372036854775808.0)]
        fn from_plain_json_reads_other_numbers_as_float(#[case] raw: &str, #[case] expected: f64) {
            let value: serde_json::Value = serde_json::from_str(raw).unwrap();
            assert_eq!(Variant::from_plain_json(value), Variant::float(expected));
        }

        #[test]
        fn value_without_datetime_survives_round_trip() {
            let tagged_looking = object(&[
                ("type", Variant::String("int".into())),
                ("value", Variant::Int(7)),
            ]);
            let original = object(&[
                ("count", Variant::Int(-1)),
                ("ratio", Variant::float(0.25).unwrap()),
                ("label", Variant::String("1970-01-01T00:00:00Z".into())),
                (
                    "nested",
                    Variant::Array(vec![
                        Variant::Bool(false),
                        tagged_looking,
                        Variant::Array(vec![]),
                    ]),
                ),
            ]);

            assert_eq!(
                Variant::from_plain_json(original.to_plain_json()).unwrap(),
                original
            );
        }

        #[test]
        fn datetime_comes_back_from_round_trip_as_its_rfc3339_string() {
            let original = Variant::Datetime(time::OffsetDateTime::UNIX_EPOCH);

            assert_eq!(
                Variant::from_plain_json(original.to_plain_json()).unwrap(),
                Variant::String("1970-01-01T00:00:00Z".into())
            );
        }
    }

    mod variant_kind {
        use super::*;

        #[test]
        fn every_kind_has_its_own_label() {
            let labels: std::collections::HashSet<_> =
                VariantKind::ALL.iter().map(|kind| kind.label()).collect();
            assert_eq!(labels.len(), VariantKind::ALL.len());
        }

        #[test]
        fn every_kind_has_its_own_display_name() {
            let names: std::collections::HashSet<_> = VariantKind::ALL
                .iter()
                .map(|kind| kind.display_name())
                .collect();
            assert_eq!(names.len(), VariantKind::ALL.len());
        }

        #[rstest]
        fn display_parses_back_through_from_str_as_serde_name(
            #[values(
                VariantKind::Int,
                VariantKind::Float,
                VariantKind::Bool,
                VariantKind::String,
                VariantKind::Datetime,
                VariantKind::Array,
                VariantKind::Object
            )]
            kind: VariantKind,
        ) {
            let serde_name = serde_json::to_value(kind).unwrap();

            assert_eq!(
                (
                    serde_name.as_str(),
                    kind.to_string().parse::<VariantKind>().ok()
                ),
                (Some(kind.to_string().as_str()), Some(kind))
            );
        }

        #[rstest]
        #[case::uppercase("INT")]
        #[case::capitalized("Float")]
        #[case::uppercase_bool("BOOL")]
        #[case::unknown_binary("binary")]
        #[case::unknown_number("number")]
        #[case::empty("")]
        #[case::leading_space(" int")]
        #[case::trailing_space("int ")]
        fn from_str_rejects_non_canonical_name_echoing_input(#[case] name: &str) {
            assert_eq!(
                name.parse::<VariantKind>(),
                Err(TypesError::UnknownTypeTag(name.to_owned()))
            );
        }
    }

    mod display {
        use super::*;

        #[rstest]
        #[case::array(Variant::Array(vec![Variant::Int(1), Variant::Int(2)]), "[2 items]")]
        #[case::object(object(&[("a", Variant::Int(1))]), "{1 keys}")]
        fn shows_collection_item_or_key_count(#[case] value: Variant, #[case] expected: &str) {
            assert_eq!(value.to_string(), expected);
        }

        #[test]
        fn renders_string_verbatim() {
            assert_eq!(
                Variant::String("SENTINEL_BODY".into()).to_string(),
                "SENTINEL_BODY"
            );
        }
    }

    mod display_scalar {
        use super::*;

        #[rstest]
        #[case::positive_int(Variant::Int(42), "42")]
        #[case::negative_int(Variant::Int(-7), "-7")]
        #[case::float(Variant::float(1.5).unwrap(), "1.5")]
        #[case::true_bool(Variant::Bool(true), "true")]
        #[case::false_bool(Variant::Bool(false), "false")]
        #[case::string(Variant::String("hello world".into()), "hello world")]
        #[case::datetime(
            Variant::Datetime(time::OffsetDateTime::UNIX_EPOCH),
            "1970-01-01T00:00:00Z"
        )]
        fn renders_scalar_verbatim(#[case] value: Variant, #[case] expected: &str) {
            assert_eq!(display_scalar(&value), expected);
        }

        #[rstest]
        #[case::uniform_array(
            Variant::Array(vec![Variant::Int(1), Variant::Int(2), Variant::Int(3)]),
            "int[3]"
        )]
        #[case::mixed_array(Variant::Array(vec![Variant::Int(1), Variant::Bool(true)]), "[2]")]
        #[case::empty_array(Variant::Array(vec![]), "[0]")]
        #[case::object(object(&[("a", Variant::Int(1)), ("b", Variant::Int(2))]), "object{2}")]
        #[case::empty_object(Variant::Object(BTreeMap::new()), "object{0}")]
        fn summarizes_container(#[case] value: Variant, #[case] expected: &str) {
            assert_eq!(display_scalar(&value), expected);
        }
    }

    mod typed_accessors {
        use super::*;

        type Answers<'a> = (
            Option<i64>,
            Option<f64>,
            Option<bool>,
            Option<&'a str>,
            Option<&'a time::OffsetDateTime>,
            bool,
            bool,
        );

        fn answers(value: &Variant) -> Answers<'_> {
            (
                value.as_int(),
                value.as_float(),
                value.as_bool(),
                value.as_str(),
                value.as_datetime(),
                value.is_string(),
                value.is_object(),
            )
        }

        const EPOCH: time::OffsetDateTime = time::OffsetDateTime::UNIX_EPOCH;

        #[rstest]
        #[case::int(Variant::Int(42), (Some(42), None, None, None, None, false, false))]
        #[case::float(
            Variant::float(2.5).unwrap(),
            (None, Some(2.5), None, None, None, false, false)
        )]
        #[case::bool(Variant::Bool(false), (None, None, Some(false), None, None, false, false))]
        #[case::string(
            Variant::String("hi".to_owned()),
            (None, None, None, Some("hi"), None, true, false)
        )]
        #[case::datetime(
            Variant::Datetime(EPOCH),
            (None, None, None, None, Some(&EPOCH), false, false)
        )]
        #[case::object(object(&[]), (None, None, None, None, None, false, true))]
        fn answer_for_own_kind_only(#[case] value: Variant, #[case] expected: Answers<'static>) {
            assert_eq!(answers(&value), expected);
        }
    }

    mod variant_preview {
        use super::*;

        #[test]
        fn summarizes_array_as_kind_with_length() {
            assert_eq!(
                variant_preview(&Variant::Array(vec![Variant::Int(1), Variant::Int(2)])),
                "int[2]"
            );
        }

        #[test]
        fn shows_multiline_string_unquoted() {
            assert_eq!(
                variant_preview(&Variant::String("first\nsecond".to_string())),
                "first\nsecond"
            );
        }

        #[test]
        fn quotes_single_line_string_verbatim() {
            assert_eq!(
                variant_preview(&Variant::String("SENTINEL_BODY".to_string())),
                "\"SENTINEL_BODY\""
            );
        }
    }

    mod debug {
        use super::*;

        #[test]
        fn shows_string_arm_as_length() {
            assert_eq!(
                format!("{:?}", Variant::String("SENTINEL_BODY".into())),
                "Variant::String(<redacted len=13>)"
            );
        }

        #[rstest]
        #[case::int(Variant::Int(42), "Variant::Int(42)")]
        #[case::float(Variant::float(1.25).unwrap(), "Variant::Float(1.25)")]
        #[case::bool(Variant::Bool(true), "Variant::Bool(true)")]
        #[case::array(
            Variant::Array(vec![Variant::String("SENTINEL_BODY".into())]),
            "Variant::Array([1 items])"
        )]
        #[case::object(
            object(&[("k", Variant::String("SENTINEL_BODY".into()))]),
            "Variant::Object({1 keys})"
        )]
        fn shows_other_arm_verbatim(#[case] value: Variant, #[case] expected: &str) {
            assert_eq!(format!("{value:?}"), expected);
        }

        #[test]
        fn shows_datetime_arm_verbatim() {
            let rendered = format!("{:?}", Variant::Datetime(time::OffsetDateTime::UNIX_EPOCH));
            assert!(rendered.contains("1970-01-01"), "{rendered}");
        }
    }
}
