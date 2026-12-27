use forge_components::Density;
use forge_components::FONT_LABEL;
use forge_components::FONT_MICRO;
use forge_components::FONT_ROLE_BADGE;
use forge_components::Radius;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::radius;
use forge_components::spacing;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Pixels, Rems, RenderOnce, Rgba, SharedString, StatefulInteractiveElement,
    Styled, Window, div, px,
};

use forge_components::{ActivePresentation, BORDER_THIN, FONT_XS, FONT_XXS, scaled};
use forge_components::{ForgePalette, tr, with_alpha};
use forge_components::{Icon, icon};

use forge_integration_presence::{PlatformMark, RoleBadge};

const ROW_GAP: Pixels = px(8.0);

const ROW_PAD_T: Pixels = px(3.0);
const ROW_PAD_B: Pixels = px(3.0);
const ROW_PAD_L: Pixels = px(8.0);
const ROW_RADIUS: Rems = design_rems(5.0);

const EVENT_RADIUS: Rems = radius(Radius::Sm);
const EVENT_MARGIN_V: Pixels = px(2.0);
const STRIPE_W: Rems = design_rems(2.0);
const EVENT_ICON: Rems = design_rems(14.0);
const ICON_TOP: Rems = design_rems(2.0);

const PLATFORM_TILE: Rems = design_rems(14.0);
const PLATFORM_CORNER: Rems = design_rems(3.0);
const PLATFORM_GLYPH: Rems = design_rems(8.0);

const ROLE_BADGE_FONT: Rems = FONT_ROLE_BADGE;
const ROLE_BADGE_PAD_H: Pixels = px(5.0);
const ROLE_BADGE_PAD_V: Pixels = px(1.0);
const ROLE_BADGE_RADIUS: Rems = design_rems(4.0);
const ROLE_TINT_ALPHA: f32 = 0.07;
const ROLE_BORDER_ALPHA: f32 = 0.45;

const PILL_FONT: Rems = FONT_MICRO;
const PILL_PAD_V: Pixels = px(1.0);
const PILL_RADIUS: Rems = design_rems(8.0);
const PILL_ICON: Rems = design_rems(9.0);

const CMD_PILL_FONT: Rems = FONT_LABEL;
const CMD_PILL_PAD_H: Pixels = px(5.0);
const CMD_PILL_PAD_V: Pixels = px(1.0);
const CMD_PILL_RADIUS: Rems = design_rems(3.0);
const CMD_SECOND_INSET: Rems = design_rems(50.0);

const EVENT_MSG_FONT: Rems = FONT_LABEL;
const EVENT_MSG_TOP: Rems = design_rems(1.0);
const TRIGGERED_TOP: Rems = design_rems(5.0);
const BODY_LINE_GAP: Pixels = px(2.0);

const LINE_BODY: Rems = design_rems(18.0);
const LINE_TIME: Rems = design_rems(15.75);

const REPLY_ICON: Rems = design_rems(11.0);
const REPLY_SNIPPET_MAX: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChatBody {
    Message(SharedString),
    Subscription {
        descriptor: SharedString,
        months: Option<u32>,
        message: Option<SharedString>,
        triggered: Option<SharedString>,
    },
    Cheer {
        descriptor: SharedString,
        bits: u64,
        text: SharedString,
    },
    Raid {
        descriptor: SharedString,
        viewers: SharedString,
        triggered: Option<SharedString>,
    },
    Command {
        command: SharedString,
        triggered: Option<SharedString>,
    },
}

#[derive(Debug)]
pub(crate) struct ChatRow {
    pub(crate) id: SharedString,
    pub(crate) timestamp: SharedString,
    pub(crate) platform: PlatformMark,
    pub(crate) badges: Vec<RoleBadge>,
    pub(crate) username: SharedString,
    pub(crate) username_color: Rgba,
    pub(crate) body: ChatBody,
    pub(crate) moderated: bool,
    pub(crate) reply: Option<(SharedString, SharedString)>,
}

type UsernameClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub(crate) struct ChatRowView {
    palette: ForgePalette,
    data: ChatRow,
    click: Option<(ElementId, UsernameClick)>,
}

pub(crate) fn chat_row(palette: &ForgePalette, data: ChatRow) -> ChatRowView {
    ChatRowView {
        palette: *palette,
        data,
        click: None,
    }
}

impl ChatRowView {
    pub(crate) fn on_username_click(
        mut self,
        id: impl Into<ElementId>,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.click = Some((id.into(), Box::new(handler)));
        self
    }
}

fn time_el(ts: SharedString, palette: &ForgePalette, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .whitespace_nowrap()
        .font_family(cx.mono_family())
        .text_size(FONT_XXS)
        .line_height(LINE_TIME)
        .text_color(palette.text_faint)
        .child(ts)
}

