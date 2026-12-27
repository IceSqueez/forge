use std::rc::Rc;

use forge_components::{
    ActivePresentation, DateShape, Density, FONT_XS, FONT_XXS, ForgePalette, Icon, ModalSize,
    Radius, Spacing, destructive_button, failure_note, fmt_display, ghost_button, icon, modal,
    modal_width, radius, spacing, tr,
};
use forge_transfer::{BackupCategory, BundleSummary};
use gpui::{AnyElement, App, ClickEvent, Rgba, Window, div, prelude::*, px};

use crate::backup_schedule::category_label;
use crate::restore_problem::RestoreProblem;

const UNKNOWN_FACT: &str = "-";
const PART_SEPARATOR: &str = ", ";

#[derive(Debug, Clone, PartialEq, Eq)]
struct RestoreScope {
    replaced: Vec<BackupCategory>,
    kept: Vec<BackupCategory>,
}

impl RestoreScope {
    fn of(included: &[BackupCategory]) -> Option<Self> {
        let (replaced, kept): (Vec<_>, Vec<_>) = BackupCategory::ALL
            .into_iter()
            .partition(|category| included.contains(category));
        (!kept.is_empty()).then_some(Self { replaced, kept })
    }
}

fn joined_labels(categories: &[BackupCategory]) -> String {
    categories
        .iter()
        .map(|category| category_label(*category))
        .collect::<Vec<_>>()
        .join(PART_SEPARATOR)
}

#[derive(Debug)]
pub(crate) struct ConfirmFacts {
    created: String,
    forge_version: String,
    schema: String,
    scope: Option<RestoreScope>,
}

impl ConfirmFacts {
    pub(crate) fn of(summary: &BundleSummary) -> Self {
        match summary {
            BundleSummary::Encrypted(manifest) => Self {
                created: fmt_display(DateShape::DateTime, manifest.created_at),
                forge_version: manifest.forge_version.clone(),
                schema: manifest.schema_version.to_string(),
                scope: RestoreScope::of(&manifest.categories),
            },
            BundleSummary::LegacyUnencrypted => Self {
                created: UNKNOWN_FACT.to_owned(),
                forge_version: UNKNOWN_FACT.to_owned(),
                schema: UNKNOWN_FACT.to_owned(),
                scope: None,
            },
        }
    }
}

pub(crate) struct ConfirmCard<'a> {
    pub(crate) facts: &'a ConfirmFacts,
    pub(crate) recording: bool,
    pub(crate) problem: Option<&'a RestoreProblem>,
}

pub(crate) fn fact(label: String, value: &str, palette: &ForgePalette, cx: &App) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(FONT_XXS)
                .text_color(palette.text_muted)
                .child(label.to_uppercase()),
        )
        .child(
            div()
                .font_family(cx.mono_family())
                .text_size(FONT_XS)
                .text_color(palette.text_primary)
                .child(value.to_owned()),
        )
        .into_any_element()
}

pub(crate) fn statement(
    glyph: Icon,
    tint: Rgba,
    text: String,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(spacing(Spacing::Xs, density))
        .child(icon(glyph, FONT_XS, tint))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(palette.text_secondary)
                .child(text),
        )
        .into_any_element()
}

