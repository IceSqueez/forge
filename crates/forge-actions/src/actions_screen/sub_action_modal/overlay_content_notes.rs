use super::EditSubActionForm;
use super::field_grid::{with_field_helper, with_field_warning};
use forge_components::{Density, ForgePalette, tr};
use forge_form_kit::ConfigField;
use forge_overlay::OVERLAY_SEND_KIND_ID;
use gpui::{AnyElement, App, Context, IntoElement, div};

impl EditSubActionForm {
    pub(super) fn watch_delivered_content(&mut self, cx: &mut Context<Self>) {
        self.content_watch.clear();
        if self.kind_id != OVERLAY_SEND_KIND_ID {
            return;
        }
        let mut watched = Vec::new();
        for field in &self.fields[self.base_field_count..] {
            match field {
                ConfigField::Input { input, .. } => {
                    watched.push(cx.observe(input, |_, _, cx| cx.notify()));
                }
                ConfigField::Area { area, .. } => {
                    watched.push(cx.observe(area, |_, _, cx| cx.notify()));
                }
                _ => {}
            }
        }
        self.content_watch = watched;
    }

    fn delivered_content_is_blank(&self, cx: &App) -> Option<bool> {
        if self.kind_id != OVERLAY_SEND_KIND_ID {
            return None;
        }
        let mut any_field = false;
        for field in &self.fields[self.base_field_count..] {
            let text = match field {
                ConfigField::Input { input, .. } => input.read(cx).content().to_owned(),
                ConfigField::Area { area, .. } => area.read(cx).content().to_owned(),
                _ => continue,
            };
            any_field = true;
            if !text.trim().is_empty() {
                return Some(false);
            }
        }
        any_field.then_some(true)
    }