fn platform_tile(platform: &PlatformMark, palette: &ForgePalette, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .size(PLATFORM_TILE)
        .rounded(PLATFORM_CORNER)
        .bg(platform.color)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .font_family(cx.body_family())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(PLATFORM_GLYPH)
                .text_color(palette.shell)
                .child(platform.letter.clone()),
        )
}

fn username_el(
    name: SharedString,
    color: Rgba,
    click: Option<(ElementId, UsernameClick)>,
    cx: &App,
) -> AnyElement {
    let base = div()
        .flex_none()
        .whitespace_nowrap()
        .font_family(cx.body_family())
        .font_weight(FontWeight::MEDIUM)
        .text_size(FONT_XS)
        .line_height(LINE_BODY)
        .text_color(color)
        .child(name);

    match click {
        Some((id, handler)) => base
            .id(id)
            .cursor_pointer()
            .border_b(BORDER_THIN)
            .border_color(with_alpha(color, 0.0))
            .hover(move |s| s.border_color(color))
            .on_click(handler)
            .into_any_element(),
        None => base.into_any_element(),
    }
}

fn message_el(text: SharedString, color: Rgba, struck: bool, cx: &App) -> impl IntoElement {
    let el = div()
        .flex_1()
        .min_w(px(0.0))
        .font_family(cx.body_family())
        .text_size(FONT_XS)
        .line_height(LINE_BODY)
        .text_color(color);
    if struck {
        el.line_through().child(text)
    } else {
        el.child(text)
    }
}

fn descriptor_el(text: SharedString, palette: &ForgePalette, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .whitespace_nowrap()
        .font_family(cx.body_family())
        .text_size(FONT_XS)
        .line_height(LINE_BODY)
        .text_color(palette.text_secondary)
        .child(text)
}

fn command_pill(
    command: SharedString,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    div()
        .flex_1()
        .min_w(px(0.0))
        .py(scaled(CMD_PILL_PAD_V, density))
        .px(scaled(CMD_PILL_PAD_H, density))
        .rounded(CMD_PILL_RADIUS)
        .bg(palette.surface_overlay)
        .font_family(cx.mono_family())
        .text_size(CMD_PILL_FONT)
        .text_color(palette.brand)
        .child(command)
}

fn role_badge(badge: &RoleBadge, density: Density, cx: &App) -> impl IntoElement {
    let c = badge.color;
    div()
        .flex_none()
        .py(scaled(ROLE_BADGE_PAD_V, density))
        .px(scaled(ROLE_BADGE_PAD_H, density))
        .rounded(ROLE_BADGE_RADIUS)
        .border(BORDER_THIN)
        .border_color(with_alpha(c, ROLE_BORDER_ALPHA))
        .bg(with_alpha(c, ROLE_TINT_ALPHA))
        .font_family(cx.mono_family())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(ROLE_BADGE_FONT)
        .text_color(c)
        .child(badge.label.clone())
}

fn role_badges(badges: &[RoleBadge], density: Density, cx: &App) -> Option<impl IntoElement> {
    if badges.is_empty() {
        return None;
    }
    Some(
        div()
            .flex_none()
            .ml(spacing(Spacing::Xxs, density))
            .flex()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .children(badges.iter().map(|badge| role_badge(badge, density, cx))),
    )
}

fn pill_badge(
    bg: Rgba,
    text_color: Rgba,
    mono: bool,
    leading: Option<(Icon, Rgba)>,
    label: SharedString,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    let family = if mono {
        cx.mono_family()
    } else {
        cx.body_family()
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xxs, density))
        .py(scaled(PILL_PAD_V, density))
        .px(spacing(Spacing::Xs, density))
        .rounded(PILL_RADIUS)
        .bg(bg)
        .children(leading.map(|(glyph, glyph_color)| icon(glyph, PILL_ICON, glyph_color)))
        .child(
            div()
                .font_family(family)
                .font_weight(FontWeight::MEDIUM)
                .text_size(PILL_FONT)
                .text_color(text_color)
                .child(label),
        )
}

fn event_glyph(glyph: Icon, color: Rgba) -> impl IntoElement {
    div()
        .flex_none()
        .mt(ICON_TOP)
        .child(icon(glyph, EVENT_ICON, color))
}

fn event_message_el(text: SharedString, color: Rgba, struck: bool, cx: &App) -> impl IntoElement {
    let el = div()
        .mt(EVENT_MSG_TOP)
        .font_family(cx.body_family())
        .text_size(EVENT_MSG_FONT)
        .line_height(LINE_BODY)
        .text_color(color);
    if struck {
        el.line_through().child(text)
    } else {
        el.child(text)
    }
}

