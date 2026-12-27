use forge_components::CTA_HOVER_ALPHA;
use forge_components::Density;
use forge_components::FONT_LABEL;
use forge_components::FONT_META;
use forge_components::FONT_ROW;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::spacing;
use forge_components::{
    ActivePresentation, BORDER_THIN, FONT_XS, FONT_XXS, ForgePalette, Icon, KeyActivated, Radius,
    TextInput, grow_cell, icon, radius, scaled, spinner, toggle, with_alpha,
};
use forge_platform_core::{QuickActionFieldValue, StoredSetup};
use forge_storage::{Flag, Setting};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FontWeight, Pixels, Rems, Rgba, SharedString,
    div, prelude::*, px,
};

const BOX_TEXT_SIZE: Rems = FONT_XS;
const BOX_PAD_V: Pixels = px(7.0);
pub(crate) const BOX_PAD_H: Pixels = px(11.0);
const BOX_RADIUS: Rems = design_rems(7.0);

const FIELD_LABEL_SIZE: Rems = FONT_META;
pub(crate) const FIELD_BLOCK_GAP: Pixels = px(12.0);

const TOGGLE_GLYPH: Rems = design_rems(14.0);
const TOGGLE_ROW_PAD_V: Pixels = px(8.0);
const TOGGLE_LABEL_SIZE: Rems = FONT_ROW;
const TOGGLE_HINT_SIZE: Rems = FONT_META;

const STRIP_MARGIN: Pixels = px(12.0);
const STRIP_GLYPH: Rems = design_rems(13.0);
const STRIP_TITLE_SIZE: Rems = FONT_LABEL;

const BUTTON_ROW_GAP: Pixels = px(8.0);
const BUTTON_PAD_V: Pixels = px(8.0);
const GHOST_PAD_H: Pixels = px(14.0);
const BUTTON_GAP: Pixels = px(5.0);
const BUTTON_GLYPH: Rems = design_rems(13.0);
const BUSY_OPACITY: f32 = 0.6;

const HOST_CELL_GROW: f32 = 16.0;
const PORT_CELL_GROW: f32 = 10.0;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ConnectFlag {
    AutoReconnect,
    ConnectOnLaunch,
}

pub(crate) struct ConnectFlagSpec {
    pub(crate) auto_reconnect: &'static Setting<Flag>,
    pub(crate) connect_on_launch: &'static Setting<Flag>,
    pub(crate) auto_reconnect_id: &'static str,
    pub(crate) connect_on_launch_id: &'static str,
    pub(crate) auto_reconnect_label: fn() -> String,
    pub(crate) auto_reconnect_hint: fn() -> String,
    pub(crate) connect_on_launch_label: fn() -> String,
    pub(crate) connect_on_launch_hint: fn() -> String,
    pub(crate) save_failed: fn() -> String,
}

impl ConnectFlagSpec {
    pub(crate) fn key(&self, flag: ConnectFlag) -> &'static str {
        match flag {
            ConnectFlag::AutoReconnect => self.auto_reconnect.name(),
            ConnectFlag::ConnectOnLaunch => self.connect_on_launch.name(),
        }
    }

    fn element_id(&self, flag: ConnectFlag) -> &'static str {
        match flag {
            ConnectFlag::AutoReconnect => self.auto_reconnect_id,
            ConnectFlag::ConnectOnLaunch => self.connect_on_launch_id,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ConnectFlags {
    pub(crate) auto_reconnect: bool,
    pub(crate) connect_on_launch: bool,
}

impl Default for ConnectFlags {
    fn default() -> Self {
        Self {
            auto_reconnect: true,
            connect_on_launch: true,
        }
    }
}

impl ConnectFlags {
    pub(crate) fn stored(stored: &StoredSetup, spec: &ConnectFlagSpec) -> Self {
        let defaults = Self::default();
        let read = |flag: ConnectFlag| match stored.live_values.get(spec.key(flag)) {
            Some(QuickActionFieldValue::Toggle(on)) => *on,
            _ => defaults.get(flag),
        };
        Self {
            auto_reconnect: read(ConnectFlag::AutoReconnect),
            connect_on_launch: read(ConnectFlag::ConnectOnLaunch),
        }
    }

    pub(crate) fn flip(&mut self, flag: ConnectFlag) -> bool {
        let slot = match flag {
            ConnectFlag::AutoReconnect => &mut self.auto_reconnect,
            ConnectFlag::ConnectOnLaunch => &mut self.connect_on_launch,
        };
        *slot = !*slot;
        *slot
    }

    fn get(self, flag: ConnectFlag) -> bool {
        match flag {
            ConnectFlag::AutoReconnect => self.auto_reconnect,
            ConnectFlag::ConnectOnLaunch => self.connect_on_launch,
        }
    }
}

pub(crate) fn stored_text(stored: &StoredSetup, key: &str) -> Option<String> {
    match stored.values.get(key)? {
        QuickActionFieldValue::Text(text) => Some(text.clone()),
        QuickActionFieldValue::Int(number) => Some(number.to_string()),
        QuickActionFieldValue::Toggle(_) => None,
    }
}

pub(crate) fn endpoint_input(
    placeholder: impl Into<SharedString>,
    cx: &mut Context<TextInput>,
) -> TextInput {
    TextInput::new(placeholder, cx)
        .plain()
        .mono()
        .with_font_size(BOX_TEXT_SIZE)
}

pub(crate) struct EndpointFields<'a> {
    pub(crate) host_label: String,
    pub(crate) port_label: String,
    pub(crate) host: &'a Entity<TextInput>,
    pub(crate) port: &'a Entity<TextInput>,
    pub(crate) host_focused: bool,
    pub(crate) port_focused: bool,
}

