use forge_components::Density;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::focus_inside_modal;
use forge_components::spacing;
use forge_components::{
    ActivePresentation, FONT_XS, FONT_XXS, ForgePalette, Icon, InputEvent, TextInput, icon, modal,
    overlay, pad_tile, primary_button, scaled, secondary_button, tr,
};
use forge_storage::OverlayId;
use gpui::Rems;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, Pixels, SharedString, Subscription,
    Window, div, prelude::*, px,
};

use forge_components::grow_cell;

const MODAL_W: Rems = design_rems(520.0);
const BODY_PAD_H: Pixels = px(18.0);

const TILE_GAP: Pixels = px(8.0);
const TILES_PER_ROW: usize = 3;
const LOCKED_GAP: Pixels = px(8.0);
const LOCKED_GLYPH: Rems = design_rems(15.0);
const FOOTER_GAP: Pixels = px(8.0);

pub(crate) struct OverlayTypeChoice {
    pub(crate) kind_id: String,
    pub(crate) label: String,
    pub(crate) summary: String,
    pub(crate) icon: Icon,
}

pub(crate) struct OverlayFormLaunch {
    pub(crate) target: Option<OverlayId>,
    pub(crate) display_name: String,
    pub(crate) kind_id: String,
    pub(crate) types: Vec<OverlayTypeChoice>,
}

pub(crate) enum OverlayFormEvent {
    Submit {
        target: Option<OverlayId>,
        display_name: String,
        kind_id: String,
    },
    Cancel,
}

pub(crate) struct OverlayFormModal {
    target: Option<OverlayId>,
    name: Entity<TextInput>,
    types: Vec<OverlayTypeChoice>,
    kind_id: String,
    focus_pending: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<OverlayFormEvent> for OverlayFormModal {}

impl OverlayFormModal {
    pub(crate) fn new(launch: OverlayFormLaunch, cx: &mut Context<Self>) -> Self {
        let OverlayFormLaunch {
            target,
            display_name,
            kind_id,
            types,
        } = launch;

        let name = cx.new(|cx| {
            let mut input =
                TextInput::new(tr!("overlays_form_name_placeholder"), cx).with_font_size(FONT_XS);
            input.set_content(display_name, cx);
            input
        });
        let subs = vec![cx.subscribe(&name, Self::on_name_event)];

        Self {
            target,
            name,
            types,
            kind_id,
            focus_pending: true,
            _subs: subs,
        }
    }

    fn on_name_event(
        &mut self,
        _field: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Cancelled => self.cancel(cx),
            InputEvent::Submitted(_) => self.submit(cx),
            InputEvent::Changed(_) => cx.notify(),
            InputEvent::Blurred(_) => {}
        }
    }

    fn is_rename(&self) -> bool {
        self.target.is_some()
    }

    fn entered_name(&self, cx: &Context<Self>) -> String {
        self.name.read(cx).content().trim().to_owned()
    }

    fn can_submit(&self, cx: &Context<Self>) -> bool {
        !self.entered_name(cx).is_empty() && !self.kind_id.is_empty()
    }

    fn pick_type(&mut self, kind_id: String, cx: &mut Context<Self>) {
        self.kind_id = kind_id;
        cx.notify();
    }

    pub(super) fn submit(&mut self, cx: &mut Context<Self>) {
        if !self.can_submit(cx) {
            return;
        }
        cx.emit(OverlayFormEvent::Submit {
            target: self.target.clone(),
            display_name: self.entered_name(cx),
            kind_id: self.kind_id.clone(),
        });
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(OverlayFormEvent::Cancel);
    }

    fn render_name(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .mb(spacing(Spacing::Md, density))
            .child(caption(tr!("overlays_form_name_label"), palette, cx))
            .child(div().w_full().child(self.name.clone()))
            .into_any_element()
    }

