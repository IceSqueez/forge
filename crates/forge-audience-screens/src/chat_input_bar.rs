use forge_components::RevealsFocusIn;
use forge_components::design_rems;
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Rems, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Window, div,
};

use forge_components::{
    ActivePresentation, BORDER_THIN, FONT_SM, FONT_XXS, KeyActivated, Radius, Spacing, radius,
    spacing,
};
use forge_components::{Icon, icon, tr};
use forge_components::{InputEvent, TextInput};
use forge_integration_presence::SendTarget;

#[derive(Debug, Clone)]
struct TargetSlot {
    target: SendTarget,
    active: bool,
    available: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InputBarSwitch {
    pub(crate) options: Vec<SharedString>,
    pub(crate) selected: usize,
}

#[derive(Debug)]
pub(crate) enum InputBarEvent {
    Send {
        text: SharedString,
        targets: Vec<SharedString>,
    },
    EmojiToggled,
    TargetsChanged,
    SwitchChanged(usize),
}

const COMPOSER_GAP: Rems = design_rems(8.0);
const TARGET_SIZE: Rems = design_rems(20.0);
const TARGET_RADIUS: Rems = design_rems(4.0);
const TARGET_LETTER_SIZE: Rems = design_rems(9.0);
const DIVIDER_WIDTH: Rems = design_rems(1.0);
const DIVIDER_HEIGHT: Rems = design_rems(18.0);
const FIELD_TEXT_SIZE: gpui::Rems = forge_components::FONT_FIELD;
const GLYPH_SIZE: Rems = design_rems(15.0);
const EMOJI_GRID_HEIGHT: Rems = design_rems(120.0);
const EMOJI_GAP: Rems = design_rems(4.0);
const EMOJI_PANEL_GAP: Rems = design_rems(8.0);
const HINT_GAP: Rems = design_rems(4.0);
const HINT_ROW_GAP: Rems = design_rems(14.0);
const TARGET_GROUP_GAP: Rems = design_rems(4.0);
const WRAP_PAD_X: Rems = design_rems(14.0);
const SWITCH_PAD_X: Rems = design_rems(6.0);

const EMOJIS: &[&str] = &[
    "😀",
    "😃",
    "😄",
    "😁",
    "😆",
    "😅",
    "😂",
    "🤣",
    "😊",
    "😇",
    "🙂",
    "🙃",
    "😉",
    "😌",
    "😍",
    "🥰",
    "😘",
    "😗",
    "😙",
    "😚",
    "😋",
    "😛",
    "😝",
    "😜",
    "🤪",
    "🤨",
    "🧐",
    "🤓",
    "😎",
    "🥸",
    "🤩",
    "🥳",
    "😏",
    "😒",
    "😞",
    "😔",
    "😟",
    "😕",
    "🙁",
    "☹️",
    "😣",
    "😖",
    "😫",
    "😩",
    "🥺",
    "😢",
    "😭",
    "😤",
    "😠",
    "😡",
    "🤬",
    "🤯",
    "😳",
    "🥵",
    "🥶",
    "😱",
    "😨",
    "😰",
    "😥",
    "😓",
    "🤗",
    "🤔",
    "🫣",
    "🤭",
    "🤫",
    "🤥",
    "😶",
    "😶‍🌫️",
    "😐",
    "😑",
];

pub(crate) struct InputBar {
    field: Entity<TextInput>,
    targets: Vec<TargetSlot>,
    switch: Option<InputBarSwitch>,
    max_chars: Option<usize>,
    emoji_open: bool,
    emoji_scroll: ScrollHandle,
    _field_sub: Subscription,
}

impl EventEmitter<InputBarEvent> for InputBar {}

impl InputBar {
    pub(crate) fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| {
            TextInput::new(placeholder, cx)
                .with_font_size(FIELD_TEXT_SIZE)
                .plain()
        });
        let field_sub = cx.subscribe(&field, Self::on_field_event);