fn triggered_row(
    text: SharedString,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    div().mt(TRIGGERED_TOP).flex().child(pill_badge(
        palette.surface_overlay,
        palette.success,
        false,
        Some((Icon::Bolt, palette.success)),
        text,
        density,
        cx,
    ))
}

fn reply_snippet(text: &str) -> String {
    let flat = text.replace(['\n', '\r'], " ");
    let trimmed = flat.trim();
    match trimmed.char_indices().nth(REPLY_SNIPPET_MAX) {
        Some((idx, _)) => format!("{}\u{2026}", &trimmed[..idx]),
        None => trimmed.to_owned(),
    }
}

fn reply_line(
    author: SharedString,
    text: SharedString,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xxs, density))
        .child(icon(Icon::ArrowBackUp, REPLY_ICON, palette.text_faint))
        .child(
            div()
                .flex_none()
                .font_family(cx.body_family())
                .text_size(FONT_XXS)
                .line_height(LINE_TIME)
                .text_color(palette.text_muted)
                .child(SharedString::from(format!("@{author}"))),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .whitespace_nowrap()
                .overflow_hidden()
                .font_family(cx.body_family())
                .text_size(FONT_XXS)
                .line_height(LINE_TIME)
                .text_color(palette.text_faint)
                .child(SharedString::from(reply_snippet(&text))),
        )
}

fn standard_row(
    data: &ChatRow,
    click: Option<(ElementId, UsernameClick)>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    let text = match &data.body {
        ChatBody::Message(t) => t.clone(),
        _ => SharedString::default(),
    };
    let color = if data.moderated {
        palette.text_muted
    } else {
        palette.text_secondary
    };
    let reply = data
        .reply
        .clone()
        .map(|(author, parent)| reply_line(author, parent, palette, density, cx));
    let main = div()
        .flex()
        .items_center()
        .gap(scaled(ROW_GAP, density))
        .child(time_el(data.timestamp.clone(), palette, cx))
        .child(platform_tile(&data.platform, palette, cx))
        .child(username_el(
            data.username.clone(),
            data.username_color,
            click,
            cx,
        ))
        .child(message_el(text, color, data.moderated, cx))
        .children(role_badges(&data.badges, density, cx));
    div()
        .id(data.id.clone())
        .flex()
        .flex_col()
        .gap(scaled(BODY_LINE_GAP, density))
        .pt(scaled(ROW_PAD_T, density))
        .pr(spacing(Spacing::Sm, density))
        .pb(scaled(ROW_PAD_B, density))
        .pl(scaled(ROW_PAD_L, density))
        .rounded(ROW_RADIUS)
        .hover(|s| s.bg(palette.elevated))
        .children(reply)
        .child(main)
}

fn command_row(
    data: &ChatRow,
    click: Option<(ElementId, UsernameClick)>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    let (command, triggered) = match &data.body {
        ChatBody::Command { command, triggered } => (command.clone(), triggered.clone()),
        _ => (SharedString::default(), None),
    };
    let main = div()
        .flex()
        .items_center()
        .gap(scaled(ROW_GAP, density))
        .child(time_el(data.timestamp.clone(), palette, cx))
        .child(platform_tile(&data.platform, palette, cx))
        .child(username_el(
            data.username.clone(),
            data.username_color,
            click,
            cx,
        ))
        .child(command_pill(command, palette, density, cx))
        .children(role_badges(&data.badges, density, cx));
    let second = triggered.map(|t| {
        div().pl(CMD_SECOND_INSET).flex().child(pill_badge(
            palette.elevated,
            palette.success,
            false,
            Some((Icon::ArrowRight, palette.success)),
            t,
            density,
            cx,
        ))
    });
    div()
        .id(data.id.clone())
        .flex()
        .flex_col()
        .gap(scaled(BODY_LINE_GAP, density))
        .pt(scaled(ROW_PAD_T, density))
        .pr(spacing(Spacing::Sm, density))
        .pb(scaled(ROW_PAD_B, density))
        .pl(scaled(ROW_PAD_L, density))
        .rounded(ROW_RADIUS)
        .hover(|s| s.bg(palette.elevated))
        .child(main)
        .children(second)
}