    fn render_type_picker(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let mut grid = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(scaled(TILE_GAP, density));
        for chunk in self.types.chunks(TILES_PER_ROW) {
            let mut row = div()
                .w_full()
                .flex()
                .items_stretch()
                .gap(scaled(TILE_GAP, density));
            for choice in chunk {
                let selected = choice.kind_id == self.kind_id;
                let pick = choice.kind_id.clone();
                let tile =
                    pad_tile(
                        SharedString::from(format!("overlay-type-{}", choice.kind_id)),
                        icon(choice.icon, LOCKED_GLYPH, palette.brand),
                        div().child(choice.label.clone()),
                        palette,
                    )
                    .sublabel(
                        div()
                            .font_family(cx.body_family())
                            .text_size(FONT_XXS)
                            .text_color(palette.text_faint)
                            .child(choice.summary.clone()),
                    )
                    .selected(selected)
                    .accent(palette.brand)
                    .hover_border(palette.brand)
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.pick_type(pick.clone(), cx),
                    ));
                row = row.child(grow_cell(tile, 1.0));
            }
            for _ in chunk.len()..TILES_PER_ROW {
                row = row.child(grow_cell(div(), 1.0));
            }
            grid = grid.child(row);
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .child(caption(tr!("overlays_form_type_label"), palette, cx))
            .child(grid)
            .into_any_element()
    }

    fn render_locked_type(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        let chosen = self
            .types
            .iter()
            .find(|choice| choice.kind_id == self.kind_id);
        let (glyph, label) = match chosen {
            Some(choice) => (choice.icon, choice.label.clone()),
            None => (Icon::AlertTriangle, tr!("overlays_type_unavailable")),
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .child(caption(tr!("overlays_form_type_label"), palette, cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(scaled(LOCKED_GAP, density))
                    .child(icon(glyph, LOCKED_GLYPH, palette.text_muted))
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(FONT_XS)
                            .text_color(palette.text_muted)
                            .child(label),
                    ),
            )
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_faint)
                    .child(tr!("overlays_form_type_locked")),
            )
            .into_any_element()
    }

    fn render_footer(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let confirm = if self.is_rename() {
            tr!("overlays_form_save")
        } else {
            tr!("overlays_form_create")
        };

        div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(scaled(FOOTER_GAP, density))
            .child(secondary_button(tr!("common_cancel"), palette).on_click(
                "overlay-form-cancel",
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            ))
            .child(
                primary_button(confirm, palette)
                    .disabled(!self.can_submit(cx))
                    .on_click(
                        "overlay-form-submit",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.submit(cx)),
                    ),
            )
            .into_any_element()
    }
}

fn caption(label: String, palette: &ForgePalette, cx: &App) -> impl IntoElement {
    div()
        .font_family(cx.mono_family())
        .text_size(FONT_XXS)
        .text_color(palette.text_muted)
        .child(SharedString::from(label.to_uppercase()))
}

impl Render for OverlayFormModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let palette = cx.palette();
        if self.focus_pending {
            self.focus_pending = false;
            focus_inside_modal(window, cx, |window, cx| {
                self.name.update(cx, |input, cx| input.focus(window, cx))
            });
        }

        let type_section = if self.is_rename() {
            self.render_locked_type(&palette, density, cx)
        } else {
            self.render_type_picker(&palette, cx)
        };

        let body = div()
            .w_full()
            .py(spacing(Spacing::Md, density))
            .px(scaled(BODY_PAD_H, density))
            .flex()
            .flex_col()
            .child(self.render_name(&palette, density, cx))
            .child(type_section);

        let (title, subtitle) = if self.is_rename() {
            (
                tr!("overlays_form_title_rename"),
                tr!("overlays_form_subtitle_rename"),
            )
        } else {
            (
                tr!("overlays_form_title_create"),
                tr!("overlays_form_subtitle_create"),
            )
        };

        let card = modal(title, body, &palette)
            .header_icon(Icon::Browser, palette.brand)
            .subtitle(subtitle)
            .width(MODAL_W)
            .flush_body()
            .footer(self.render_footer(&palette, cx))
            .on_close(
                "overlay-form-close",
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            );

        let view = cx.entity();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                overlay(card, &palette).on_dismiss("overlay-form-scrim", move |_window, cx| {
                    view.update(cx, |this, cx| this.cancel(cx));
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_components::Presentation;
    use forge_components::{Density, ThemeId};

    const NAME: &str = "Stream alert";
    const KIND: &str = "overlay.alert";

    struct Submits {
        count: usize,
        _sub: Subscription,
    }

    fn launch() -> OverlayFormLaunch {
        OverlayFormLaunch {
            target: None,
            display_name: NAME.to_owned(),
            kind_id: KIND.to_owned(),
            types: Vec::new(),
        }
    }

    fn submits_after(cx: &mut gpui::TestAppContext, event: InputEvent) -> usize {
        cx.update(|cx| {
            cx.set_global(Presentation::new(ThemeId::ForgeDefault, Density::Cozy));
        });
        let modal = cx.update(|cx| cx.new(|cx| OverlayFormModal::new(launch(), cx)));
        let submits = cx.update(|cx| {
            cx.new(|cx| Submits {
                count: 0,
                _sub: cx.subscribe(&modal, |this: &mut Submits, _modal, event, _cx| {
                    if matches!(event, OverlayFormEvent::Submit { .. }) {
                        this.count += 1;
                    }
                }),
            })
        });
        let field = cx.update(|cx| modal.read(cx).name.clone());

        cx.update(|cx| field.update(cx, |_, cx| cx.emit(event)));
        cx.run_until_parked();

        cx.update(|cx| submits.read(cx).count)
    }

    mod fill_form {
        use super::*;

        #[gpui::test]
        fn submits_once_on_enter(cx: &mut gpui::TestAppContext) {
            assert_eq!(submits_after(cx, InputEvent::Submitted(NAME.into())), 1);
        }

        #[gpui::test]
        fn ignores_field_losing_focus(cx: &mut gpui::TestAppContext) {
            assert_eq!(submits_after(cx, InputEvent::Blurred(NAME.into())), 0);
        }

        #[gpui::test]
        fn ignores_typed_change(cx: &mut gpui::TestAppContext) {
            assert_eq!(submits_after(cx, InputEvent::Changed(NAME.into())), 0);
        }
    }
}
