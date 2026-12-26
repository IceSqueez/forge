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
