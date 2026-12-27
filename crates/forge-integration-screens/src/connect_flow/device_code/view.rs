use super::*;
use forge_components::design_rems;
use gpui::Rems;

const ICON_SMALL: Rems = design_rems(12.0);
const ICON_INLINE: Rems = design_rems(13.0);
const ICON_NOTICE: Rems = design_rems(16.0);
const SPINNER_SIZE: Rems = design_rems(11.0);
const PULSE_DOT: Rems = design_rems(8.0);
const BUTTON_RADIUS: Rems = design_rems(7.0);
const BODY_LINE_H: Rems = design_rems(20.0);
const PAGE_MAX_W: Rems = design_rems(640.0);
const STEP_BADGE: Rems = design_rems(24.0);
const COPY_GLYPH: Rems = design_rems(18.0);
const OPEN_TITLE_MB: Pixels = px(8.0);
const CARD_STACK_MB: Pixels = px(14.0);
const INTRO_TEXT_MB: Pixels = px(22.0);
const OPEN_BUTTON_PAD_V: Pixels = px(5.0);
const URL_BOX_PAD_V: Pixels = px(8.0);
const NOTICE_PAD_V: Pixels = px(11.0);
const CODE_BOX_PAD_V: Pixels = px(14.0);
const OPEN_BUTTON_PAD_H: Pixels = px(11.0);
const URL_BOX_PAD_H: Pixels = px(12.0);
const NOTICE_PAD_H: Pixels = px(14.0);
const CODE_BOX_PAD_H: Pixels = px(20.0);
const NOTICE_TEXT_GAP: Pixels = px(1.0);
const COPY_BUTTON_GAP: Pixels = px(3.0);
const ICON_LABEL_GAP: Pixels = px(5.0);
const URL_ROW_GAP: Pixels = px(8.0);
const CODE_GLYPH_GAP: Pixels = px(8.0);
const META_ROW_GAP: Pixels = px(14.0);
const STEP_CARD_GAP: Pixels = px(14.0);
const COPY_BUTTON_PAD: Pixels = px(14.0);
const USER_CODE_FONT: Rems = design_rems(28.0);

