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

#[cfg(test)]
mod tests {
    use forge_overlay::config::{
        ACCENT, BORDER_COLOR, DURATION, HEADLINE, ICON, SOUND, SPEECH, SPEECH_VOICE, TEXT_COLOR,
    };
    use forge_overlay::kinds::alert::AlertOverlayKind;
    use forge_overlay::kinds::chat::ChatOverlayKind;
    use forge_overlay::kinds::latest::LatestOverlayKind;
    use forge_overlay::{
        ConfigSection, DeliveryDisposition, PageAssets, PreviewComposition, SectionedField,
    };
    use forge_types::Variant;

    use super::*;

    const GUARDED_CODE: forge_types::MessageCode =
        forge_types::MessageCode::from_static("probe", "guarded");

    const GUARDED: &str = "outline";
    const GUARDED_VALUE: &str = "outline_width";

    fn stored(keys: &[&str]) -> OverlayConfig {
        keys.iter()
            .map(|key| ((*key).to_owned(), Variant::String(format!("{key}-value"))))
            .collect()
    }

    fn keys(config: &OverlayConfig) -> Vec<&str> {
        config.keys().map(String::as_str).collect()
    }

    struct GuardedLook;

    impl OverlayKindDescriptor for GuardedLook {
        fn id(&self) -> &str {
            "overlay.guarded"
        }

        fn label(&self) -> forge_types::MessageCode {
            GUARDED_CODE
        }

        fn summary(&self) -> forge_types::MessageCode {
            GUARDED_CODE
        }

        fn icon_name(&self) -> &str {
            ""
        }

        fn delivery_disposition(&self) -> DeliveryDisposition {
            DeliveryDisposition::Replace
        }

        fn order_sensitive(&self) -> bool {
            false
        }

        fn config_schema_version(&self) -> u32 {
            1
        }

        fn look_fields(&self) -> Vec<SectionedField> {
            vec![SectionedField {
                section: ConfigSection::Card,
                delivered: false,
                field: FormField::Optional {
                    key: GUARDED,
                    label: "Outline",
                    inner: Box::new(FormField::Integer {
                        key: GUARDED_VALUE,
                        label: "Width",
                        min: 0,
                        max: 10,
                    }),
                },
            }]
        }

        fn page_assets(&self) -> forge_overlay::PageAssets {
            PageAssets {
                markup: "",
                style: "",
                behavior: "",
            }
        }

        fn preview(
            &self,
            config: &OverlayConfig,
            language: forge_types::NamesLanguage,
        ) -> PreviewComposition {
            AlertOverlayKind.preview(config, language)
        }
    }

    mod carried_config {
        use super::*;

        #[test]
        fn keeps_only_keys_new_look_declares() {
            let from_alert = stored(&[
                HEADLINE,
                ICON,
                DURATION,
                TEXT_COLOR,
                BORDER_COLOR,
                SOUND,
                SPEECH,
                SPEECH_VOICE,
            ]);

            let carried = carried_config(&ChatOverlayKind, &from_alert);

            assert_eq!(
                keys(&carried),
                vec![BORDER_COLOR, SOUND, SPEECH, SPEECH_VOICE, TEXT_COLOR]
            );
        }

        #[test]
        fn keeps_stored_value_over_new_look_default() {
            let from_alert = stored(&[TEXT_COLOR, SPEECH]);

            let carried = carried_config(&ChatOverlayKind, &from_alert);

            assert_eq!(carried, from_alert);
        }

        #[test]
        fn splits_legacy_accent_into_missing_color() {
            let legacy = OverlayConfig::from([
                (ACCENT.to_owned(), Variant::String("red".to_owned())),
                (TEXT_COLOR.to_owned(), Variant::String("sky".to_owned())),
            ]);

            let carried = carried_config(&ChatOverlayKind, &legacy);

            assert_eq!(
                carried,
                OverlayConfig::from([
                    (TEXT_COLOR.to_owned(), Variant::String("sky".to_owned())),
                    (BORDER_COLOR.to_owned(), Variant::String("red".to_owned())),
                ])
            );
        }

        #[test]
        fn keeps_guarded_value_with_its_toggle() {
            let before = stored(&[GUARDED, GUARDED_VALUE]);

            let carried = carried_config(&GuardedLook, &before);

            assert_eq!(keys(&carried), vec![GUARDED, GUARDED_VALUE]);
        }
    }

    fn section_of(specs: &[SectionedField], key: &str) -> ConfigSection {
        specs
            .iter()
            .find(|sectioned| sectioned.field.key() == key)
            .unwrap_or_else(|| panic!("no field {key} in the panel"))
            .section
    }

    fn undelivered_content_keys(fields: &[SectionedField]) -> Vec<&'static str> {
        fields
            .iter()
            .filter(|sectioned| sectioned.section == ConfigSection::Content && !sectioned.delivered)
            .map(|sectioned| sectioned.field.key())
            .collect()
    }

    mod panel_specs {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::alert(&AlertOverlayKind)]
        #[case::chat(&ChatOverlayKind)]
        fn moves_undelivered_content_to_card(#[case] descriptor: &dyn OverlayKindDescriptor) {
            let declared = undelivered_content_keys(&descriptor.config_fields());
            assert!(!declared.is_empty());
            let specs = panel_specs(descriptor);

            let misplaced: Vec<&str> = declared
                .into_iter()
                .filter(|key| section_of(&specs, key) != ConfigSection::Card)
                .collect();

            assert_eq!(misplaced, Vec::<&str>::new());
        }

        #[test]
        fn keeps_delivered_content_in_content() {
            let specs = panel_specs(&AlertOverlayKind);

            assert_eq!(section_of(&specs, HEADLINE), ConfigSection::Content);
        }

        #[test]
        fn slot_bound_look_keeps_declared_sections() {
            let declared = LatestOverlayKind.config_fields();
            assert!(!undelivered_content_keys(&declared).is_empty());

            let specs = panel_specs(&LatestOverlayKind);

            let moved: Vec<&str> = specs
                .iter()
                .filter(|sectioned| {
                    declared
                        .iter()
                        .find(|d| d.field.key() == sectioned.field.key())
                        .is_none_or(|original| original.section != sectioned.section)
                })
                .map(|sectioned| sectioned.field.key())
                .collect();

            assert_eq!(moved, Vec::<&str>::new());
        }
    }
}