        Self {
            field,
            targets: Vec::new(),
            switch: None,
            max_chars: None,
            emoji_open: false,
            emoji_scroll: ScrollHandle::new(),
            _field_sub: field_sub,
        }
    }

    #[must_use]
    pub(crate) fn with_targets(mut self, targets: Vec<(SendTarget, bool)>) -> Self {
        self.targets = targets
            .into_iter()
            .map(|(target, active)| TargetSlot {
                target,
                active,
                available: true,
            })
            .collect();
        self
    }

    pub(crate) fn effective_targets(&self) -> Vec<SharedString> {
        self.targets
            .iter()
            .filter(|slot| slot.active && slot.available)
            .map(|slot| slot.target.id.clone())
            .collect()
    }

    pub(crate) fn set_available_targets(
        &mut self,
        available: &[SharedString],
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for slot in &mut self.targets {
            let next = available.contains(&slot.target.id);
            changed |= slot.available != next;
            slot.available = next;
        }
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn set_switch(&mut self, switch: Option<InputBarSwitch>, cx: &mut Context<Self>) {
        if self.switch != switch {
            self.switch = switch;
            cx.notify();
        }
    }

    pub(crate) fn set_max_chars(&mut self, max_chars: Option<usize>, cx: &mut Context<Self>) {
        if self.max_chars != max_chars {
            self.max_chars = max_chars;
            cx.notify();
        }
    }

    fn char_count(&self, cx: &App) -> usize {
        self.field.read(cx).content().trim().chars().count()
    }

    pub(crate) fn content(&self, cx: &App) -> String {
        self.field.read(cx).content().to_string()
    }

    #[cfg(test)]
    pub(crate) fn field(&self) -> Entity<TextInput> {
        self.field.clone()
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| field.clear(cx));
        cx.notify();
    }

    pub(crate) fn set_placeholder(
        &mut self,
        placeholder: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.field
            .update(cx, |field, cx| field.set_placeholder(placeholder, cx));
        cx.notify();
    }

    fn on_field_event(
        &mut self,
        _field: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Submitted(_) => self.emit_send(cx),
            InputEvent::Changed(_) => cx.notify(),
            InputEvent::Blurred(_) | InputEvent::Cancelled => {}
        }
    }

    fn emit_send(&mut self, cx: &mut Context<Self>) {
        let text = self.field.read(cx).content().to_string();
        let targets = self.effective_targets();
        cx.emit(InputBarEvent::Send {
            text: text.into(),
            targets,
        });
    }

    fn toggle_target(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(slot) = self.targets.get_mut(idx).filter(|slot| slot.available) {
            slot.active = !slot.active;
        }
        cx.emit(InputBarEvent::TargetsChanged);
        cx.notify();
    }

    fn pick_switch(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(switch) = self.switch.as_mut() else {
            return;
        };
        if idx >= switch.options.len() || switch.selected == idx {
            return;
        }
        switch.selected = idx;
        cx.emit(InputBarEvent::SwitchChanged(idx));
        cx.notify();
    }

    fn render_switch(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let switch = self.switch.as_ref()?;
        let p = cx.palette();
        let mut group = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(TARGET_GROUP_GAP);
        for (idx, label) in switch.options.iter().enumerate() {
            let lit = idx == switch.selected;
            let mut tile = div()
                .id(("forge-inputbar-switch", idx))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .h(TARGET_SIZE)
                .px(SWITCH_PAD_X)
                .rounded(TARGET_RADIUS)
                .cursor_pointer()
                .key_activated(p.text_primary)
                .on_click(cx.listener(move |this, _event, _window, cx| this.pick_switch(idx, cx)))
                .child(
                    div()
                        .font_family(cx.body_family())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(FONT_XXS)
                        .text_color(if lit { p.text_primary } else { p.text_faint })
                        .child(label.clone()),
                );
            if lit {
                tile = tile.bg(p.surface_overlay);
            }
            group = group.child(tile);
        }
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(COMPOSER_GAP)
                .child(group)
                .child(
                    div()
                        .flex_none()
                        .w(DIVIDER_WIDTH)
                        .h(DIVIDER_HEIGHT)
                        .bg(p.border_regular),
                ),
        )
    }

    fn toggle_emoji(&mut self, cx: &mut Context<Self>) {
        self.emoji_open = !self.emoji_open;
        cx.emit(InputBarEvent::EmojiToggled);
        cx.notify();
    }

    fn insert_emoji(&mut self, emoji: &'static str, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            let mut next = field.content().to_string();
            next.push_str(emoji);
            field.set_content(next, cx);
        });
        cx.notify();
    }

    fn render_target(
        &self,
        idx: usize,
        slot: TargetSlot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = cx.palette();
        let available = slot.available;
        let lit = slot.active && available;
        let letter_color = match (available, lit) {
            (false, _) => p.text_extreme_faint,
            (true, true) => slot.target.mark.color,
            (true, false) => p.text_faint,
        };

        let mut tile = div()
            .id(("forge-inputbar-target", idx))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .w(TARGET_SIZE)
            .h(TARGET_SIZE)
            .rounded(TARGET_RADIUS);
        if available {
            tile = tile
                .cursor_pointer()
                .key_activated(p.text_primary)
                .on_click(
                    cx.listener(move |this, _event, _window, cx| this.toggle_target(idx, cx)),
                );
        }
        tile = tile.child(
            div()
                .font_family(cx.body_family())
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(TARGET_LETTER_SIZE)
                .text_color(letter_color)
                .child(slot.target.mark.letter),
        );
        if lit {
            tile = tile.bg(p.surface_overlay);
        }
        tile
    }

    fn render_char_counter(&self, cx: &App) -> Option<impl IntoElement> {
        let limit = self.max_chars?;
        let count = self.char_count(cx);
        if count == 0 {
            return None;
        }
        let palette = cx.palette();
        let color = if count > limit {
            palette.danger
        } else {
            palette.text_faint
        };
        Some(
            div()
                .ml_auto()
                .font_family(cx.mono_family())
                .text_size(FONT_XXS)
                .text_color(color)
                .child(format!("{count}/{limit}")),
        )
    }

    fn render_hint(&self, glyph: &'static str, label: String, cx: &App) -> impl IntoElement {
        let color = cx.palette().text_faint;
        div()
            .flex()
            .items_center()
            .gap(HINT_GAP)
            .child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(color)
                    .child(glyph),
            )
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XXS)
                    .text_color(color)
                    .child(label),
            )
    }

    fn render_emoji_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let d = cx.density();

        let mut grid = div().flex().flex_wrap().gap(EMOJI_GAP);
        for (idx, &emoji) in EMOJIS.iter().enumerate() {
            grid = grid.child(
                div()
                    .id(("forge-inputbar-emoji", idx))
                    .flex()
                    .items_center()
                    .justify_center()
                    .py(spacing(Spacing::Xxs, d))
                    .px(spacing(Spacing::Xs, d))
                    .cursor_pointer()
                    .text_color(p.text_primary)
                    .font_family(cx.body_family())
                    .text_size(FONT_SM)
                    .hover(move |style| style.bg(p.surface_overlay))
                    .key_activated(p.text_primary)
                    .on_click(
                        cx.listener(move |this, _event, _window, cx| this.insert_emoji(emoji, cx)),
                    )
                    .child(emoji),
            );
        }

        div()
            .bg(p.shell)
            .border(BORDER_THIN)
            .border_color(p.border_regular)
            .rounded(radius(Radius::Md))
            .py(spacing(Spacing::Xs, d))
            .px(spacing(Spacing::Xs, d))
            .mb(EMOJI_PANEL_GAP)
            .child(
                div()
                    .id("forge-inputbar-emoji-grid")
                    .h(EMOJI_GRID_HEIGHT)
                    .track_scroll(&self.emoji_scroll)
                    .reveals_focus_in(&self.emoji_scroll)
                    .overflow_y_scroll()
                    .child(grid),
            )
    }
}

