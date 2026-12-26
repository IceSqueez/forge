use std::collections::HashMap;

use forge_components::{ForgePalette, GridPickerGroup, GridPickerItem, GridScope, tr};
use forge_overlay::OVERLAY_SEND_KIND_ID;
use forge_overlay::{OverlayConfig, is_curated, order_curated_first};
use forge_overlay_delivery::{
    OverlayFeed, OverlayWiringPlan, OverlayWiringRefusal, PlannedAction, PlannedTrigger,
};
use forge_registry::{FormField, TriggerKindDescriptor, TriggerRegistry};
use forge_storage::OverlayDefinition;
use forge_types::{ActionId, Queue, QueueId, Variant};
use gpui::SharedString;

use forge_form_kit::build_kind_groups;
use forge_form_kit::platform_kind_line;
use forge_form_kit::{field_label, field_placeholder};

const SUGGESTED_SCOPE: &str = "suggested";

pub(super) struct FeedRow {
    pub(crate) action_id: ActionId,
    pub(crate) action_name: String,
    pub(crate) action_enabled: bool,
    trigger_labels: Vec<String>,
}

pub(super) enum ActionRecord {
    Create { name: String, queue: String },
    Extend { name: String },
}

pub(super) enum TriggerRecord {
    Create(String),
    Reuse(String),
}

pub(super) struct WiringDraft {
    pub(crate) action: ActionRecord,
    pub(crate) trigger: TriggerRecord,
    pub(crate) plan: OverlayWiringPlan,
}

pub(super) struct WordingSpec {
    pub(crate) key: String,
    pub(crate) label: String,
    pub(crate) placeholder: String,
    pub(crate) seed: String,
}

pub(super) fn feed_rows(feeds: Vec<OverlayFeed>, registry: &TriggerRegistry) -> Vec<FeedRow> {
    feeds
        .into_iter()
        .map(|feed| FeedRow {
            action_id: feed.action_id,
            action_name: feed.action_name,
            action_enabled: feed.action_enabled,
            trigger_labels: feed
                .triggers
                .iter()
                .map(|instance| {
                    registry
                        .get(&instance.kind_id)
                        .map_or_else(|| instance.kind_id.clone(), forge_form_kit::trigger_name)
                })
                .collect(),
        })
        .collect()
}

pub(super) fn feed_summary(feeds: &[FeedRow]) -> String {
    let labels: Vec<&str> = feeds
        .iter()
        .flat_map(|row| row.trigger_labels.iter())
        .map(String::as_str)
        .collect();
    if labels.is_empty() {
        return tr!("overlays_wire_fires_untriggered");
    }
    let joined = labels.join(", ");
    tr!("overlays_wire_fires_on", triggers = joined.as_str())
}

pub(super) fn offered_events(
    registry: &TriggerRegistry,
    palette: &ForgePalette,
) -> (Vec<GridPickerGroup>, HashMap<SharedString, String>) {
    let (mut groups, picks) = build_kind_groups(registry, palette);
    let mut suggested: Vec<(String, GridPickerItem)> = Vec::new();

    for group in &mut groups {
        let mut kept: Vec<GridPickerItem> = Vec::with_capacity(group.items.len());
        for item in group.items.drain(..) {
            let Some(kind_id) = picks.get(&item.id) else {
                continue;
            };
            if is_curated(kind_id) {
                let name = platform_kind_line(kind_id, registry).into();
                suggested.push((kind_id.clone(), GridPickerItem { name, ..item }));
            } else {
                kept.push(item);
            }
        }
        group.items = kept;
    }
    groups.retain(|group| !group.items.is_empty());

    order_curated_first(&mut suggested, |(kind_id, _)| kind_id.as_str());
    if !suggested.is_empty() {
        groups.insert(
            0,
            GridPickerGroup {
                label: tr!("overlays_wire_scope_suggested").into(),
                dot_color: palette.brand,
                scope: GridScope::Named(SharedString::from(SUGGESTED_SCOPE)),
                items: suggested.into_iter().map(|(_, item)| item).collect(),
            },
        );
    }

    (groups, picks)
}

pub(super) fn default_action_name(
    overlay: &OverlayDefinition,
    trigger: &dyn TriggerKindDescriptor,
) -> String {
    format!("{} on {}", overlay.display_name, trigger.label())
}

pub(super) fn wording_specs(fields: &[FormField], suggested: &OverlayConfig) -> Vec<WordingSpec> {
    fields
        .iter()
        .filter_map(|spec| match spec {
            FormField::Text {
                key, placeholder, ..
            } => Some((*key, *placeholder)),
            FormField::TextArea { key, .. } => Some((*key, "")),
            _ => None,
        })
        .map(|(key, placeholder)| WordingSpec {
            key: key.to_owned(),
            label: fields.iter().find(|spec| spec.key() == key).map_or_else(
                || key.to_owned(),
                |spec| field_label(OVERLAY_SEND_KIND_ID, spec),
            ),
            placeholder: field_placeholder(OVERLAY_SEND_KIND_ID, key, placeholder),
            seed: suggested
                .get(key)
                .and_then(Variant::as_str)
                .unwrap_or_default()
                .to_owned(),
        })
        .collect()
}

pub(super) fn written_content<'a>(
    lines: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> OverlayConfig {
    lines
        .into_iter()
        .filter(|(_, text)| !text.trim().is_empty())
        .map(|(key, text)| (key.to_owned(), Variant::String(text.to_owned())))
        .collect()
}

pub(super) fn queue_choices(queues: Vec<Queue>) -> Vec<(QueueId, String)> {
    let mut choices: Vec<(QueueId, String)> = queues
        .into_iter()
        .filter(|queue| !queue.is_default())
        .map(|queue| (queue.id, queue.name))
        .collect();
    choices.sort_by_key(|(_, name)| name.to_lowercase());
    choices
}

pub(super) fn draft_wiring(plan: OverlayWiringPlan, registry: &TriggerRegistry) -> WiringDraft {
    let action = match plan.action() {
        PlannedAction::Create { action, queue } => ActionRecord::Create {
            name: action.name.clone(),
            queue: queue.name.clone(),
        },
        PlannedAction::Extend { action } => ActionRecord::Extend {
            name: action.name.clone(),
        },
    };
    let trigger_name = |instance: &forge_types::TriggerInstance| {
        forge_form_kit::trigger_instance_name(&instance.name, registry.get(&instance.kind_id))
    };
    let trigger = match plan.trigger() {
        PlannedTrigger::Create(instance) => TriggerRecord::Create(trigger_name(instance)),
        PlannedTrigger::Reuse(instance) => TriggerRecord::Reuse(trigger_name(instance)),
    };
    WiringDraft {
        action,
        trigger,
        plan,
    }
}

pub(super) fn refusal_message(refusal: &OverlayWiringRefusal) -> String {
    match refusal {
        OverlayWiringRefusal::OverlayKindNotEligible { .. } => tr!("overlays_wire_refused_overlay"),
        OverlayWiringRefusal::ActionNameEmpty => tr!("overlays_wire_refused_name"),
        OverlayWiringRefusal::ActionMissing { .. } => tr!("overlays_wire_refused_action"),
        OverlayWiringRefusal::QueueMissing { .. } => tr!("overlays_wire_refused_queue"),
        OverlayWiringRefusal::TargetMissing { .. } | OverlayWiringRefusal::PlanOutdated => {
            tr!("overlays_wire_refused_missing")
        }
    }
}
