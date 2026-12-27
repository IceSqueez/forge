use forge_components::{ActivePresentation, ForgePalette, field_label, scaled, section_label, tr};
use forge_overlay::config::{
    DESIGN_HEIGHT, DESIGN_SIZE_MAX_PX, DESIGN_SIZE_MIN_PX, DESIGN_WIDTH, MARGIN_SIDES, POSITION,
};
use forge_overlay::{ConfigSection, ContentMargins, DesignSize, OverlayConfig};
use gpui::{AnyElement, Context, Pixels, div, prelude::*, px};

use super::base_sections::{hinted, section_heading};
use super::property_panel::{FIELD_GAP, OverlayPropertyPanel, SECTION_GAP, SECTION_TOP_GAP};
use forge_form_kit::{ConfigField, InputFlavor, render_config_control};

const PAIR_GAP: Pixels = px(8.0);

fn bounded_design_px(typed: &str, current: i64) -> i64 {
    typed
        .trim()
        .parse::<i64>()
        .unwrap_or(current)
        .clamp(DESIGN_SIZE_MIN_PX, DESIGN_SIZE_MAX_PX)
}

pub(super) fn with_source_box(defaults: &OverlayConfig, sparse: OverlayConfig) -> OverlayConfig {
    let mut effective = defaults.clone();
    effective.extend(
        sparse
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    let mut carried = sparse;
    DesignSize::read(&effective, DesignSize::BROWSER_SOURCE_DEFAULT).write_into(&mut carried);
    ContentMargins::read(&effective, ContentMargins::NONE).write_into(&mut carried);
    carried
}

impl OverlayPropertyPanel {
    fn stored_design_size(&self) -> DesignSize {
        let fallback = DesignSize::read(&self.defaults, DesignSize::BROWSER_SOURCE_DEFAULT);
        DesignSize::read(&self.stored, fallback)
    }

    pub(super) fn bound_design_inputs(&self, cx: &mut Context<Self>) {
        let current = self.stored_design_size();
        let corrections: Vec<_> = self
            .fields
            .iter()
            .filter_map(|field| {
                let ConfigField::Input {
                    key,
                    flavor: InputFlavor::Integer(_),
                    input,
                    ..
                } = field
                else {
                    return None;
                };
                let held = match key.as_str() {
                    DESIGN_WIDTH => current.width,
                    DESIGN_HEIGHT => current.height,
                    _ => return None,
                };
                let typed = input.read(cx).content().to_owned();
                let settled = bounded_design_px(&typed, i64::from(held)).to_string();
                (typed.trim() != settled).then(|| (input.clone(), settled))
            })
            .collect();
        for (input, settled) in corrections {
            input.update(cx, |input, cx| input.set_content(settled, cx));
        }
    }

    pub(super) fn render_placement_section(
        &self,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let density = cx.density();
        let view = cx.entity();
        let handlers = self.handlers();
        let labelled = |key: &str| {
            self.fields
                .iter()
                .find(|field| field.key() == key)
                .map(|field| {
                    field_label(
                        palette,
                        self.label_of(key).to_uppercase(),
                        render_config_control(
                            field,
                            palette,
                            "overlays-panel",
                            &view,
                            &handlers,
                            density,
                            cx,
                        ),
                    )
                    .tone(palette.text_faint)
                })
        };

        let position =
            labelled(POSITION).map(|field| div().pb(scaled(FIELD_GAP, density)).child(field));
        let width = labelled(DESIGN_WIDTH);
        let height = labelled(DESIGN_HEIGHT);
        let margins: Vec<_> = MARGIN_SIDES
            .iter()
            .filter_map(|key| labelled(key))
            .collect();
        if position.is_none() && width.is_none() && height.is_none() && margins.is_empty() {
            return None;
        }

        let size_row = (width.is_some() || height.is_some()).then(|| {
            let pair = div()
                .w_full()
                .flex()
                .gap(scaled(PAIR_GAP, density))
                .children(width.map(|field| div().flex_1().min_w(px(0.0)).child(field)))
                .children(height.map(|field| div().flex_1().min_w(px(0.0)).child(field)));
            div().pb(scaled(FIELD_GAP, density)).child(hinted(
                pair,
                tr!("overlays_source_size_hint"),
                palette,
                density,
                cx,
            ))
        });

        let last = margins.len().saturating_sub(1);
        let margin_rows = margins.into_iter().enumerate().map(|(index, field)| {
            let row = if index == last {
                hinted(
                    field,
                    tr!("overlays_source_margin_hint"),
                    palette,
                    density,
                    cx,
                )
            } else {
                field.into_any_element()
            };
            div().pb(scaled(FIELD_GAP, density)).child(row)
        });

        Some(
            div()
                .flex()
                .flex_col()
                .pt(SECTION_TOP_GAP)
                .child(div().pb(SECTION_GAP).child(section_label(
                    section_heading(ConfigSection::Placement).to_uppercase(),
                    palette,
                    cx,
                )))
                .children(position)
                .children(size_row)
                .children(margin_rows)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use forge_overlay::config::{
        DESIGN_HEIGHT, DESIGN_WIDTH, HEADLINE, MARGIN_BOTTOM, MARGIN_LEFT, MARGIN_MAX_PERCENT,
        MARGIN_MIN_PERCENT, MARGIN_RIGHT, MARGIN_TOP,
    };
    use forge_overlay::kinds::chat::ChatOverlayKind;
    use forge_types::Variant;

    use super::*;
    use crate::overlays_screen::look_change::carried_config;

    const HELD: i64 = 1280;

    fn config(entries: &[(&str, i64)]) -> OverlayConfig {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), Variant::Int(*value)))
            .collect()
    }

    fn source_box_of(carried: &OverlayConfig) -> (DesignSize, ContentMargins) {
        (
            DesignSize::read(
                carried,
                DesignSize {
                    width: 0,
                    height: 0,
                },
            ),
            ContentMargins::read(carried, ContentMargins::even(u32::MAX)),
        )
    }

    mod bounded_design_px {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::plain("1920", 1920)]
        #[case::padded(" 1080 ", 1080)]
        #[case::far_over_max("99999", DESIGN_SIZE_MAX_PX)]
        #[case::one_over_max("7681", DESIGN_SIZE_MAX_PX)]
        #[case::at_max("7680", DESIGN_SIZE_MAX_PX)]
        #[case::at_min("40", DESIGN_SIZE_MIN_PX)]
        #[case::one_under_min("39", DESIGN_SIZE_MIN_PX)]
        #[case::zero("0", DESIGN_SIZE_MIN_PX)]
        #[case::negative("-640", DESIGN_SIZE_MIN_PX)]
        fn clamps_typed_size_into_page_bounds(#[case] typed: &str, #[case] expected: i64) {
            assert_eq!(bounded_design_px(typed, HELD), expected);
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::word("wide")]
        #[case::fraction("12.5")]
        #[case::unit_suffix("1920px")]
        #[case::inner_space("1 920")]
        #[case::overflowing("99999999999999999999")]
        fn keeps_held_size_for_non_number(#[case] typed: &str) {
            assert_eq!(bounded_design_px(typed, HELD), HELD);
        }

        #[test]
        fn clamps_held_size_when_typed_text_unusable() {
            assert_eq!(bounded_design_px("", 99_999), DESIGN_SIZE_MAX_PX);
        }
    }

    mod with_source_box {
        use super::*;

        #[test]
        fn carries_old_default_box_when_untouched() {
            let defaults = config(&[
                (DESIGN_WIDTH, 1920),
                (DESIGN_HEIGHT, 120),
                (MARGIN_TOP, 10),
                (MARGIN_RIGHT, 5),
                (MARGIN_BOTTOM, 10),
                (MARGIN_LEFT, 5),
            ]);

            let carried = with_source_box(&defaults, OverlayConfig::new());

            assert_eq!(
                source_box_of(&carried),
                (
                    DesignSize {
                        width: 1920,
                        height: 120
                    },
                    ContentMargins {
                        top: 10,
                        right: 5,
                        bottom: 10,
                        left: 5
                    }
                )
            );
        }

        #[test]
        fn user_box_wins_over_old_default() {
            let defaults = config(&[(DESIGN_WIDTH, 800), (DESIGN_HEIGHT, 600), (MARGIN_TOP, 0)]);
            let sparse = config(&[(DESIGN_WIDTH, 1280), (MARGIN_TOP, 30)]);

            let carried = with_source_box(&defaults, sparse);

            assert_eq!(
                source_box_of(&carried),
                (
                    DesignSize {
                        width: 1280,
                        height: 600
                    },
                    ContentMargins {
                        top: 30,
                        right: 0,
                        bottom: 0,
                        left: 0
                    }
                )
            );
        }

        #[test]
        fn falls_back_to_browser_source_default() {
            let carried = with_source_box(&OverlayConfig::new(), OverlayConfig::new());

            assert_eq!(
                source_box_of(&carried),
                (DesignSize::BROWSER_SOURCE_DEFAULT, ContentMargins::NONE)
            );
        }

        #[test]
        fn clamps_out_of_bounds_box() {
            let sparse = config(&[
                (DESIGN_WIDTH, 99_999),
                (DESIGN_HEIGHT, 1),
                (MARGIN_TOP, 99),
                (MARGIN_LEFT, -5),
            ]);

            let carried = with_source_box(&OverlayConfig::new(), sparse);

            assert_eq!(
                [DESIGN_WIDTH, DESIGN_HEIGHT, MARGIN_TOP, MARGIN_LEFT]
                    .map(|key| carried.get(key).and_then(Variant::as_int)),
                [
                    Some(DESIGN_SIZE_MAX_PX),
                    Some(DESIGN_SIZE_MIN_PX),
                    Some(MARGIN_MAX_PERCENT),
                    Some(MARGIN_MIN_PERCENT)
                ]
            );
        }

        #[test]
        fn keeps_other_carried_values() {
            let mut sparse = config(&[(DESIGN_WIDTH, 1280)]);
            sparse.insert(HEADLINE.to_owned(), Variant::String("hello".into()));

            let carried = with_source_box(&OverlayConfig::new(), sparse);

            assert_eq!(
                carried.get(HEADLINE),
                Some(&Variant::String("hello".into()))
            );
        }

        #[test]
        fn box_survives_new_look_key_filter() {
            let sparse = config(&[(DESIGN_WIDTH, 1280), (MARGIN_BOTTOM, 20)]);
            let carried = with_source_box(&OverlayConfig::new(), sparse);

            let landed = carried_config(&ChatOverlayKind, &carried);

            assert_eq!(
                source_box_of(&landed),
                (
                    DesignSize {
                        width: 1280,
                        height: DesignSize::BROWSER_SOURCE_DEFAULT.height
                    },
                    ContentMargins {
                        top: 0,
                        right: 0,
                        bottom: 20,
                        left: 0
                    }
                )
            );
        }
    }
}