impl ConnectFlow {
    pub(in super::super) fn device_code_status(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let accent = super::super::sign_in_accent(self.platform, palette);
        let phase = self.device().map_or(DevicePhase::Starting, |d| d.phase);
        let (indicator, label, color): (AnyElement, String, Rgba) = match phase {
            DevicePhase::Starting | DevicePhase::Waiting => (
                spinner(Icon::Loader2, SPINNER_SIZE, accent).into_any_element(),
                tr!("oauth_status_authorizing"),
                accent,
            ),
            DevicePhase::Authorized => (
                status_dot(palette.success).into_any_element(),
                tr!("oauth_status_authorized"),
                palette.success,
            ),
            DevicePhase::Denied | DevicePhase::Failed => (
                status_dot(palette.danger).into_any_element(),
                tr!("common_status_not_connected"),
                palette.danger,
            ),
            DevicePhase::Expired => (
                status_dot(palette.text_faint).into_any_element(),
                tr!("common_status_not_connected"),
                palette.text_faint,
            ),
        };
        div()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .child(indicator)
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(color)
                    .child(label),
            )
            .into_any_element()
    }

    pub(in super::super) fn device_code_column(
        &self,
        accent: Rgba,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let phase = self.device().map_or(DevicePhase::Starting, |d| d.phase);
        let status_card = match phase {
            DevicePhase::Starting => self.progress_card(true, accent, palette, density, cx),
            DevicePhase::Waiting => self.progress_card(false, accent, palette, density, cx),
            DevicePhase::Authorized => self.done_card(palette, density, cx),
            DevicePhase::Expired => self.expired_card(palette, density, cx),
            DevicePhase::Denied => self.error_card(
                tr!("device_code_denied_title"),
                accent,
                palette,
                density,
                cx,
            ),
            DevicePhase::Failed => self.error_card(
                tr!("device_code_failed_title"),
                accent,
                palette,
                density,
                cx,
            ),
        };

        let has_code = self.device().is_some_and(|d| d.code.is_some());
        let mut column = div()
            .w_full()
            .max_w(PAGE_MAX_W)
            .flex()
            .flex_col()
            .child(self.device_code_explainer(palette, density, cx));
        if has_code {
            column = column
                .child(self.verification_url_card(accent, palette, cx))
                .child(self.user_code_card(accent, palette, cx));
        }
        column
            .child(status_card)
            .child(self.device_code_footer(palette, density, cx))
            .into_any_element()
    }

    fn device_code_explainer(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let prefix = tr!(
            "device_code_explainer_prefix",
            name = self.display_name.as_str()
        );
        let emphasis = tr!("device_code_explainer_emphasis");
        let suffix = tr!("device_code_explainer_suffix");
        let start = prefix.len();
        let end = start + emphasis.len();
        let full = format!("{prefix}{emphasis}{suffix}");
        let styled = StyledText::new(SharedString::from(full)).with_highlights(vec![(
            start..end,
            HighlightStyle::from(Hsla::from(palette.text_primary)),
        )]);
        div()
            .w_full()
            .font_family(cx.body_family())
            .text_size(FONT_XS)
            .text_color(palette.text_muted)
            .line_height(BODY_LINE_H)
            .mb(scaled(INTRO_TEXT_MB, density))
            .child(styled)
            .into_any_element()
    }

    fn verification_url_card(
        &self,
        accent: Rgba,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let url: SharedString = self.device().and_then(|d| d.code.as_ref()).map_or_else(
            || SharedString::from("-"),
            |c| SharedString::from(c.verification_uri.clone()),
        );
        let url_box = div()
            .flex_1()
            .min_w(px(0.0))
            .py(scaled(URL_BOX_PAD_V, density))
            .px(scaled(URL_BOX_PAD_H, density))
            .rounded(BUTTON_RADIUS)
            .border(BORDER_THIN)
            .border_color(palette.border_regular)
            .bg(palette.shell)
            .font_family(cx.mono_family())
            .text_size(FONT_XS)
            .text_color(palette.info)
            .child(url);
        let open_btn = div()
            .id("device-code-open")
            .flex_none()
            .flex()
            .items_center()
            .gap(scaled(ICON_LABEL_GAP, density))
            .py(scaled(OPEN_BUTTON_PAD_V, density))
            .px(scaled(OPEN_BUTTON_PAD_H, density))
            .rounded(radius(Radius::Sm))
            .border(BORDER_THIN)
            .border_color(palette.border_regular)
            .cursor_pointer()
            .hover(|s| s.border_color(palette.border_active))
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, _, _, cx| this.open_verification_url(cx)))
            .child(icon(Icon::ExternalLink, ICON_INLINE, accent))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(accent)
                    .child(tr!("device_code_open_btn")),
            );
        step_card(
            1,
            palette.surface_overlay,
            palette.text_primary,
            palette,
            density,
            cx,
        )
        .border_color(palette.border_regular)
        .mb(spacing(Spacing::Sm, density))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .child(
                    div()
                        .font_family(cx.body_family())
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(FONT_XS)
                        .text_color(palette.text_primary)
                        .mb(scaled(OPEN_TITLE_MB, density))
                        .child(tr!("device_code_open_title")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(scaled(URL_ROW_GAP, density))
                        .child(url_box)
                        .child(open_btn),
                ),
        )
        .into_any_element()
    }

    fn user_code_card(
        &self,
        accent: Rgba,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let code = self.device().and_then(|d| d.code.as_ref());
        let copied = self.device().is_some_and(|d| d.copied);

        let code_box = self.user_code_box(code, accent, palette, density, cx);
        let copy_btn = self.user_code_copy_button(copied, palette, density, cx);
        let meta_row = self.user_code_meta_row(code, accent, palette, density, cx);

        step_card(2, accent, palette.shell, palette, density, cx)
            .border_color(accent)
            .mb(scaled(CARD_STACK_MB, density))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(FONT_XS)
                            .text_color(palette.text_primary)
                            .mb(spacing(Spacing::Sm, density))
                            .child(tr!("device_code_enter_title")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(spacing(Spacing::Sm, density))
                            .child(code_box)
                            .child(copy_btn),
                    )
                    .child(meta_row),
            )
            .into_any_element()
    }

    fn user_code_box(
        &self,
        code: Option<&DeviceCodeData>,
        accent: Rgba,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> gpui::Div {
        let glyphs: Vec<AnyElement> = code
            .map(|c| c.user_code.chars().collect::<Vec<_>>())
            .unwrap_or_else(|| vec!['-'])
            .into_iter()
            .map(|ch| {
                div()
                    .font_family(cx.mono_family())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(USER_CODE_FONT)
                    .text_color(accent)
                    .child(ch.to_string())
                    .into_any_element()
            })
            .collect();
        div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .justify_center()
            .gap(scaled(CODE_GLYPH_GAP, density))
            .py(scaled(CODE_BOX_PAD_V, density))
            .px(scaled(CODE_BOX_PAD_H, density))
            .rounded(radius(Radius::Md))
            .border(BORDER_THIN)
            .border_color(accent)
            .bg(palette.shell)
            .children(glyphs)
    }

    fn user_code_copy_button(
        &self,
        copied: bool,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let copy_color = if copied {
            palette.success
        } else {
            palette.text_secondary
        };
        div()
            .id("device-code-copy")
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(scaled(COPY_BUTTON_GAP, density))
            .p(scaled(COPY_BUTTON_PAD, density))
            .rounded(radius(Radius::Md))
            .border(BORDER_THIN)
            .border_color(palette.border_regular)
            .cursor_pointer()
            .hover(|s| s.border_color(palette.border_active))
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, _, _, cx| this.on_copy_code(cx)))
            .child(icon(
                if copied { Icon::Check } else { Icon::Copy },
                COPY_GLYPH,
                copy_color,
            ))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_MICRO)
                    .text_color(copy_color)
                    .child(if copied {
                        tr!("device_code_copied")
                    } else {
                        tr!("device_code_copy")
                    }),
            )
    }

    fn user_code_meta_row(
        &self,
        code: Option<&DeviceCodeData>,
        accent: Rgba,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let remaining = code.map_or(Duration::ZERO, DeviceCodeData::remaining);
        let total = remaining.as_secs();
        let clock: SharedString = SharedString::from(format!("{}:{:02}", total / 60, total % 60));
        div()
            .flex()
            .items_center()
            .gap(scaled(META_ROW_GAP, density))
            .mt(spacing(Spacing::Sm, density))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(scaled(ICON_LABEL_GAP, density))
                    .child(icon(Icon::Clock, ICON_INLINE, palette.text_muted))
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(FONT_LABEL)
                            .text_color(palette.text_muted)
                            .child(tr!("device_code_expires_in")),
                    )
                    .child(
                        div()
                            .font_family(cx.mono_family())
                            .text_size(FONT_LABEL)
                            .text_color(palette.text_primary)
                            .child(clock),
                    ),
            )
            .child(
                div()
                    .text_size(FONT_LABEL)
                    .text_color(palette.text_faint)
                    .child("\u{00b7}"),
            )
            .child(
                div()
                    .id("device-code-new-code")
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Xxs, density))
                    .cursor_pointer()
                    .key_activated(palette.text_primary)
                    .on_click(cx.listener(|this, _, _, cx| this.begin_device_sign_in(cx)))
                    .child(icon(Icon::Refresh, ICON_SMALL, accent))
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .text_size(FONT_LABEL)
                            .text_color(accent)
                            .child(tr!("device_code_get_new_code")),
                    ),
            )
    }

    fn progress_card(
        &self,
        requesting: bool,
        accent: Rgba,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let name = self.display_name.clone();
        let headline = if requesting {
            tr!("device_code_requesting", name = name.as_str())
        } else {
            tr!("device_code_waiting", name = name.as_str())
        };
        let subline = self
            .device()
            .and_then(|device| device.code.as_ref())
            .filter(|_| !requesting)
            .map(|code| {
                let interval = code.poll_interval.as_secs().to_string();
                let scopes = code.scopes_preview();
                tr!(
                    "device_code_polling_subline",
                    interval = interval.as_str(),
                    scopes = scopes.as_str()
                )
            });
        let pulse = pulse_dot("device-code-pulse", accent, PULSE_DOT);
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .py(scaled(NOTICE_PAD_V, density))
            .px(scaled(NOTICE_PAD_H, density))
            .rounded(radius(Radius::Md))
            .border(BORDER_THIN)
            .border_color(palette.border_regular)
            .bg(palette.elevated)
            .mb(scaled(CARD_STACK_MB, density))
            .child(pulse)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(scaled(NOTICE_TEXT_GAP, density))
                    .child(
                        div()
                            .font_family(cx.body_family())
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(FONT_XS)
                            .text_color(palette.text_primary)
                            .child(headline),
                    )
                    .children(subline.map(|subline| {
                        div()
                            .font_family(cx.mono_family())
                            .text_size(FONT_XXS)
                            .text_color(palette.text_faint)
                            .child(subline)
                    })),
            )
            .into_any_element()
    }

    fn done_card(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .py(scaled(NOTICE_PAD_V, density))
            .px(scaled(NOTICE_PAD_H, density))
            .rounded(radius(Radius::Md))
            .border(BORDER_THIN)
            .border_color(palette.success)
            .bg(palette.elevated)
            .mb(scaled(CARD_STACK_MB, density))
            .child(icon(Icon::CircleCheckFilled, ICON_NOTICE, palette.success))
            .child(
                div()
                    .font_family(cx.body_family())
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(FONT_XS)
                    .text_color(palette.text_primary)
                    .child(tr!("oauth_done_authorized")),
            )
            .into_any_element()
    }

    fn expired_card(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Sm, density))
            .py(spacing(Spacing::Sm, density))
            .px(spacing(Spacing::Md, density))
            .rounded(radius(Radius::Md))
            .border(BORDER_THIN)
            .border_color(palette.warning)
            .bg(palette.elevated)
            .mb(scaled(CARD_STACK_MB, density))
            .child(icon(Icon::Clock, ICON_NOTICE, palette.warning))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .font_family(cx.body_family())
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(FONT_XS)
                    .text_color(palette.text_primary)
                    .child(tr!("device_code_expired_title")),
            )
            .into_any_element()
    }

    fn error_card(
        &self,
        title: String,
        accent: Rgba,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let detail = self
            .device()
            .and_then(|d| d.error.clone())
            .unwrap_or_default();
        let retry = div()
            .id("device-code-retry")
            .flex_none()
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .py(spacing(Spacing::Xs, density))
            .px(spacing(Spacing::Md, density))
            .rounded(radius(Radius::Sm))
            .bg(accent)
            .cursor_pointer()
            .hover(|s| s.bg(with_alpha(accent, CTA_HOVER_ALPHA)))
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, _, _, cx| this.begin_device_sign_in(cx)))
            .child(icon(Icon::Refresh, ICON_SMALL, palette.shell))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.shell)
                    .child(tr!("oauth_btn_retry")),
            );
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Sm, density))
            .py(spacing(Spacing::Sm, density))
            .px(spacing(Spacing::Md, density))
            .rounded(radius(Radius::Md))
            .border(BORDER_THIN)
            .border_color(palette.danger)
            .bg(palette.elevated)
            .mb(scaled(CARD_STACK_MB, density))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing(Spacing::Xs, density))
                    .child(icon(Icon::AlertTriangle, ICON_NOTICE, palette.danger))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .font_family(cx.body_family())
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(FONT_XS)
                            .text_color(palette.text_primary)
                            .child(title),
                    )
                    .child(retry),
            )
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.danger)
                    .child(detail),
            )
            .into_any_element()
    }

    fn device_code_footer(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let back = div()
            .id("device-code-choose-different")
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .cursor_pointer()
            .key_activated(palette.text_primary)
            .on_click(cx.listener(|this, _, _, cx| this.cancel_device_and_leave(cx)))
            .child(icon(Icon::ChevronLeft, ICON_INLINE, palette.text_muted))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_muted)
                    .child(self.leave_label()),
            );
        let later = (!self.signs_in_account_role()).then(|| {
            div()
                .id("device-code-later")
                .flex_none()
                .py(spacing(Spacing::Xxs, density))
                .px(spacing(Spacing::Xs, density))
                .rounded(radius(Radius::Sm))
                .border(BORDER_THIN)
                .border_color(palette.border_regular)
                .cursor_pointer()
                .hover(|s| s.bg(with_alpha(palette.border_regular, ROW_HOVER_WASH_ALPHA)))
                .key_activated(palette.text_primary)
                .on_click(cx.listener(|this, _, _, cx| this.cancel_device_and_leave(cx)))
                .child(
                    div()
                        .font_family(cx.body_family())
                        .text_size(FONT_XS)
                        .text_color(palette.text_secondary)
                        .child(tr!("device_code_do_later")),
                )
        });
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .pt(spacing(Spacing::Xxs, density))
            .child(back)
            .children(later)
            .into_any_element()
    }
}

fn step_card(
    n: u8,
    circle_bg: Rgba,
    circle_fg: Rgba,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> gpui::Div {
    let circle = div()
        .flex_none()
        .size(STEP_BADGE)
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius(Radius::Lg))
        .bg(circle_bg)
        .child(
            div()
                .font_family(cx.body_family())
                .font_weight(FontWeight::MEDIUM)
                .text_size(FONT_XXS)
                .text_color(circle_fg)
                .child(n.to_string()),
        );
    div()
        .w_full()
        .flex()
        .items_start()
        .gap(scaled(STEP_CARD_GAP, density))
        .p(spacing(Spacing::Md, density))
        .rounded(radius(Radius::Md))
        .border(BORDER_THIN)
        .bg(palette.elevated)
        .child(circle)
}