impl Render for InputBar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = cx.palette();
        let d = cx.density();

        let top_border = div().w_full().h(BORDER_THIN).bg(p.border_regular);

        let composer = self.render_composer(&p, d, cx);
        let hints = self.render_hints(d, cx);

        let emoji_panel = if self.emoji_open {
            Some(self.render_emoji_panel(cx))
        } else {
            None
        };

        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .py(spacing(Spacing::Sm, d))
            .px(WRAP_PAD_X)
            .bg(p.shell)
            .children(emoji_panel)
            .child(composer)
            .child(hints);

        div()
            .w_full()
            .flex()
            .flex_col()
            .child(top_border)
            .child(body)
    }
}

impl InputBar {
    fn render_composer(
        &self,
        p: &forge_components::ForgePalette,
        d: forge_components::Density,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let divider = div()
            .flex_none()
            .w(DIVIDER_WIDTH)
            .h(DIVIDER_HEIGHT)
            .bg(p.border_regular);

        let field = div().flex_1().overflow_hidden().child(self.field.clone());

        let emoji_toggle = div()
            .id("forge-inputbar-emoji-toggle")
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .key_activated(p.text_primary)
            .on_click(cx.listener(|this, _event, _window, cx| this.toggle_emoji(cx)))
            .child(icon(Icon::MoodSmile, GLYPH_SIZE, p.text_faint));

        let send = div()
            .id("forge-inputbar-send")
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .key_activated(p.text_primary)
            .on_click(cx.listener(|this, _event, _window, cx| this.emit_send(cx)))
            .child(icon(Icon::Send, GLYPH_SIZE, p.brand));

        let strip = self.targets.clone();
        let mut targets_group = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(TARGET_GROUP_GAP);
        for (idx, slot) in strip.into_iter().enumerate() {
            targets_group = targets_group.child(self.render_target(idx, slot, cx));
        }

        div()
            .flex()
            .items_center()
            .gap(COMPOSER_GAP)
            .py(spacing(Spacing::Xs, d))
            .px(spacing(Spacing::Sm, d))
            .bg(p.elevated)
            .border(BORDER_THIN)
            .border_color(p.border_input)
            .rounded(radius(Radius::Md))
            .child(targets_group)
            .child(divider)
            .children(self.render_switch(cx))
            .child(field)
            .child(emoji_toggle)
            .child(send)
    }

