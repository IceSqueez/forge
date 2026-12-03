use forge_types::OverlayCredential;
use forge_types::Variant;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::catalog::descriptor::OverlayKindDescriptor;
use crate::catalog::instance::OverlayInstance;
use crate::config::effective_overlay_config;
use crate::error::OverlayError;
use crate::files::media::{
    EmittedIcon, MediaSlot, emitted_icon, emitted_image, emitted_media_value, media_slot,
};
use crate::render::materialize::GENERATOR_VERSION;
use crate::render::sample::sample_content;

pub(crate) const DOCUMENT_VERSION: u32 = 1;

pub const ICON_FILE_FIELD: &str = "file";
pub const ICON_TINTABLE_FIELD: &str = "tintable";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigDocument<'a> {
    document_version: u32,
    generator_version: u32,
    overlay_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    credential: Option<&'a str>,
    display_name: &'a str,
    kind_id: &'a str,
    config_schema_version: u32,
    config: Map<String, Value>,
}

pub fn config_document(
    instance: &OverlayInstance,
    descriptor: &dyn OverlayKindDescriptor,
) -> Result<String, OverlayError> {
    let delivered_keys: Vec<&str> = descriptor
        .config_fields()
        .iter()
        .filter(|sectioned| sectioned.delivered)
        .map(|sectioned| sectioned.field.key())
        .collect();
    let effective = effective_overlay_config(descriptor, &instance.config);
    let config = effective
        .iter()
        .filter(|(key, _)| !delivered_keys.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), page_value(instance, key, value)))
        .collect();

    let document = ConfigDocument {
        document_version: DOCUMENT_VERSION,
        generator_version: GENERATOR_VERSION,
        overlay_id: instance.id.as_str(),
        credential: instance.credential.as_ref().map(OverlayCredential::expose),
        display_name: instance.display_name.as_str(),
        kind_id: descriptor.id(),
        config_schema_version: descriptor.config_schema_version(),
        config,
    };

    Ok(serde_json::to_string_pretty(&document)?)
}

fn page_value(instance: &OverlayInstance, key: &str, value: &Variant) -> Value {
    let Some(stored) = value.as_str() else {
        return value.to_plain_json();
    };
    let resolved = instance.media.for_key(key);
    match media_slot(key) {
        Some(MediaSlot::Icon) => icon_value(&emitted_icon(stored, resolved)),
        Some(MediaSlot::Image) => Value::String(emitted_image(resolved)),
        Some(MediaSlot::Sound) => match emitted_media_value(key, stored, resolved) {
            Some(emitted) => Value::String(emitted),
            None => value.to_plain_json(),
        },
        None => value.to_plain_json(),
    }
}

fn icon_value(icon: &EmittedIcon) -> Value {
    Value::Object(Map::from_iter([
        (ICON_FILE_FIELD.to_owned(), Value::String(icon.file.clone())),
        (ICON_TINTABLE_FIELD.to_owned(), Value::Bool(icon.tintable)),
    ]))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SampleDocument<'a> {
    document_version: u32,
    generator_version: u32,
    overlay_id: &'a str,
    kind_id: &'a str,
    content: Map<String, Value>,
}

pub fn sample_document(
    instance: &OverlayInstance,
    descriptor: &dyn OverlayKindDescriptor,
) -> Result<String, OverlayError> {
    let content = sample_content(descriptor, &instance.config, &instance.sample)
        .into_iter()
        .map(|(key, value)| (key, value.to_plain_json()))
        .collect();

    let document = SampleDocument {
        document_version: DOCUMENT_VERSION,
        generator_version: GENERATOR_VERSION,
        overlay_id: instance.id.as_str(),
        kind_id: descriptor.id(),
        content,
    };

    Ok(serde_json::to_string_pretty(&document)?)
}
