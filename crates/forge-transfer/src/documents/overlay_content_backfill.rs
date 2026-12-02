use std::collections::BTreeMap;

use forge_overlay::{
    OverlayConfig, OverlayKindDescriptor, OverlayKindRegistry, effective_overlay_config,
};
use forge_registry::{STEP_CONFIG_KEY, STEP_KIND_KEY};
use forge_types::{SubActionConfig, SubActionStep, Variant};

pub(crate) const OVERLAY_CONTENT_IN_STEPS_SCHEMA_VERSION: u32 = 83;

const OVERLAY_SEND_KIND_ID: &str = "overlay.send";
const OVERLAY_TARGET_KEY: &str = "overlay_id";

pub(crate) type OverlayFallbacks = BTreeMap<String, OverlayConfig>;

pub(crate) fn delivered_content_keys(descriptor: &dyn OverlayKindDescriptor) -> Vec<String> {
    descriptor
        .config_fields()
        .into_iter()
        .filter(|sectioned| sectioned.delivered)
        .map(|sectioned| sectioned.field.key().to_owned())
        .collect()
}

pub(crate) fn overlay_content_fallback(
    descriptor: &dyn OverlayKindDescriptor,
    stored: &OverlayConfig,
) -> OverlayConfig {
    let effective = effective_overlay_config(descriptor, stored);
    delivered_content_keys(descriptor)
        .into_iter()
        .filter_map(|key| {
            let value = effective.get(&key)?;
            (!is_blank(value)).then(|| (key, value.clone()))
        })
        .collect()
}

pub(crate) fn overlay_content_fallbacks<'o>(
    kinds: &OverlayKindRegistry,
    overlays: impl IntoIterator<Item = (&'o str, &'o str, &'o OverlayConfig)>,
) -> OverlayFallbacks {
    overlays
        .into_iter()
        .filter_map(|(id, kind_id, stored)| {
            let descriptor = kinds.get(kind_id)?;
            Some((id.to_owned(), overlay_content_fallback(descriptor, stored)))
        })
        .collect()
}

pub(crate) fn backfill_overlay_content(
    steps: &mut [SubActionStep],
    fallbacks: &OverlayFallbacks,
) -> bool {
    let mut changed = false;
    for step in steps {
        if step.kind_id == OVERLAY_SEND_KIND_ID {
            changed |= fill_step(&mut step.config, fallbacks);
        }
        for value in step.config.values_mut() {
            changed |= backfill_nested(value, fallbacks);
        }
    }
    changed
}

fn backfill_nested(value: &mut Variant, fallbacks: &OverlayFallbacks) -> bool {
    match value {
        Variant::Array(items) => items.iter_mut().fold(false, |changed, item| {
            backfill_nested(item, fallbacks) | changed
        }),
        Variant::Object(fields) => {
            let mut changed = false;
            let sends_to_overlay = matches!(
                fields.get(STEP_KIND_KEY),
                Some(Variant::String(kind)) if kind == OVERLAY_SEND_KIND_ID
            );
            if sends_to_overlay
                && let Some(Variant::Object(config)) = fields.get_mut(STEP_CONFIG_KEY)
            {
                changed |= fill_step(config, fallbacks);
            }
            for nested in fields.values_mut() {
                changed |= backfill_nested(nested, fallbacks);
            }
            changed
        }
        _ => false,
    }
}

fn fill_step(config: &mut SubActionConfig, fallbacks: &OverlayFallbacks) -> bool {
    let Some(Variant::String(target)) = config.get(OVERLAY_TARGET_KEY) else {
        return false;
    };
    let Some(fallback) = fallbacks.get(target) else {
        return false;
    };
    let mut changed = false;
    for (key, value) in fallback {
        if config.get(key).is_none_or(is_blank) {
            config.insert(key.clone(), value.clone());
            changed = true;
        }
    }
    changed
}

fn is_blank(value: &Variant) -> bool {
    matches!(value, Variant::String(text) if text.is_empty())
}