pub(crate) fn endpoint_row(
    fields: EndpointFields<'_>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let host_field = div()
        .flex()
        .flex_col()
        .child(field_label(fields.host_label, None, palette, density, cx))
        .child(input_box(fields.host_focused, palette, density).child(fields.host.clone()));
    let port_field = div()
        .flex()
        .flex_col()
        .child(field_label(fields.port_label, None, palette, density, cx))
        .child(input_box(fields.port_focused, palette, density).child(fields.port.clone()));

    div()
        .w_full()
        .flex()
        .items_start()
        .gap(spacing(Spacing::Sm, density))
        .mb(scaled(FIELD_BLOCK_GAP, density))
        .child(grow_cell(host_field, HOST_CELL_GROW))
        .child(grow_cell(port_field, PORT_CELL_GROW))
        .into_any_element()
}

pub(crate) fn field_label(
    label: String,
    note: Option<String>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    let mut row = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .mb(spacing(Spacing::Xs, density))
        .child(
            div()
                .font_family(cx.mono_family())
                .text_size(FIELD_LABEL_SIZE)
                .text_color(palette.text_muted)
                .child(label),
        );
    if let Some(note) = note {
        row = row.child(
            div()
                .font_family(cx.body_family())
                .text_size(FIELD_LABEL_SIZE)
                .text_color(palette.text_faint)
                .child(note),
        );
    }
    row
}

pub(crate) fn box_frame(palette: &ForgePalette, density: Density) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .py(scaled(BOX_PAD_V, density))
        .px(scaled(BOX_PAD_H, density))
        .rounded(BOX_RADIUS)
        .border(BORDER_THIN)
        .bg(palette.shell)
}

pub(crate) fn input_box(focused: bool, palette: &ForgePalette, density: Density) -> gpui::Div {
    let border = if focused {
        palette.border_active
    } else {
        palette.border_input
    };
    box_frame(palette, density).border_color(border)
}

pub(crate) fn mono_box_text(
    text: impl Into<SharedString>,
    palette: &ForgePalette,
    cx: &App,
) -> gpui::Div {
    div()
        .font_family(cx.mono_family())
        .text_size(BOX_TEXT_SIZE)
        .text_color(palette.text_primary)
        .child(text.into())
}

pub(crate) fn flag_rows<V: 'static>(
    spec: &ConnectFlagSpec,
    flags: ConnectFlags,
    palette: &ForgePalette,
    on_toggle: fn(&mut V, ConnectFlag, &mut Context<V>),
    cx: &mut Context<V>,
) -> [AnyElement; 2] {
    [
        flag_row(
            FlagRow {
                glyph: Icon::Refresh,
                tint: palette.info,
                label: (spec.auto_reconnect_label)(),
                hint: (spec.auto_reconnect_hint)(),
                flag: ConnectFlag::AutoReconnect,
                last: false,
            },
            spec,
            flags,
            palette,
            on_toggle,
            cx,
        ),
        flag_row(
            FlagRow {
                glyph: Icon::Bolt,
                tint: palette.warning,
                label: (spec.connect_on_launch_label)(),
                hint: (spec.connect_on_launch_hint)(),
                flag: ConnectFlag::ConnectOnLaunch,
                last: true,
            },
            spec,
            flags,
            palette,
            on_toggle,
            cx,
        ),
    ]
}

struct FlagRow {
    glyph: Icon,
    tint: Rgba,
    label: String,
    hint: String,
    flag: ConnectFlag,
    last: bool,
}

