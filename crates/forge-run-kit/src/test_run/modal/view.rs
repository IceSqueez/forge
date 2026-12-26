use super::row_look::{FAIL_TINT_ALPHA, TestRowLook};
use super::{RowStatus, TestRunModal, TestRunNote, TestRunPhase, TestRunRow};
use forge_components::design_rems;
use forge_components::{
    ActivePresentation, BORDER_THIN, ConfirmTone, Density, FONT_SM, FONT_XS, FONT_XXS,
    KeyActivated, MenuItem, Radius, Spacing, confirm_modal, context_menu, ghost_button_with_icon,
    menu_header, menu_item, modal, primary_button, radius, scaled, spacing,
};
use forge_components::{ForgePalette, Icon, drive_overlay_focus, icon, overlay, tr};
use gpui::Rems;
use gpui::{
    AnyElement, ClickEvent, Context, Pixels, Point, SharedString, Window, div, prelude::*, px,
};
use gpui::{App, Rgba, relative};

const MODAL_W: Rems = design_rems(560.0);
const PROGRESS_H: Rems = design_rems(4.0);
const MARK: Rems = design_rems(20.0);
const ROW_PAD_V: Pixels = px(8.0);
const ROW_PAD_H: Pixels = px(11.0);
const ROW_GLYPH: Rems = design_rems(13.0);
const BANNER_ICON: Rems = design_rems(15.0);
const EMPTY_PAD: Pixels = px(20.0);
const SELECT_PAD_V: Pixels = px(5.0);

