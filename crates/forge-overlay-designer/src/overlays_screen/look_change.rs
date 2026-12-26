use std::collections::HashSet;
use std::sync::Arc;

use forge_components::Icon;
use forge_overlay::config::{SOUND, with_split_accent};
use forge_overlay::{
    ConfigSection, ContentFeed, OverlayConfig, OverlayKindDescriptor, SectionedField,
};
use forge_registry::FormField;
use forge_storage::OverlayId;
use gpui::Context;

use super::base_sections::{BaseLaunch, LookSummary};
use super::kind_visuals::kind_text;
use super::writes::{Regenerated, regenerate};
use super::{OverlayProblem, OverlaysView};
use crate::overlays_screen::delivery_failure::delivery_failure;
use forge_ui_base::RepoFailure;

pub(super) fn look_summary(descriptor: &dyn OverlayKindDescriptor) -> LookSummary {
    LookSummary {
        kind_id: descriptor.id().to_owned(),
        label: kind_text(descriptor.label()),
        summary: kind_text(descriptor.summary()),
        icon: Icon::from_name(descriptor.icon_name()),
        disposition: descriptor.delivery_disposition(),
        draws: descriptor.has_visual_page(),
        slot_bound: descriptor.content_feed() == ContentFeed::LatestSlot,
    }
}

pub(super) fn panel_specs(descriptor: &dyn OverlayKindDescriptor) -> Vec<SectionedField> {
    let slot_bound = descriptor.content_feed() == ContentFeed::LatestSlot;
    descriptor
        .config_fields()
        .into_iter()
        .filter(|sectioned| !(slot_bound && sectioned.field.key() == SOUND))
        .map(|sectioned| {
            if slot_bound || sectioned.delivered || sectioned.section != ConfigSection::Content {
                return sectioned;
            }
            SectionedField {
                section: ConfigSection::Card,
                ..sectioned
            }
        })
        .collect()
}

pub(super) fn carried_config(
    descriptor: &dyn OverlayKindDescriptor,
    config: &OverlayConfig,
) -> OverlayConfig {
    let mut declared = HashSet::new();
    for sectioned in descriptor.config_fields() {
        declared_keys(&sectioned.field, &mut declared);
    }
    with_split_accent(config)
        .into_iter()
        .filter(|(key, _)| declared.contains(key.as_str()))
        .collect()
}

fn declared_keys(field: &FormField, out: &mut HashSet<&'static str>) {
    out.insert(field.key());
    if let FormField::Optional { inner, .. } = field {
        declared_keys(inner, out);
    }
}

impl OverlaysView {
    pub(super) fn base_launch(
        &self,
        descriptor: &dyn OverlayKindDescriptor,
        id: &OverlayId,
    ) -> BaseLaunch {
        let mut looks: Vec<LookSummary> = self.handles.kinds.all().map(look_summary).collect();
        looks.sort_by(|a, b| a.label.cmp(&b.label));
        BaseLaunch {
            look: look_summary(descriptor),
            looks,
            receiver: self.receiver.as_ref() == Some(id),
        }
    }

    pub(super) fn change_look(
        &mut self,
        id: OverlayId,
        kind_id: String,
        config: OverlayConfig,
        cx: &mut Context<Self>,
    ) {
        let Some(descriptor) = self.handles.kinds.get(&kind_id) else {
            self.report(OverlayProblem::UnknownType, cx);
            return;
        };
        let carried = carried_config(descriptor, &config);
        let schema_version = descriptor.config_schema_version();
        let service = self.handles.service.clone();
        let samples = Arc::clone(&self.handles.samples);
        let target = id.clone();
        forge_ui_base::run_async(
            &self.handles.rt_handle,
            async move {
                let changed = service
                    .change_look(&id, kind_id, carried, schema_version)
                    .await
                    .map_err(delivery_failure)?;
                if !changed {
                    return Ok((false, Regenerated::default()));
                }
                Ok((true, regenerate(&service, samples.as_ref(), &id).await))
            },
            move |this, result: Result<(bool, Regenerated), RepoFailure>, cx| match result {
                Ok((true, regenerated)) => {
                    this.apply_regenerated(&target, regenerated, cx);
                    this.load(cx);
                }
                Ok((false, _)) => this.report(OverlayProblem::Missing, cx),
                Err(message) => this.report(message.into(), cx),
            },
            cx,
        );
    }
}