#[expect(
    clippy::too_many_arguments,
    reason = "render helper takes each displayed value and handler separately"
)]
fn event_row(
    timestamp: SharedString,
    stripe: Rgba,
    glyph: Icon,
    username: AnyElement,
    descriptor: SharedString,
    count: Option<AnyElement>,
    message: Option<(SharedString, Rgba, bool)>,
    triggered: Option<SharedString>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    let line1 = div()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xs, density))
        .child(username)
        .child(descriptor_el(descriptor, palette, cx))
        .children(count);
    let column = div()
        .flex_1()
        .flex()
        .flex_col()
        .child(line1)
        .children(message.map(|(text, color, struck)| event_message_el(text, color, struck, cx)))
        .children(triggered.map(|t| triggered_row(t, palette, density, cx)));
    div()
        .flex()
        .items_start()
        .gap(scaled(ROW_GAP, density))
        .my(scaled(EVENT_MARGIN_V, density))
        .py(spacing(Spacing::Xs, density))
        .px(spacing(Spacing::Sm, density))
        .bg(palette.elevated)
        .border_l(STRIPE_W)
        .border_color(stripe)
        .rounded_r(EVENT_RADIUS)
        .child(
            div()
                .flex_none()
                .mt(ICON_TOP)
                .child(time_el(timestamp, palette, cx)),
        )
        .child(event_glyph(glyph, stripe))
        .child(column)
}

impl RenderOnce for ChatRowView {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let density = cx.density();
        let ChatRowView {
            palette: p,
            data,
            click,
        } = self;

        match &data.body {
            ChatBody::Message(_) => standard_row(&data, click, &p, density, cx).into_any_element(),
            ChatBody::Command { .. } => {
                command_row(&data, click, &p, density, cx).into_any_element()
            }
            ChatBody::Subscription {
                descriptor,
                months,
                message,
                triggered,
            } => {
                let username = username_el(data.username.clone(), data.username_color, click, cx);
                let count = months.as_ref().map(|m| {
                    pill_badge(
                        p.surface_overlay,
                        p.warning,
                        true,
                        None,
                        SharedString::from(tr!("chat_row_sub_months", months = *m)),
                        density,
                        cx,
                    )
                    .into_any_element()
                });
                let msg = message
                    .clone()
                    .map(|text| (text, p.text_muted, data.moderated));
                event_row(
                    data.timestamp.clone(),
                    p.theme_brand,
                    Icon::Star,
                    username,
                    descriptor.clone(),
                    count,
                    msg,
                    triggered.clone(),
                    &p,
                    density,
                    cx,
                )
                .into_any_element()
            }
            ChatBody::Cheer {
                descriptor,
                bits,
                text,
            } => {
                let username = username_el(data.username.clone(), data.username_color, click, cx);
                let count = pill_badge(
                    p.warning,
                    p.shell,
                    false,
                    None,
                    SharedString::from(tr!("chat_row_cheer_bits", bits = *bits)),
                    density,
                    cx,
                )
                .into_any_element();
                let color = if data.moderated {
                    p.text_muted
                } else {
                    p.text_primary
                };
                event_row(
                    data.timestamp.clone(),
                    p.warning,
                    Icon::Coin,
                    username,
                    descriptor.clone(),
                    Some(count),
                    Some((text.clone(), color, data.moderated)),
                    None,
                    &p,
                    density,
                    cx,
                )
                .into_any_element()
            }
            ChatBody::Raid {
                descriptor,
                viewers,
                triggered,
            } => {
                let username = username_el(data.username.clone(), p.danger, click, cx);
                let count =
                    pill_badge(p.danger, p.shell, false, None, viewers.clone(), density, cx)
                        .into_any_element();
                event_row(
                    data.timestamp.clone(),
                    p.danger,
                    Icon::Flag,
                    username,
                    descriptor.clone(),
                    Some(count),
                    None,
                    triggered.clone(),
                    &p,
                    density,
                    cx,
                )
                .into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    mod reply_snippet {
        use rstest::rstest;

        use crate::chat_row::{REPLY_SNIPPET_MAX, reply_snippet};

        #[rstest]
        #[case::multi_line("  first\r\nsecond\n", "first  second")]
        #[case::empty("", "")]
        #[case::whitespace_only(" \r\n ", "")]
        fn joins_lines_into_one_trimmed_line(#[case] text: &str, #[case] expected: &str) {
            assert_eq!(reply_snippet(text), expected);
        }

        #[test]
        fn keeps_text_at_limit_whole() {
            let at_limit = "я".repeat(REPLY_SNIPPET_MAX);

            assert_eq!(reply_snippet(&at_limit), at_limit);
        }

        #[test]
        fn cuts_text_past_limit_on_characters_with_ellipsis() {
            let at_limit = "я".repeat(REPLY_SNIPPET_MAX);
            let past_limit = "я".repeat(REPLY_SNIPPET_MAX + 1);

            assert_eq!(reply_snippet(&past_limit), format!("{at_limit}\u{2026}"));
        }
    }
}
