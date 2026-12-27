use forge_components::{
    ActivePresentation, BreadcrumbCrumb, ConfirmTone, Density, FONT_META, FONT_SM, FONT_XS,
    FONT_XXS, ForgePalette, Icon, KeyActivated, Spacing, confirm_modal, design_rems,
    destructive_button_with_icon, ghost_button_with_icon, grow_cell, icon, overlay, radio_row,
    scaled, spacing, tr,
};
use forge_integration_presence::{identity_of, tint_color};
use forge_platform_core::{SecretReveal, SetupField, SetupTarget, SetupTargetTexts, TileMark};
use forge_ui_base::{NavRequested, Screen, user_text_string};
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, Focusable, Rems, Rgba, SharedString, Window,
    div, prelude::*, px,
};

use super::form::{
    ActionButton, BOX_PAD_H, COMPACT_STRIP, DETAIL_JOINER, FIELD_BLOCK_GAP, ROOMY_STRIP, box_frame,
    button_row, field_label, idle_strip, input_box, label_note, mono_box_text, submit_button,
    test_button,
};
use super::page::{Hero, HeroMark, SetupChrome};
use super::{FieldInput, SetupMode, SetupPage};

const EYE_GLYPH: Rems = design_rems(13.0);
const LINK_GLYPH: Rems = design_rems(11.0);
const FOOTER_HINT_SIZE: Rems = FONT_META;
const TEXT_CELL_GROW: f32 = 16.0;
const NUMBER_CELL_GROW: f32 = 10.0;

impl SetupPage {
    pub(super) fn target_texts(&self) -> Option<&SetupTargetTexts> {
        self.declaration
            .target_choice
            .as_ref()
            .and_then(|choice| choice.texts.as_ref())
    }

    fn forget_action_text(&self) -> String {
        self.declaration.forget_texts.as_ref().map_or_else(
            || tr!("integration_setup_forget"),
            |texts| user_text_string(&texts.action),
        )
    }

    fn element_id(&self, part: &str) -> ElementId {
        ElementId::Name(format!("{}-setup-{part}", self.launch.integration).into())
    }

    fn hero(&self, palette: &ForgePalette) -> (Hero, Rgba) {
        let (mark, tint, accent) = match identity_of(&self.launch.integration) {
            Some(identity) => (
                if identity.tile_mark == TileMark::Monogram {
                    HeroMark::Letter(identity.monogram)
                } else {
                    HeroMark::Glyph(Icon::from_name(identity.icon))
                },
                tint_color(identity.hero_tint, palette),
                tint_color(identity.accent, palette),
            ),
            None => (
                HeroMark::Glyph(Icon::Plug),
                palette.text_muted,
                palette.text_muted,
            ),
        };
        let presence_only_stored = self.inputs.iter().any(|field| {
            field
                .secret
                .is_some_and(|secret| secret.reveal == SecretReveal::PresenceOnly)
                && self.stored_secrets.contains(&field.key)
        });
        let subtitle = if presence_only_stored {
            tr!("integration_setup_secret_saved_subtitle")
        } else {
            self.declaration
                .subtitle
                .as_ref()
                .map(user_text_string)
                .unwrap_or_default()
        };
        (
            Hero {
                mark,
                tint,
                title: self.service_name.clone(),
                subtitle,
            },
            accent,
        )
    }

    fn crumbs(&self, cx: &mut Context<Self>) -> Vec<BreadcrumbCrumb> {
        let hub = BreadcrumbCrumb::link(
            tr!("integrations_breadcrumb"),
            self.element_id("crumb-hub"),
            cx.listener(|_, _: &ClickEvent, _, cx| {
                cx.emit(NavRequested(Screen::Integrations(None)));
            }),
        );
        match self.launch.mode {
            SetupMode::Connect => vec![hub, BreadcrumbCrumb::leaf(self.service_name.clone())],
            SetupMode::Settings => vec![
                hub,
                BreadcrumbCrumb::link(
                    self.service_name.clone(),
                    self.element_id("crumb-detail"),
                    cx.listener(|this, _: &ClickEvent, _, cx| this.on_close(cx)),
                ),
                BreadcrumbCrumb::leaf(tr!("integration_setup_settings_crumb")),
            ],
        }
    }

