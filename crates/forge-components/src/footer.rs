use crate::ActivePresentation;
use gpui::{
    AnyElement, App, Div, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, Rems,
    Rgba, SharedString, StatefulInteractiveElement, Styled, div, px,
};

use crate::icons::{Icon, icon};
use crate::palette::ForgePalette;
use crate::status::status_dot;
use crate::tokens::{BORDER_THIN, Density, FONT_XS, Spacing, design_rems, scaled, spacing};
use crate::tooltip::tooltip_lines_builder;

pub const FOOTER_HEIGHT: Rems = design_rems(24.0);

const LEFT_GAP: Pixels = px(8.0);
const VERSION_GAP: Pixels = px(5.0);
const UPTIME_GAP: Pixels = px(5.0);
const RIGHT_GAP: Pixels = px(12.0);

const STATUS_DOT_SIZE: Rems = design_rems(6.0);

const CLOCK_ICON_SIZE: Rems = design_rems(10.0);
const ALERT_ICON_SIZE: Rems = CLOCK_ICON_SIZE;
const ALERT_GAP: Pixels = UPTIME_GAP;

pub(crate) fn split_version_stage(version: &str) -> (&str, Option<&str>) {
    match version.split_once('-') {
        Some((base, stage)) => (base, Some(stage)),
        None => (version, None),
    }
}

fn mono_cell(text: impl Into<SharedString>, color: Rgba, size: Rems, cx: &App) -> impl IntoElement {
    div()
        .font_family(cx.mono_family())
        .text_size(size)
        .text_color(color)
        .child(text.into())
}

#[expect(
    clippy::too_many_arguments,
    reason = "each argument is one footer slot plus the active presentation"
)]
pub fn app_footer(
    app_label: impl Into<SharedString>,
    version: &str,
    connected: u8,
    connected_label: impl Into<SharedString>,
    uptime_label: impl Into<SharedString>,
    trailing: Vec<AnyElement>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Div {
    let shell = palette.shell;
    let border_color = palette.border_regular;
    let text_muted = palette.text_muted;
    let text_faint = palette.text_faint;
    let text_secondary = palette.text_secondary;
    let success = palette.success;
    let brand = palette.brand;

    let (version_base, stage_tag) = split_version_stage(version);
    let mut version_group = div()
        .flex()
        .items_center()
        .gap(scaled(VERSION_GAP, density))
        .child(mono_cell(
            SharedString::from(format!("v{version_base}")),
            text_muted,
            FONT_XS,
            cx,
        ));
    if let Some(stage) = stage_tag {
        version_group = version_group.child(mono_cell(
            SharedString::from(stage.to_owned()),
            brand,
            FONT_XS,
            cx,
        ));
    }

    let left = div()
        .flex()
        .items_center()
        .gap(scaled(LEFT_GAP, density))
        .child(mono_cell(app_label, text_muted, FONT_XS, cx))
        .child(mono_cell("·", text_faint, FONT_XS, cx))
        .child(version_group);

    let dot_color = if connected == 0 { text_faint } else { success };
    let conn_row = div()
        .flex()
        .items_center()
        .gap(spacing(Spacing::Xs, density))
        .child(status_dot(dot_color, STATUS_DOT_SIZE))
        .child(mono_cell(connected_label, text_secondary, FONT_XS, cx));

    let uptime_row = div()
        .flex()
        .items_center()
        .gap(scaled(UPTIME_GAP, density))
        .child(icon(Icon::Clock, CLOCK_ICON_SIZE, text_faint))
        .child(mono_cell(uptime_label, text_secondary, FONT_XS, cx));

    let mut right = div()
        .flex()
        .items_center()
        .gap(scaled(RIGHT_GAP, density))
        .child(conn_row)
        .child(mono_cell("·", text_faint, FONT_XS, cx))
        .child(uptime_row);
    for item in trailing {
        right = right
            .child(mono_cell("·", text_faint, FONT_XS, cx))
            .child(item);
    }

    div()
        .w_full()
        .h(FOOTER_HEIGHT)
        .flex()
        .items_center()
        .justify_between()
        .px(spacing(Spacing::Md, density))
        .border(BORDER_THIN)
        .border_color(border_color)
        .bg(shell)
        .child(left)
        .child(right)
}

pub fn footer_alert(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    color: Rgba,
    details: Vec<SharedString>,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    footer_indicator(
        id,
        Icon::AlertTriangle,
        label,
        color,
        color,
        details,
        density,
        cx,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "render helper takes each displayed value separately"
)]
pub fn footer_indicator(
    id: impl Into<ElementId>,
    glyph: Icon,
    label: impl Into<SharedString>,
    icon_color: Rgba,
    label_color: Rgba,
    details: Vec<SharedString>,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(scaled(ALERT_GAP, density))
        .child(icon(glyph, ALERT_ICON_SIZE, icon_color))
        .child(mono_cell(label, label_color, FONT_XS, cx))
        .tooltip(tooltip_lines_builder(details))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::split_version_stage;

    mod split_version_stage {
        use super::*;

        #[rstest]
        #[case::release("0.2.0", ("0.2.0", None))]
        #[case::prerelease("0.2.0-beta.2", ("0.2.0", Some("beta.2")))]
        #[case::dashed_stage("1.0.0-rc-1", ("1.0.0", Some("rc-1")))]
        #[case::trailing_dash("1.0-", ("1.0", Some("")))]
        #[case::empty("", ("", None))]
        fn cuts_base_from_stage_at_first_dash(
            #[case] input: &str,
            #[case] expected: (&str, Option<&str>),
        ) {
            assert_eq!(split_version_stage(input), expected);
        }
    }
}