impl ConfirmCard<'_> {
    fn facts_panel(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xxs, density))
            .p(spacing(Spacing::Sm, density))
            .rounded(radius(Radius::Md))
            .bg(palette.surface_overlay)
            .child(fact(
                tr!("restore_confirm_created"),
                &self.facts.created,
                palette,
                cx,
            ))
            .child(fact(
                tr!("restore_confirm_forge_version"),
                &self.facts.forge_version,
                palette,
                cx,
            ))
            .child(fact(
                tr!("restore_confirm_schema"),
                &self.facts.schema,
                palette,
                cx,
            ))
            .into_any_element()
    }

    fn statements(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        let mut statements = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density));
        if let Some(scope) = &self.facts.scope {
            statements = statements
                .child(statement(
                    Icon::Refresh,
                    palette.warning,
                    tr!(
                        "restore_confirm_scope_replaced",
                        parts = joined_labels(&scope.replaced)
                    ),
                    palette,
                    density,
                    cx,
                ))
                .child(statement(
                    Icon::Lock,
                    palette.success,
                    tr!(
                        "restore_confirm_scope_kept",
                        parts = joined_labels(&scope.kept)
                    ),
                    palette,
                    density,
                    cx,
                ));
        }
        statements
            .child(statement(
                Icon::Database,
                palette.success,
                tr!("restore_confirm_snapshot_kept"),
                palette,
                density,
                cx,
            ))
            .child(statement(
                Icon::Refresh,
                palette.info,
                tr!("restore_confirm_closes"),
                palette,
                density,
                cx,
            ))
            .child(statement(
                Icon::Key,
                palette.warning,
                tr!("restore_confirm_relogin"),
                palette,
                density,
                cx,
            ))
            .child(statement(
                Icon::AlertTriangle,
                palette.danger,
                tr!("restore_confirm_one_machine"),
                palette,
                density,
                cx,
            ))
            .into_any_element()
    }

    pub(crate) fn render(
        self,
        palette: &ForgePalette,
        density: Density,
        on_cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        on_confirm: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        let on_cancel = Rc::new(on_cancel);
        let cancel_from_footer = Rc::clone(&on_cancel);
        let facts = self.facts_panel(palette, density, cx);
        let statements = self.statements(palette, density, cx);

        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Md, density))
            .child(facts)
            .child(statements);
        if let Some(problem) = self.problem {
            body = body.child(failure_note(&problem.message(), palette, density, cx));
        }

        let confirm_label = if self.recording {
            tr!("restore_confirm_btn_busy")
        } else {
            tr!("restore_confirm_btn")
        };
        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(spacing(Spacing::Xs, density))
            .child(
                ghost_button(tr!("common_cancel"), palette)
                    .disabled(self.recording)
                    .on_click("restore-confirm-cancel", move |event, window, cx| {
                        cancel_from_footer(event, window, cx)
                    }),
            )
            .child(
                destructive_button(confirm_label, palette)
                    .busy(self.recording)
                    .on_click("restore-confirm-apply", on_confirm),
            );

        let subtitle = if self.facts.scope.is_some() {
            tr!("restore_confirm_subtitle_scoped")
        } else {
            tr!("restore_confirm_subtitle")
        };
        modal(tr!("restore_confirm_title"), body, palette)
            .header_icon(Icon::History, palette.warning)
            .subtitle(subtitle)
            .width(modal_width(ModalSize::Sm))
            .footer(footer)
            .on_close("restore-confirm-close", move |event, window, cx| {
                on_cancel(event, window, cx)
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use forge_components::tr;
    use forge_storage::Language;
    use forge_transfer::{BackupCategory, BundleSummary};
    use rstest::rstest;

    use super::{ConfirmFacts, RestoreScope, joined_labels};
    use crate::backup_schedule::category_label;
    use crate::test_support::install_language;

    mod restore_scope {
        use super::*;

        #[test]
        fn none_for_full_bundle() {
            assert_eq!(RestoreScope::of(&BackupCategory::ALL), None);
        }

        #[test]
        fn splits_partial_bundle_in_canonical_order() {
            let scope = RestoreScope::of(&[BackupCategory::Overlays, BackupCategory::Database]);

            assert_eq!(
                scope,
                Some(RestoreScope {
                    replaced: vec![BackupCategory::Database, BackupCategory::Overlays],
                    kept: vec![
                        BackupCategory::Media,
                        BackupCategory::Voices,
                        BackupCategory::Assets,
                    ],
                })
            );
        }
    }

    mod confirm_facts {
        use super::*;

        #[test]
        fn no_scope_for_legacy_bundle() {
            assert_eq!(
                ConfirmFacts::of(&BundleSummary::LegacyUnencrypted).scope,
                None
            );
        }
    }

    mod scope_lines {
        use super::*;

        const REPLACED: [BackupCategory; 2] = [BackupCategory::Database, BackupCategory::Media];
        const KEPT: [BackupCategory; 3] = [
            BackupCategory::Voices,
            BackupCategory::Overlays,
            BackupCategory::Assets,
        ];

        fn unmarked(text: String) -> String {
            text.replace(crate::test_support::FORMAT_ISOLATES, "")
        }

        fn replaced_line() -> String {
            unmarked(tr!(
                "restore_confirm_scope_replaced",
                parts = joined_labels(&REPLACED)
            ))
        }

        fn kept_line() -> String {
            unmarked(tr!(
                "restore_confirm_scope_kept",
                parts = joined_labels(&KEPT)
            ))
        }

        fn names_any(line: &str, parts: &[BackupCategory]) -> Vec<String> {
            parts
                .iter()
                .map(|part| category_label(*part))
                .filter(|label| line.contains(label.as_str()))
                .collect()
        }

        fn misses_any(line: &str, parts: &[BackupCategory]) -> Vec<String> {
            parts
                .iter()
                .map(|part| category_label(*part))
                .filter(|label| !line.contains(label.as_str()))
                .collect()
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn replaced_line_names_every_replaced_part(#[case] language: Language) {
            install_language(language);

            assert_eq!(
                misses_any(&replaced_line(), &REPLACED),
                Vec::<String>::new()
            );
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn replaced_line_names_no_kept_part(#[case] language: Language) {
            install_language(language);

            assert_eq!(names_any(&replaced_line(), &KEPT), Vec::<String>::new());
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn kept_line_names_every_kept_part(#[case] language: Language) {
            install_language(language);

            assert_eq!(misses_any(&kept_line(), &KEPT), Vec::<String>::new());
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn kept_line_names_no_replaced_part(#[case] language: Language) {
            install_language(language);

            assert_eq!(names_any(&kept_line(), &REPLACED), Vec::<String>::new());
        }

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn scoped_subtitle_is_translated(#[case] language: Language) {
            install_language(language);

            assert!(!tr!("restore_confirm_subtitle_scoped").starts_with("restore_confirm_"));
        }
    }
}