    pub(super) fn overlay_content_notes(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> Vec<AnyElement> {
        let Some(all_blank) = self.delivered_content_is_blank(cx) else {
            return Vec::new();
        };
        let mut notes = vec![with_field_helper(
            div().into_any_element(),
            tr!("actions_overlay_content_helper"),
            palette,
            density,
            cx,
        )];
        if all_blank {
            notes.push(with_field_warning(
                div().into_any_element(),
                tr!("actions_overlay_content_blank_warning"),
                palette,
                density,
                cx,
            ));
        }
        notes
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use forge_components::{Presentation, ThemeId, bind_picker_keys, bind_text_input_keys};
    use forge_registry::{FormField, FormRefinement, FormSchemaSource};
    use gpui::{Entity, TestAppContext, VisualTestContext};

    use super::super::{EditSubActionForm, SubFormLaunch, SubFormTarget};
    use crate::test_support::runtime;
    use forge_form_kit::ConfigField;
    use forge_overlay::OVERLAY_SEND_KIND_ID;

    const SCHEMA_KEY: &str = "test.content";

    struct ContentStub {
        fields: fn() -> Vec<FormField>,
    }

    impl FormSchemaSource for ContentStub {
        fn fields_for(&self, _schema_key: &str, _selector_value: &str) -> Vec<FormField> {
            (self.fields)()
        }
    }

    fn text_and_media() -> Vec<FormField> {
        vec![
            FormField::Text {
                key: "headline",
                label: "Headline",
                placeholder: "e.g. x",
            },
            FormField::TextArea {
                key: "body",
                label: "Body",
            },
            FormField::DynamicSelect {
                key: "show_image",
                label: "Image",
                options_key: "images",
            },
        ]
    }

    fn media_only() -> Vec<FormField> {
        vec![FormField::DynamicSelect {
            key: "show_image",
            label: "Image",
            options_key: "images",
        }]
    }

    fn open<'a>(
        cx: &'a mut TestAppContext,
        kind_id: &str,
        fields: fn() -> Vec<FormField>,
    ) -> (
        Entity<EditSubActionForm>,
        &'a mut VisualTestContext,
        tokio::runtime::Runtime,
    ) {
        crate::test_support::install_language(forge_storage::Language::En);
        cx.update(|cx| {
            cx.set_global(Presentation::new(
                ThemeId::ForgeDefault,
                forge_components::Density::Cozy,
            ));
            bind_picker_keys(cx);
            bind_text_input_keys(cx);
        });
        let launch = SubFormLaunch {
            kind_id: kind_id.to_owned(),
            target: SubFormTarget::Add,
            specs: Vec::new(),
            output_name_keys: Vec::new(),
            config: [(
                "overlay".to_owned(),
                forge_types::Variant::String("lower-third".to_owned()),
            )]
            .into_iter()
            .collect(),
            name_value: String::new(),
            condition_value: String::new(),
            continue_on_error: false,
            kind_label: "Send to overlay".to_owned(),
            icon_name: "gift".to_owned(),
            group: None,
            chain_len: 0,
            options_seed: HashMap::new(),
            refinement: Some(FormRefinement {
                selector_key: "overlay",
                schema_key: SCHEMA_KEY,
            }),
            schema: Arc::new(ContentStub { fields }),
        };
        let rt = runtime();
        let handle = rt.handle().clone();
        let (form, vcx) =
            cx.add_window_view(move |_window, cx| EditSubActionForm::new(launch, handle, cx));
        vcx.run_until_parked();
        (form, vcx, rt)
    }

    fn type_into(
        form: &Entity<EditSubActionForm>,
        vcx: &mut VisualTestContext,
        key: &str,
        text: &str,
    ) {
        vcx.update(|_window, cx| {
            let targets: Vec<_> = form
                .read(cx)
                .fields
                .iter()
                .filter_map(|field| match field {
                    ConfigField::Input { key: k, input, .. } if k == key => {
                        Some((Some(input.clone()), None))
                    }
                    ConfigField::Area { key: k, area, .. } if k == key => {
                        Some((None, Some(area.clone())))
                    }
                    _ => None,
                })
                .collect();
            for (input, area) in targets {
                if let Some(input) = input {
                    input.update(cx, |input, cx| input.set_content(text.to_owned(), cx));
                }
                if let Some(area) = area {
                    area.update(cx, |area, cx| area.set_content(text.to_owned(), cx));
                }
            }
        });
    }

    fn blank(form: &Entity<EditSubActionForm>, vcx: &mut VisualTestContext) -> Option<bool> {
        vcx.update(|_window, cx| form.read(cx).delivered_content_is_blank(cx))
    }

    mod delivered_content_blank {
        use super::*;

        #[gpui::test]
        fn true_for_untouched_fields(cx: &mut TestAppContext) {
            let (form, vcx, _rt) = open(cx, OVERLAY_SEND_KIND_ID, text_and_media);

            assert_eq!(blank(&form, vcx), Some(true));
        }

        #[gpui::test]
        fn true_for_whitespace_only_content(cx: &mut TestAppContext) {
            let (form, vcx, _rt) = open(cx, OVERLAY_SEND_KIND_ID, text_and_media);
            type_into(&form, vcx, "headline", "  \t ");
            type_into(&form, vcx, "body", "\n  ");

            assert_eq!(blank(&form, vcx), Some(true));
        }

        #[gpui::test]
        fn false_once_one_field_filled(cx: &mut TestAppContext) {
            let (form, vcx, _rt) = open(cx, OVERLAY_SEND_KIND_ID, text_and_media);
            type_into(&form, vcx, "body", "hello");

            assert_eq!(blank(&form, vcx), Some(false));
        }

        #[gpui::test]
        fn none_for_media_only_form(cx: &mut TestAppContext) {
            let (form, vcx, _rt) = open(cx, OVERLAY_SEND_KIND_ID, media_only);

            assert_eq!(blank(&form, vcx), None);
        }

        #[gpui::test]
        fn none_for_other_step_kind(cx: &mut TestAppContext) {
            let (form, vcx, _rt) = open(cx, "twitch.chat.send", text_and_media);

            assert_eq!(blank(&form, vcx), None);
        }
    }
}