fn flag_row<V: 'static>(
    row: FlagRow,
    spec: &ConnectFlagSpec,
    flags: ConnectFlags,
    palette: &ForgePalette,
    on_toggle: fn(&mut V, ConnectFlag, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let density = cx.density();
    let flag = row.flag;
    let control = toggle(flags.get(flag), palette).on_click(
        spec.element_id(flag),
        cx.listener(move |this, _: &ClickEvent, _, cx| on_toggle(this, flag, cx)),
    );

    let labels = div()
        .flex()
        .flex_col()
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(TOGGLE_LABEL_SIZE)
                .text_color(palette.text_primary)
                .child(row.label),
        )
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(TOGGLE_HINT_SIZE)
                .text_color(palette.text_faint)
                .child(row.hint),
        );

    let mut element = div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .py(scaled(TOGGLE_ROW_PAD_V, density))
        .child(
            div()
                .flex()
                .items_center()
                .gap(spacing(Spacing::Sm, density))
                .child(icon(row.glyph, TOGGLE_GLYPH, row.tint))
                .child(labels),
        )
        .child(control);
    if !row.last {
        element = element
            .border_b(BORDER_THIN)
            .border_color(palette.border_regular);
    }
    element.into_any_element()
}

pub(crate) enum AttemptStatus {
    Busy(String),
    Success { title: String, detail: String },
    Failure { title: String, detail: String },
}

pub(crate) struct StripLook {
    pub(crate) gap: Rems,
    pub(crate) pad_v: Rems,
    pub(crate) pad_h: Rems,
}

pub(crate) struct StripContent {
    pub(crate) accent: Rgba,
    pub(crate) indicator: AnyElement,
    pub(crate) title: String,
    pub(crate) detail: Option<(String, Rgba)>,
}

impl AttemptStatus {
    pub(crate) fn strip(
        &self,
        look: StripLook,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> AnyElement {
        let content = match self {
            AttemptStatus::Busy(label) => StripContent {
                accent: palette.border_regular,
                indicator: spinner(Icon::Loader2, STRIP_GLYPH, palette.text_muted)
                    .into_any_element(),
                title: label.clone(),
                detail: None,
            },
            AttemptStatus::Success { title, detail } => StripContent {
                accent: palette.success,
                indicator: strip_icon(Icon::Check, palette.success),
                title: title.clone(),
                detail: Some((detail.clone(), palette.text_muted)),
            },
            AttemptStatus::Failure { title, detail } => StripContent {
                accent: palette.danger,
                indicator: strip_icon(Icon::AlertTriangle, palette.danger),
                title: title.clone(),
                detail: Some((detail.clone(), palette.text_muted)),
            },
        };
        outcome_strip(content, look, palette, density, cx)
    }
}

pub(crate) fn strip_icon(glyph: Icon, tint: Rgba) -> AnyElement {
    icon(glyph, STRIP_GLYPH, tint).into_any_element()
}

pub(crate) fn strip_frame(look: StripLook, palette: &ForgePalette, density: Density) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(look.gap)
        .py(look.pad_v)
        .px(look.pad_h)
        .my(scaled(STRIP_MARGIN, density))
        .rounded(BOX_RADIUS)
        .border(BORDER_THIN)
        .bg(palette.shell)
}

pub(crate) fn outcome_strip(
    content: StripContent,
    look: StripLook,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let mut text = div().flex_1().min_w(px(0.0)).flex().flex_col().child(
        div()
            .font_family(cx.body_family())
            .font_weight(FontWeight::MEDIUM)
            .text_size(STRIP_TITLE_SIZE)
            .text_color(palette.text_primary)
            .child(content.title),
    );
    if let Some((detail, tint)) = content.detail {
        text = text.child(
            div()
                .font_family(cx.mono_family())
                .text_size(FONT_XXS)
                .text_color(tint)
                .child(detail),
        );
    }

    strip_frame(look, palette, density)
        .border_color(content.accent)
        .child(content.indicator)
        .child(text)
        .into_any_element()
}

pub(crate) struct FormButtons {
    pub(crate) test_id: &'static str,
    pub(crate) submit_id: &'static str,
    pub(crate) test_label: String,
    pub(crate) submit_glyph: Icon,
    pub(crate) submit_label: String,
    pub(crate) test_disabled: bool,
    pub(crate) submit_disabled: bool,
}