impl TestRunModal {
    fn render_trigger_selector(
        &self,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let label: SharedString = self
            .selected_trigger
            .and_then(|i| self.triggers.get(i))
            .map(|choice| choice.kind_label.clone())
            .unwrap_or_else(|| tr!("action_editor_test_run_subtitle_none").into());
        let hover = palette.surface_overlay;

        div()
            .id("actions-test-trigger-select")
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .py(scaled(SELECT_PAD_V, density))
            .px(spacing(Spacing::Sm, density))
            .rounded(radius(Radius::Md))
            .bg(palette.shell)
            .border(BORDER_THIN)
            .border_color(palette.border_regular)
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .child(icon(Icon::Bolt, ROW_GLYPH, palette.brand))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_primary)
                    .child(label),
            )
            .child(icon(Icon::ChevronDown, ROW_GLYPH, palette.text_faint))
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, ev: &ClickEvent, _, cx| {
                this.toggle_trigger_menu(ev.position(), cx)
            }))
            .into_any_element()
    }

    fn render_trigger_menu(
        &self,
        pos: Point<Pixels>,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = cx.entity();
        let mut items: Vec<MenuItem> =
            vec![menu_header(tr!("action_editor_test_run_trigger_pick"))];
        for (i, choice) in self.triggers.iter().enumerate() {
            let mut entry = menu_item(
                SharedString::from(format!("actions-test-trigger-{i}")),
                format!("{} · {}", choice.name, choice.kind_label),
                cx.listener(move |this, _: &ClickEvent, _, cx| this.pick_test_trigger(i, cx)),
            )
            .icon(Icon::Bolt);
            if self.selected_trigger == Some(i) {
                entry = entry.color(palette.brand);
            }
            items.push(entry.into());
        }

        context_menu(pos, palette)
            .items(items)
            .dismiss_on_escape(&self.menu_focus)
            .on_dismiss(move |_window, cx| {
                view.update(cx, |this, cx| this.close_trigger_menu(cx));
            })
            .into_any_element()
    }

    fn render_test_run_body(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let progress_color = match self.phase {
            TestRunPhase::Halted { .. } => palette.danger,
            TestRunPhase::Done { errors } if errors > 0 => palette.warning,
            TestRunPhase::Done { .. } => palette.success,
            TestRunPhase::NotStarted | TestRunPhase::Stopped => palette.text_faint,
            _ => palette.brand,
        };
        let progress = div()
            .w_full()
            .h(PROGRESS_H)
            .rounded(radius(Radius::Sm))
            .bg(palette.shell)
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(relative(self.progress_fraction()))
                    .bg(progress_color),
            );

        let rows: AnyElement = if self.rows.is_empty() {
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .p(scaled(EMPTY_PAD, density))
                .font_family(cx.body_family())
                .text_size(FONT_SM)
                .text_color(palette.text_muted)
                .child(tr!("action_editor_test_run_empty"))
                .into_any_element()
        } else {
            let mut col = div().flex().flex_col().gap(spacing(Spacing::Xs, density));
            for row in &self.rows {
                col = col.child(self.render_test_run_row(row, palette, density, cx));
            }
            col.into_any_element()
        };

        let mut body = div().flex().flex_col().gap(spacing(Spacing::Sm, density));
        if self.triggers.len() > 1 {
            body = body.child(self.render_trigger_selector(palette, cx));
        }
        body = body.child(progress).child(rows);
        if let Some(note) = &self.note {
            let text = match note {
                TestRunNote::NoSchema => tr!("action_editor_test_run_note_no_schema"),
                TestRunNote::NoTriggers => tr!("action_editor_test_run_note_no_triggers"),
            };
            body = body.child(
                div()
                    .w_full()
                    .font_family(cx.body_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_muted)
                    .child(text),
            );
        }
        if let Some(banner) = self.render_test_run_banner(palette, density, cx) {
            body = body.child(banner);
        }
        body.into_any_element()
    }

    fn render_test_run_row(
        &self,
        row: &TestRunRow,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let look = TestRowLook::of(row, palette);

        let mark = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .size(MARK)
            .rounded(radius(Radius::Pill))
            .bg(look.mark_bg)
            .child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(look.mark_fg)
                    .child(look.mark_glyph),
            );

        div()
            .w_full()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .py(scaled(ROW_PAD_V, density))
            .px(scaled(ROW_PAD_H, density))
            .rounded(radius(Radius::Md))
            .bg(look.row_bg)
            .border(BORDER_THIN)
            .border_color(look.border)
            .opacity(look.opacity)
            .child(mark)
            .child(icon(row.icon, ROW_GLYPH, row.color))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_primary)
                    .child(row.name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(look.label_color)
                    .child(look.label),
            )
            .into_any_element()
    }

    fn render_test_run_banner(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> Option<AnyElement> {
        match &self.phase {
            TestRunPhase::Halted { step } => {
                let row = self.rows.get(*step);
                let name = row
                    .map(|r| r.name.clone())
                    .unwrap_or_else(|| SharedString::from(""));
                let message = row
                    .and_then(|r| match &r.status {
                        RowStatus::Failed { message, .. } => Some(message.clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| tr!("action_editor_test_run_default_error").into());
                Some(Self::test_run_banner(
                    Icon::CircleX,
                    palette.danger,
                    tr!(
                        "action_editor_test_run_failed_banner",
                        step = step.saturating_add(1),
                        name = name.as_ref()
                    ),
                    Some(message),
                    palette,
                    density,
                    cx,
                ))
            }
            TestRunPhase::Done { errors } if *errors > 0 => Some(Self::test_run_banner(
                Icon::AlertTriangle,
                palette.warning,
                tr!(
                    "action_editor_test_run_completed",
                    count = i64::try_from(self.rows.len()).unwrap_or(i64::MAX),
                    errors = i64::try_from(*errors).unwrap_or(i64::MAX)
                ),
                None,
                palette,
                density,
                cx,
            )),
            TestRunPhase::Done { .. } if !self.rows.is_empty() => Some(Self::test_run_banner(
                Icon::CircleCheck,
                palette.success,
                tr!(
                    "action_editor_test_run_completed",
                    count = i64::try_from(self.rows.len()).unwrap_or(i64::MAX),
                    errors = 0
                ),
                None,
                palette,
                density,
                cx,
            )),
            TestRunPhase::NotStarted => Some(Self::test_run_banner(
                Icon::InfoCircle,
                palette.text_muted,
                tr!("action_editor_test_run_notstarted"),
                None,
                palette,
                density,
                cx,
            )),
            _ => None,
        }
    }

    fn test_run_banner(
        glyph: Icon,
        tint: Rgba,
        title: String,
        message: Option<SharedString>,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let heading = div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density))
            .child(icon(glyph, BANNER_ICON, tint))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(tint)
                    .child(title),
            );

        let mut banner = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xxs, density))
            .py(spacing(Spacing::Sm, density))
            .px(spacing(Spacing::Sm, density))
            .rounded(radius(Radius::Md))
            .bg(Rgba {
                a: FAIL_TINT_ALPHA,
                ..tint
            })
            .border(BORDER_THIN)
            .border_color(tint)
            .child(heading);
        if let Some(message) = message {
            banner = banner.child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_secondary)
                    .child(message),
            );
        }
        banner.into_any_element()
    }

    fn render_test_run_footer(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let status = match self.phase {
            TestRunPhase::Halted { .. } => tr!("action_editor_test_run_foot_halted"),
            TestRunPhase::Done { .. } => tr!("action_editor_test_run_foot_finished"),
            TestRunPhase::NotStarted => tr!("action_editor_test_run_foot_notstarted"),
            TestRunPhase::Stopped => tr!("action_editor_test_run_foot_stopped"),
            _ => tr!("action_editor_test_run_foot_simulating"),
        };

        let mut actions = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xs, density));
        if self.phase.is_terminal() {
            actions = actions.child(
                ghost_button_with_icon(Icon::Refresh, tr!("action_editor_test_run_again"), palette)
                    .on_click(
                        "actions-test-run-again",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.run_test_again(cx)),
                    ),
            );
        }
        actions = actions.child(
            primary_button(tr!("action_editor_test_run_close"), palette).on_click(
                "actions-test-run-close",
                cx.listener(|this, _: &ClickEvent, _, cx| this.request_close(cx)),
            ),
        );

        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_muted)
                    .child(status),
            )
            .child(actions)
            .into_any_element()
    }
}