    fn field_block(
        &self,
        declared: &SetupField,
        field: &FieldInput,
        window: &Window,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let mut trailing = Vec::new();
        let note = declared
            .field
            .hint
            .as_ref()
            .map(user_text_string)
            .or_else(|| {
                declared
                    .secret
                    .map(|_| tr!("integration_setup_secret_note"))
            });
        if let Some(note) = note {
            trailing.push(label_note(note, palette, cx));
        }
        if let Some(link) = &declared.link {
            let key = field.key.clone();
            trailing.push(
                div()
                    .id(self.element_id(&format!("{}-link", field.key)))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Xxs, density))
                    .cursor_pointer()
                    .key_activated(palette.text_primary)
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.on_open_link(&key, cx)),
                    )
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(FONT_META)
                            .text_color(palette.brand)
                            .child(user_text_string(&link.label)),
                    )
                    .child(icon(Icon::ExternalLink, LINK_GLYPH, palette.brand))
                    .into_any_element(),
            );
        }

        let focused = field.input.focus_handle(cx).is_focused(window);
        let invalid = self.rejected_field() == Some(field.key.as_str());
        let mut value = input_box(focused, invalid, palette, density)
            .gap(scaled(BOX_PAD_H, density))
            .child(div().flex_1().min_w(px(0.0)).child(field.input.clone()));
        if field.secret.is_some() {
            let key = field.key.clone();
            let eye = if field.revealed {
                Icon::EyeOff
            } else {
                Icon::Eye
            };
            value = value.child(
                div()
                    .id(self.element_id(&format!("{}-eye", field.key)))
                    .flex_none()
                    .cursor_pointer()
                    .key_activated(palette.text_primary)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.on_toggle_reveal(&key, cx)
                    }))
                    .child(icon(eye, EYE_GLYPH, palette.text_faint)),
            );
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .child(field_label(
                user_text_string(&declared.field.label),
                trailing,
                palette,
                density,
                cx,
            ))
            .child(value)
            .into_any_element()
    }

    fn field_rows(
        &self,
        window: &Window,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let density = cx.density();
        let fields: Vec<(SetupField, usize)> = self
            .declaration
            .fields
            .iter()
            .cloned()
            .zip(0..self.inputs.len())
            .collect();
        let mut rows = Vec::new();
        let mut run: Vec<AnyElement> = Vec::new();
        let close_run = |run: &mut Vec<AnyElement>, rows: &mut Vec<AnyElement>| {
            if run.is_empty() {
                return;
            }
            rows.push(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(spacing(Spacing::Sm, density))
                    .mb(scaled(FIELD_BLOCK_GAP, density))
                    .children(std::mem::take(run))
                    .into_any_element(),
            );
        };
        for (declared, index) in fields {
            let Some(field) = self.inputs.get(index) else {
                continue;
            };
            let block = self.field_block(&declared, field, window, palette, cx);
            let plain = declared.secret.is_none() && declared.link.is_none();
            if plain {
                let grow = match declared.field.kind {
                    forge_platform_core::QuickActionFieldKind::Int { .. } => NUMBER_CELL_GROW,
                    _ => TEXT_CELL_GROW,
                };
                run.push(grow_cell(block, grow).into_any_element());
            } else {
                close_run(&mut run, &mut rows);
                rows.push(
                    div()
                        .w_full()
                        .mb(scaled(FIELD_BLOCK_GAP, density))
                        .child(block)
                        .into_any_element(),
                );
            }
        }
        close_run(&mut run, &mut rows);
        rows
    }

    fn fact_rows(&self, palette: &ForgePalette, density: Density, cx: &App) -> Vec<AnyElement> {
        self.declaration
            .facts
            .iter()
            .map(|fact| {
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .mb(scaled(FIELD_BLOCK_GAP, density))
                    .child(field_label(
                        user_text_string(&fact.label),
                        Vec::new(),
                        palette,
                        density,
                        cx,
                    ))
                    .child(
                        box_frame(palette, density)
                            .border_color(palette.border_input)
                            .child(mono_box_text(user_text_string(&fact.value), palette, cx)),
                    )
                    .into_any_element()
            })
            .collect()
    }

    fn target_block(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.declaration.target_choice.as_ref()?;
        let density = cx.density();
        let texts = self.target_texts();
        let mut block = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .mb(scaled(FIELD_BLOCK_GAP, density));
        if let Some(texts) = texts {
            block = block.child(field_label(
                user_text_string(&texts.label),
                Vec::new(),
                palette,
                density,
                cx,
            ));
        }
        if self.targets.offered.is_empty() {
            let hint = if self.is_testing() {
                Some(self.testing_text())
            } else {
                texts.map(|texts| user_text_string(&texts.hint))
            };
            return Some(
                block
                    .children(hint.map(|hint| body_text(hint, FONT_XS, palette.text_muted, cx)))
                    .into_any_element(),
            );
        }
        let shown = self.targets.shown().cloned();
        for target in &self.targets.offered {
            let id = target.id.clone();
            let row = radio_row(
                self.element_id(&format!("target-{}", target.id)),
                shown.as_ref() == Some(&target.id),
                palette.brand,
                target_content(target, palette, density, cx),
                palette,
            )
            .disabled(!self.is_idle())
            .on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| this.on_pick_target(id.clone(), cx)),
            );
            block = block.child(row);
        }
        Some(block.into_any_element())
    }

    fn status_strip(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> Option<AnyElement> {
        let hint = self.declaration.first_attempt_hint.as_ref();
        match &self.status {
            Some(status) => {
                let look = if hint.is_some() {
                    ROOMY_STRIP
                } else {
                    COMPACT_STRIP
                };
                Some(status.strip(
                    self.element_id("awaiting-pulse"),
                    look,
                    palette,
                    density,
                    cx,
                ))
            }
            None if self.launch.mode == SetupMode::Connect => {
                hint.map(|hint| idle_strip(user_text_string(hint), palette, density, cx))
            }
            None => None,
        }
    }

    fn buttons(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let mut buttons = Vec::new();
        if self.declaration.probes {
            let label = self.target_texts().map_or_else(
                || tr!("integration_setup_btn_test"),
                |texts| user_text_string(&texts.load.idle),
            );
            buttons.push(test_button(
                ActionButton {
                    id: self.element_id("test"),
                    glyph: Icon::PlugConnected,
                    label,
                    disabled: !self.can_test(cx),
                },
                palette,
                Self::on_test,
                cx,
            ));
        }
        let (glyph, label, disabled) = if self.is_committing() {
            (Icon::X, tr!("common_cancel"), false)
        } else {
            let (glyph, label) = match (self.target_texts(), self.launch.mode) {
                (Some(texts), _) if !self.targets.offered.is_empty() => {
                    (Icon::Check, user_text_string(&texts.confirm))
                }
                (_, SetupMode::Settings) => {
                    (Icon::Refresh, tr!("integration_setup_btn_save_reconnect"))
                }
                (_, SetupMode::Connect) => (Icon::Plug, tr!("integration_setup_btn_connect")),
            };
            (glyph, label, !self.can_commit(cx))
        };
        buttons.push(submit_button(
            ActionButton {
                id: self.element_id("submit"),
                glyph,
                label,
                disabled,
            },
            palette,
            Self::on_submit,
            cx,
        ));
        button_row(buttons, density)
    }

    fn footer(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let density = cx.density();
        let forgets = self.declaration.forgets && self.has_stored_secret();
        let disconnects = self.launch.mode == SetupMode::Settings && self.launch.offers_disconnect;
        if !forgets && !disconnects {
            return None;
        }
        let mut actions = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density));
        if forgets {
            actions = actions.child(
                ghost_button_with_icon(Icon::Trash, self.forget_action_text(), palette)
                    .density(density)
                    .ink(palette.danger)
                    .disabled(!self.is_idle())
                    .on_click(
                        self.element_id("forget"),
                        cx.listener(|this, _: &ClickEvent, _, cx| this.request_forget(cx)),
                    ),
            );
        }
        if disconnects {
            actions = actions.child(
                destructive_button_with_icon(
                    Icon::Logout,
                    tr!("widget_header_action_disconnect"),
                    palette,
                )
                .on_click(
                    self.element_id("disconnect"),
                    cx.listener(|this, _: &ClickEvent, _, cx| this.on_disconnect(cx)),
                ),
            );
        }
        let hint = disconnects.then(|| {
            tr!(
                "integration_setup_disconnect_hint",
                service = self.service_name.clone()
            )
        });
        Some(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(scaled(FIELD_BLOCK_GAP, density))
                .mt(scaled(FIELD_BLOCK_GAP, density))
                .child(div().flex_1().min_w(px(0.0)).children(
                    hint.map(|hint| body_text(hint, FOOTER_HINT_SIZE, palette.text_faint, cx)),
                ))
                .child(actions)
                .into_any_element(),
        )
    }

    fn forget_confirm(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.forget_pending {
            return None;
        }
        let texts = self.declaration.forget_texts.as_ref();
        let title = texts.map_or_else(
            || tr!("integration_setup_forget_title"),
            |texts| user_text_string(&texts.title),
        );
        let body = texts
            .map(|texts| &texts.body)
            .or_else(|| self.target_texts().map(|texts| &texts.forget_body))
            .map_or_else(
                || {
                    tr!(
                        "integration_setup_forget_body",
                        service = self.service_name.clone()
                    )
                },
                user_text_string,
            );
        let card = confirm_modal(title, body, ConfirmTone::Destructive, palette)
            .item_name(self.service_name.clone())
            .esc_hint(tr!("widget_confirm_esc_to_cancel"))
            .on_cancel(
                self.element_id("forget-cancel"),
                tr!("common_cancel"),
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel_forget(cx)),
            )
            .on_confirm(
                self.element_id("forget-confirm"),
                self.forget_action_text(),
                cx.listener(|this, _: &ClickEvent, _, cx| this.confirm_forget(cx)),
            );
        let view = cx.entity();
        Some(
            overlay(card, palette)
                .on_dismiss(self.element_id("forget-scrim"), move |_window, cx| {
                    view.update(cx, |this, cx| this.cancel_forget(cx));
                })
                .into_any_element(),
        )
    }
}