pub(crate) fn form_buttons<V: 'static>(
    buttons: FormButtons,
    palette: &ForgePalette,
    on_test: fn(&mut V, &mut Context<V>),
    on_submit: fn(&mut V, &mut Context<V>),
    cx: &mut Context<V>,
) -> AnyElement {
    let density = cx.density();
    let test_disabled = buttons.test_disabled;
    let submit_disabled = buttons.submit_disabled;

    let test = div()
        .id(buttons.test_id)
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .gap(scaled(BUTTON_GAP, density))
        .py(scaled(BUTTON_PAD_V, density))
        .px(scaled(GHOST_PAD_H, density))
        .rounded(radius(Radius::Sm))
        .border(BORDER_THIN)
        .border_color(palette.border_regular)
        .when(!test_disabled, |el| {
            el.cursor_pointer()
                .hover(|s| s.border_color(palette.border_input))
                .key_activated(palette.text_primary)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| on_test(this, cx)))
        })
        .when(test_disabled, |el| el.opacity(BUSY_OPACITY))
        .child(icon(
            Icon::PlugConnected,
            BUTTON_GLYPH,
            palette.text_secondary,
        ))
        .child(
            div()
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(palette.text_secondary)
                .child(buttons.test_label),
        );

    let submit = div()
        .id(buttons.submit_id)
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .gap(scaled(BUTTON_GAP, density))
        .py(scaled(BUTTON_PAD_V, density))
        .px(spacing(Spacing::Md, density))
        .rounded(radius(Radius::Sm))
        .bg(palette.brand)
        .when(!submit_disabled, |el| {
            el.cursor_pointer()
                .hover(|s| s.bg(with_alpha(palette.brand, CTA_HOVER_ALPHA)))
                .key_activated(palette.text_primary)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| on_submit(this, cx)))
        })
        .when(submit_disabled, |el| el.opacity(BUSY_OPACITY))
        .child(icon(buttons.submit_glyph, BUTTON_GLYPH, palette.shell))
        .child(
            div()
                .font_family(cx.body_family())
                .font_weight(FontWeight::MEDIUM)
                .text_size(FONT_XS)
                .text_color(palette.shell)
                .child(buttons.submit_label),
        );

    div()
        .w_full()
        .flex()
        .items_center()
        .gap(scaled(BUTTON_ROW_GAP, density))
        .child(test)
        .child(submit)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_vtube::{VTUBE_AUTO_RECONNECT, VTUBE_CONNECT_ON_LAUNCH};
    use rstest::rstest;

    use super::*;

    const SPEC: ConnectFlagSpec = ConnectFlagSpec {
        auto_reconnect: &VTUBE_AUTO_RECONNECT,
        connect_on_launch: &VTUBE_CONNECT_ON_LAUNCH,
        auto_reconnect_id: "auto-reconnect",
        connect_on_launch_id: "connect-on-launch",
        auto_reconnect_label: String::new,
        auto_reconnect_hint: String::new,
        connect_on_launch_label: String::new,
        connect_on_launch_hint: String::new,
        save_failed: String::new,
    };

    fn live(
        values: impl IntoIterator<Item = (&'static str, QuickActionFieldValue)>,
    ) -> StoredSetup {
        StoredSetup {
            live_values: values
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
            ..StoredSetup::default()
        }
    }

    fn pair(flags: ConnectFlags) -> (bool, bool) {
        (flags.auto_reconnect, flags.connect_on_launch)
    }

    mod connect_flags_stored {
        use super::*;

        #[test]
        fn reads_each_flag_from_its_own_key() {
            let stored = live([
                (
                    VTUBE_AUTO_RECONNECT.name(),
                    QuickActionFieldValue::Toggle(false),
                ),
                (
                    VTUBE_CONNECT_ON_LAUNCH.name(),
                    QuickActionFieldValue::Toggle(true),
                ),
            ]);

            assert_eq!(pair(ConnectFlags::stored(&stored, &SPEC)), (false, true));
        }

        #[rstest]
        #[case::missing(None)]
        #[case::not_toggle(Some(QuickActionFieldValue::Text("false".to_owned())))]
        fn falls_back_to_default_when_value_is_unusable(
            #[case] value: Option<QuickActionFieldValue>,
        ) {
            let stored = live(value.map(|value| (VTUBE_AUTO_RECONNECT.name(), value)));

            assert_eq!(
                pair(ConnectFlags::stored(&stored, &SPEC)),
                pair(ConnectFlags::default())
            );
        }
    }

    mod stored_text {
        use super::*;

        #[rstest]
        #[case::text(Some(QuickActionFieldValue::Text("studio.lan".to_owned())), Some("studio.lan"))]
        #[case::int(Some(QuickActionFieldValue::Int(8001)), Some("8001"))]
        #[case::toggle(Some(QuickActionFieldValue::Toggle(true)), None)]
        #[case::missing(None, None)]
        fn renders_stored_value_as_input_text(
            #[case] value: Option<QuickActionFieldValue>,
            #[case] expected: Option<&str>,
        ) {
            let stored = StoredSetup {
                values: value
                    .map(|value| ("host".to_owned(), value))
                    .into_iter()
                    .collect::<BTreeMap<_, _>>(),
                ..StoredSetup::default()
            };

            assert_eq!(
                super::super::stored_text(&stored, "host").as_deref(),
                expected
            );
        }
    }
}