    fn render_hints(&self, d: forge_components::Density, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .pt(spacing(Spacing::Xs, d))
            .pr(spacing(Spacing::Xxs, d))
            .pl(spacing(Spacing::Xxs, d))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(HINT_ROW_GAP)
                    .child(self.render_hint("@", tr!("chat_composer_hint_mention"), cx))
                    .child(self.render_hint("!", tr!("chat_composer_hint_trigger"), cx))
                    .children(self.render_char_counter(cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::install_presentation;
    use forge_components::FORGE_DEFAULT;
    use forge_integration_presence::PlatformMark;
    use rstest::rstest;

    const TWITCH: &str = "twitch";
    const YOUTUBE: &str = "youtube";
    const KICK: &str = "kick";

    fn target(id: &'static str) -> SendTarget {
        SendTarget {
            id: SharedString::new_static(id),
            mark: PlatformMark {
                letter: SharedString::new_static("X"),
                color: FORGE_DEFAULT.brand,
            },
        }
    }

    fn strip(twitch: bool, youtube: bool, kick: bool) -> Vec<(SendTarget, bool)> {
        vec![
            (target(TWITCH), twitch),
            (target(YOUTUBE), youtube),
            (target(KICK), kick),
        ]
    }

    fn ids(raw: &[&'static str]) -> Vec<SharedString> {
        raw.iter().map(|id| SharedString::new_static(id)).collect()
    }

    fn with_bar<R>(
        cx: &mut gpui::TestAppContext,
        targets: Vec<(SendTarget, bool)>,
        f: impl FnOnce(&mut InputBar, &mut Window, &mut Context<InputBar>) -> R,
    ) -> R {
        install_presentation(cx);
        let window =
            cx.add_window(|_window, cx| InputBar::new("placeholder", cx).with_targets(targets));
        window
            .update(cx, |bar, window, cx| f(bar, window, cx))
            .unwrap()
    }

    mod effective_targets {
        use super::*;

        #[rstest]
        #[case::twitch_and_kick(strip(true, false, true), ids(&[TWITCH, KICK]))]
        #[case::youtube_only(strip(false, true, false), ids(&[YOUTUBE]))]
        #[case::none(strip(false, false, false), ids(&[]))]
        fn yield_selected_ids_in_strip_order(
            #[case] targets: Vec<(SendTarget, bool)>,
            #[case] expected: Vec<SharedString>,
        ) {
            let mut cx = gpui::TestAppContext::single();

            let effective = with_bar(&mut cx, targets, |bar, _window, _cx| {
                bar.effective_targets()
            });

            assert_eq!(effective, expected);
        }

        #[gpui::test]
        fn drop_unavailable_target(cx: &mut gpui::TestAppContext) {
            let effective = with_bar(cx, strip(true, true, true), |bar, _window, cx| {
                bar.set_available_targets(&ids(&[TWITCH, KICK]), cx);
                bar.effective_targets()
            });

            assert_eq!(effective, ids(&[TWITCH, KICK]));
        }

        #[gpui::test]
        fn regain_selected_target_coming_back(cx: &mut gpui::TestAppContext) {
            let effective = with_bar(cx, strip(true, true, true), |bar, _window, cx| {
                bar.set_available_targets(&ids(&[TWITCH]), cx);
                bar.set_available_targets(&ids(&[TWITCH, YOUTUBE]), cx);
                bar.effective_targets()
            });

            assert_eq!(effective, ids(&[TWITCH, YOUTUBE]));
        }
    }

    mod toggle_target {
        use super::*;

        #[rstest]
        #[case::once_deselects(1, ids(&[TWITCH, KICK]))]
        #[case::twice_restores(2, ids(&[TWITCH, YOUTUBE, KICK]))]
        fn flips_selection(#[case] toggles: usize, #[case] expected: Vec<SharedString>) {
            let mut cx = gpui::TestAppContext::single();

            let effective = with_bar(&mut cx, strip(true, true, true), |bar, _window, cx| {
                for _ in 0..toggles {
                    bar.toggle_target(1, cx);
                }
                bar.effective_targets()
            });

            assert_eq!(effective, expected);
        }

        #[gpui::test]
        fn index_past_strip_changes_nothing(cx: &mut gpui::TestAppContext) {
            let effective = with_bar(cx, strip(true, false, true), |bar, _window, cx| {
                bar.toggle_target(3, cx);
                bar.effective_targets()
            });

            assert_eq!(effective, ids(&[TWITCH, KICK]));
        }

        #[gpui::test]
        fn unavailable_target_keeps_selection_for_its_return(cx: &mut gpui::TestAppContext) {
            let effective = with_bar(cx, strip(true, true, true), |bar, _window, cx| {
                bar.set_available_targets(&ids(&[TWITCH, KICK]), cx);
                bar.toggle_target(1, cx);
                bar.set_available_targets(&ids(&[TWITCH, YOUTUBE, KICK]), cx);
                bar.effective_targets()
            });

            assert_eq!(effective, ids(&[TWITCH, YOUTUBE, KICK]));
        }
    }

    #[gpui::test]
    fn send_carries_available_selected_targets(cx: &mut gpui::TestAppContext) {
        install_presentation(cx);
        let window = cx.add_window(|_window, cx| {
            InputBar::new("placeholder", cx).with_targets(strip(true, true, true))
        });
        let bar = window.root(cx).unwrap();
        let sent = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = std::rc::Rc::clone(&sent);
        let _subscription = cx.update(|cx| {
            cx.subscribe(&bar, move |_, event: &InputBarEvent, _| {
                if let InputBarEvent::Send { targets, .. } = event {
                    sink.borrow_mut().push(targets.clone());
                }
            })
        });

        bar.update(cx, |bar, cx| {
            bar.set_available_targets(&ids(&[YOUTUBE]), cx);
            bar.emit_send(cx);
        });

        assert_eq!(*sent.borrow(), vec![ids(&[YOUTUBE])]);
    }

    #[rstest]
    #[case::padded("  hello  ", 5)]
    #[case::cyrillic("привіт", 6)]
    #[case::emoji("👋 hi", 4)]
    #[case::whitespace(" \t ", 0)]
    #[case::empty("", 0)]
    fn char_count_counts_characters_of_trimmed_text(#[case] text: &str, #[case] expected: usize) {
        let mut cx = gpui::TestAppContext::single();

        let count = with_bar(&mut cx, strip(true, true, true), |bar, _window, cx| {
            bar.field
                .update(cx, |field, cx| field.set_content(text, cx));
            bar.char_count(cx)
        });

        assert_eq!(count, expected);
    }

    fn me_bot(selected: usize) -> Option<InputBarSwitch> {
        Some(InputBarSwitch {
            options: vec!["Me".into(), "Bot".into()],
            selected,
        })
    }

    fn pick_on_switch(
        cx: &mut gpui::TestAppContext,
        switch: Option<InputBarSwitch>,
        picks: &[usize],
    ) -> (Vec<usize>, Option<InputBarSwitch>) {
        install_presentation(cx);
        let window = cx.add_window(|_window, cx| {
            InputBar::new("placeholder", cx).with_targets(strip(true, true, true))
        });
        let bar = window.root(cx).unwrap();
        let emitted = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let sink = std::rc::Rc::clone(&emitted);
        let _subscription = cx.update(|cx| {
            cx.subscribe(&bar, move |_, event: &InputBarEvent, _| {
                if let InputBarEvent::SwitchChanged(idx) = event {
                    sink.borrow_mut().push(*idx);
                }
            })
        });

        let state = bar.update(cx, |bar, cx| {
            bar.set_switch(switch, cx);
            for idx in picks {
                bar.pick_switch(*idx, cx);
            }
            bar.switch.clone()
        });

        let emitted = emitted.borrow().clone();
        (emitted, state)
    }

    mod switch {
        use super::*;

        #[gpui::test]
        fn pick_selects_option_reporting_its_index(cx: &mut gpui::TestAppContext) {
            let (emitted, state) = pick_on_switch(cx, me_bot(0), &[1, 0]);

            assert_eq!((emitted, state), (vec![1, 0], me_bot(0)));
        }

        #[rstest]
        #[case::already_selected(1)]
        #[case::past_end(2)]
        #[case::max_index(usize::MAX)]
        fn pick_reports_nothing(#[case] pick: usize) {
            let mut cx = gpui::TestAppContext::single();

            let (emitted, state) = pick_on_switch(&mut cx, me_bot(1), &[pick]);

            assert_eq!((emitted, state), (Vec::new(), me_bot(1)));
        }

        #[gpui::test]
        fn pick_without_switch_reports_nothing(cx: &mut gpui::TestAppContext) {
            let (emitted, state) = pick_on_switch(cx, None, &[0, 1]);

            assert_eq!((emitted, state), (Vec::new(), None));
        }
    }
}