impl Render for TestRunModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drive_overlay_focus(
            self.trigger_menu.is_some(),
            &self.menu_focus,
            &mut self.menu_focus_restore,
            window,
            cx,
        );
        let palette = cx.palette();
        let palette = &palette;
        let halted = matches!(self.phase, TestRunPhase::Halted { .. });
        let header_tint = if halted {
            palette.danger
        } else {
            palette.success
        };

        let subtitle = match self.selected_trigger.and_then(|i| self.triggers.get(i)) {
            Some(choice) => tr!(
                "action_editor_test_run_subtitle_trigger",
                name = choice.kind_label.as_ref()
            ),
            None => tr!("action_editor_test_run_subtitle_none"),
        };

        let body = self.render_test_run_body(palette, cx);
        let footer = self.render_test_run_footer(palette, cx);

        let card = modal(
            tr!(
                "action_editor_test_run_title",
                name = self.action_name.as_ref()
            ),
            body,
            palette,
        )
        .width(MODAL_W)
        .header_icon(Icon::PlayerPlay, header_tint)
        .subtitle(subtitle)
        .footer(footer)
        .on_close(
            "actions-test-run-close-x",
            cx.listener(|this, _: &ClickEvent, _, cx| this.request_close(cx)),
        );

        let view = cx.entity();
        let card_overlay =
            overlay(card, palette).on_dismiss("actions-test-run-scrim", move |_window, cx| {
                view.update(cx, |this, cx| this.request_close(cx));
            });

        let menu = self
            .trigger_menu
            .map(|pos| self.render_trigger_menu(pos, palette, cx));
        let close_prompt = self
            .close_prompt
            .then(|| self.render_close_prompt(palette, cx));

        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(card_overlay)
            .children(menu)
            .children(close_prompt)
    }
}

impl TestRunModal {
    fn render_close_prompt(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let card = confirm_modal(
            tr!("action_editor_test_run_busy_title"),
            tr!("action_editor_test_run_busy_body"),
            ConfirmTone::Destructive,
            palette,
        )
        .item_name(self.action_name.clone())
        .esc_hint(tr!("action_editor_test_run_busy_esc_hint"))
        .on_cancel(
            "actions-test-run-keep",
            tr!("action_editor_test_run_busy_keep"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.keep_running(cx)),
        )
        .on_confirm(
            "actions-test-run-stop",
            tr!("action_editor_test_run_busy_stop"),
            cx.listener(|this, _: &ClickEvent, _, cx| this.stop_test(cx)),
        );

        let view = cx.entity();
        overlay(card, palette)
            .on_dismiss("actions-test-run-busy-scrim", move |_window, cx| {
                view.update(cx, |this, cx| this.return_to_test_run(cx));
            })
            .into_any_element()
    }
}