impl Render for SetupPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();

        let form = div()
            .w_full()
            .flex()
            .flex_col()
            .children(self.field_rows(window, &palette, cx))
            .children(self.fact_rows(&palette, density, cx))
            .children(self.target_block(&palette, cx))
            .children(self.live_rows(&palette, cx))
            .children(self.status_strip(&palette, density, cx))
            .child(self.buttons(&palette, cx))
            .children(self.footer(&palette, cx))
            .into_any_element();

        let (hero, accent) = self.hero(&palette);
        let chrome = SetupChrome {
            scroll_id: self.element_id("scroll"),
            crumbs: self.crumbs(cx),
            shows_not_connected: self.launch.mode == SetupMode::Connect,
            hero,
            guide: self.declaration.guide.clone().map(|guide| (guide, accent)),
            form,
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.base)
            .child(chrome.render(&palette, density, cx))
            .children(self.forget_confirm(&palette, cx))
    }
}

fn target_content(
    target: &SetupTarget,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> gpui::Div {
    let details: Vec<String> = target.details.iter().map(user_text_string).collect();
    div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(spacing(Spacing::Xxs, density))
        .child(body_text(
            user_text_string(&target.title),
            FONT_SM,
            palette.text_primary,
            cx,
        ))
        .children((!details.is_empty()).then(|| {
            div()
                .font_family(cx.mono_family())
                .text_size(FONT_XXS)
                .text_color(palette.text_muted)
                .child(SharedString::from(details.join(DETAIL_JOINER)))
        }))
}

fn body_text(text: String, size: Rems, color: Rgba, cx: &App) -> gpui::Div {
    div()
        .font_family(cx.body_family())
        .text_size(size)
        .text_color(color)
        .child(text)
}
