use forge_components::focus_inside_modal;
use forge_components::{
    ActivePresentation, Density, FONT_XS, ForgePalette, Icon, InputEvent, ModalSize, Spacing,
    TextInput, field_column, field_frame, ghost_button, icon, modal, modal_width, overlay,
    primary_button, spacing, tr,
};
use forge_transfer::{MIN_PASSPHRASE_CHARS, Passphrase};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, Subscription, Window, div,
    prelude::*, px,
};

#[derive(Clone, Copy, Debug)]
struct PassphraseCheck {
    too_short: bool,
    mismatch: bool,
    passphrase_entered: bool,
    confirmation_entered: bool,
}

impl PassphraseCheck {
    fn of(passphrase: &str, confirmation: &str) -> Self {
        Self {
            too_short: passphrase.chars().count() < MIN_PASSPHRASE_CHARS,
            mismatch: passphrase != confirmation,
            passphrase_entered: !passphrase.is_empty(),
            confirmation_entered: !confirmation.is_empty(),
        }
    }

    fn is_valid(self) -> bool {
        !self.too_short && !self.mismatch
    }

    fn shows_too_short(self) -> bool {
        self.passphrase_entered && self.too_short
    }

    fn shows_mismatch(self) -> bool {
        self.confirmation_entered && self.mismatch
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PassphrasePurpose {
    FullBackup,
    ScheduleSetup,
    ScheduleChange,
    ScheduleRenew,
}

impl PassphrasePurpose {
    fn title(self) -> String {
        match self {
            Self::FullBackup => tr!("settings_storage_passphrase_title"),
            Self::ScheduleSetup => tr!("backup_schedule_setup_title"),
            Self::ScheduleChange => tr!("backup_schedule_change_title"),
            Self::ScheduleRenew => tr!("backup_schedule_renew_title"),
        }
    }

    fn subtitle(self) -> String {
        match self {
            Self::FullBackup => tr!("settings_storage_passphrase_subtitle"),
            Self::ScheduleSetup => tr!("backup_schedule_setup_subtitle"),
            Self::ScheduleChange => tr!("backup_schedule_change_subtitle"),
            Self::ScheduleRenew => tr!("backup_schedule_renew_subtitle"),
        }
    }

    fn warning(self) -> String {
        match self {
            Self::FullBackup => tr!("settings_storage_passphrase_warning"),
            Self::ScheduleSetup => tr!("backup_schedule_setup_warning"),
            Self::ScheduleChange => tr!("backup_schedule_change_warning"),
            Self::ScheduleRenew => tr!("backup_schedule_renew_warning"),
        }
    }

    fn confirm_label(self) -> String {
        match self {
            Self::FullBackup => tr!("settings_storage_passphrase_confirm_btn"),
            Self::ScheduleSetup => tr!("backup_schedule_setup_confirm_btn"),
            Self::ScheduleChange => tr!("backup_schedule_change_confirm_btn"),
            Self::ScheduleRenew => tr!("backup_schedule_renew_confirm_btn"),
        }
    }

    fn new_passphrase_label(self) -> String {
        match self {
            Self::ScheduleChange => tr!("backup_schedule_change_new_label"),
            Self::FullBackup | Self::ScheduleSetup | Self::ScheduleRenew => {
                tr!("settings_storage_passphrase_label")
            }
        }
    }

    fn asks_current(self) -> bool {
        matches!(self, Self::ScheduleChange | Self::ScheduleRenew)
    }

    fn asks_new(self) -> bool {
        self != Self::ScheduleRenew
    }
}

pub(crate) enum BackupPassphraseEvent {
    Confirmed,
    Cancelled,
}

pub(crate) struct BackupPassphraseModal {
    purpose: PassphrasePurpose,
    current: Option<Entity<TextInput>>,
    current_error: Option<String>,
    working: bool,
    passphrase: Entity<TextInput>,
    confirmation: Entity<TextInput>,
    focus_pending: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<BackupPassphraseEvent> for BackupPassphraseModal {}

impl BackupPassphraseModal {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        Self::with_purpose(PassphrasePurpose::FullBackup, cx)
    }

    pub(crate) fn with_purpose(purpose: PassphrasePurpose, cx: &mut Context<Self>) -> Self {
        let current = purpose.asks_current().then(|| {
            cx.new(|cx| {
                TextInput::new(tr!("backup_schedule_change_current_placeholder"), cx)
                    .with_font_size(FONT_XS)
                    .plain()
                    .secure(true)
            })
        });
        let passphrase = cx.new(|cx| {
            TextInput::new(tr!("settings_storage_passphrase_placeholder"), cx)
                .with_font_size(FONT_XS)
                .plain()
                .secure(true)
        });
        let confirmation = cx.new(|cx| {
            TextInput::new(tr!("settings_storage_passphrase_confirm_placeholder"), cx)
                .with_font_size(FONT_XS)
                .plain()
                .secure(true)
        });
        let mut subs = vec![
            cx.subscribe(&passphrase, Self::on_field_event),
            cx.subscribe(&confirmation, Self::on_field_event),
        ];
        if let Some(current) = &current {
            subs.push(cx.subscribe(current, Self::on_field_event));
        }
        Self {
            purpose,
            current,
            current_error: None,
            working: false,
            passphrase,
            confirmation,
            focus_pending: true,
            _subs: subs,
        }
    }

    fn check(&self, cx: &Context<Self>) -> PassphraseCheck {
        PassphraseCheck::of(
            self.passphrase.read(cx).content(),
            self.confirmation.read(cx).content(),
        )
    }

    fn current_entered(&self, cx: &Context<Self>) -> bool {
        self.current
            .as_ref()
            .is_none_or(|current| !current.read(cx).content().is_empty())
    }

    fn ready(&self, cx: &Context<Self>) -> bool {
        !self.working
            && self.current_entered(cx)
            && (!self.purpose.asks_new() || self.check(cx).is_valid())
    }

    pub(crate) fn entered_passphrase(&self, cx: &Context<Self>) -> Option<Passphrase> {
        self.check(cx)
            .is_valid()
            .then(|| Passphrase::new(self.passphrase.read(cx).content().to_owned()))
    }

    pub(crate) fn entered_current(&self, cx: &Context<Self>) -> Option<Passphrase> {
        self.current
            .as_ref()
            .map(|current| current.read(cx).content().to_owned())
            .filter(|current| !current.is_empty())
            .map(Passphrase::new)
    }

    pub(crate) fn set_working(&mut self, working: bool, cx: &mut Context<Self>) {
        self.working = working;
        if working {
            self.current_error = None;
        }
        cx.notify();
    }

    pub(crate) fn reject_current(&mut self, cx: &mut Context<Self>) {
        self.working = false;
        self.current_error = Some(tr!("backup_schedule_change_wrong_current"));
        if let Some(current) = &self.current {
            current.update(cx, |input, cx| input.clear(cx));
        }
        self.focus_pending = true;
        cx.notify();
    }

    pub(crate) fn take_passphrase(&mut self, cx: &mut Context<Self>) -> Option<Passphrase> {
        if !self.check(cx).is_valid() {
            return None;
        }
        let entered = self.passphrase.read(cx).content().to_owned();
        self.passphrase.update(cx, |input, cx| input.clear(cx));
        self.confirmation.update(cx, |input, cx| input.clear(cx));
        cx.notify();
        Some(Passphrase::new(entered))
    }

    fn on_field_event(
        &mut self,
        field: Entity<TextInput>,
        event: &InputEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Cancelled => self.cancel(cx),
            InputEvent::Submitted(_) => self.confirm(cx),
            InputEvent::Changed(_) => {
                if self
                    .current
                    .as_ref()
                    .is_some_and(|current| *current == field)
                {
                    self.current_error = None;
                }
                cx.notify();
            }
            InputEvent::Blurred(_) => {}
        }
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.ready(cx) {
            cx.emit(BackupPassphraseEvent::Confirmed);
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        cx.emit(BackupPassphraseEvent::Cancelled);
    }

    fn warning(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        div()
            .w_full()
            .flex()
            .items_start()
            .gap(spacing(Spacing::Xs, density))
            .child(icon(Icon::AlertTriangle, FONT_XS, palette.warning))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.warning)
                    .child(self.purpose.warning()),
            )
            .into_any_element()
    }

    fn footer(
        &self,
        ready: bool,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .justify_end()
            .gap(spacing(Spacing::Xs, density))
            .child(ghost_button(tr!("common_cancel"), palette).on_click(
                "backup-passphrase-cancel",
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            ))
            .child(
                primary_button(self.purpose.confirm_label(), palette)
                    .busy(self.working)
                    .disabled(!ready)
                    .on_click(
                        "backup-passphrase-confirm",
                        cx.listener(|this, _: &ClickEvent, _, cx| this.confirm(cx)),
                    ),
            )
            .into_any_element()
    }
}

impl Render for BackupPassphraseModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();
        if self.focus_pending {
            self.focus_pending = false;
            let first = self.current.as_ref().unwrap_or(&self.passphrase);
            focus_inside_modal(window, cx, |window, cx| {
                first.update(cx, |input, cx| input.focus(window, cx))
            });
        }
        let check = self.check(cx);
        let ready = self.ready(cx);

        let too_short = tr!(
            "settings_storage_passphrase_too_short",
            min = MIN_PASSPHRASE_CHARS.to_string()
        );
        let mismatch = tr!("settings_storage_passphrase_mismatch");
        let hint = tr!(
            "settings_storage_passphrase_hint",
            min = MIN_PASSPHRASE_CHARS.to_string()
        );

        let current_field = self.current.as_ref().map(|current| {
            field_column(
                &palette,
                &tr!("backup_schedule_change_current_label"),
                None,
                self.current_error.as_deref(),
                field_frame(&palette, density)
                    .child(current.clone())
                    .into_any_element(),
                density,
                cx,
            )
        });
        let new_fields = self.purpose.asks_new().then(|| {
            [
                field_column(
                    &palette,
                    &self.purpose.new_passphrase_label(),
                    Some(hint.as_str()),
                    check.shows_too_short().then_some(too_short.as_str()),
                    field_frame(&palette, density)
                        .child(self.passphrase.clone())
                        .into_any_element(),
                    density,
                    cx,
                ),
                field_column(
                    &palette,
                    &tr!("settings_storage_passphrase_confirm_label"),
                    None,
                    check.shows_mismatch().then_some(mismatch.as_str()),
                    field_frame(&palette, density)
                        .child(self.confirmation.clone())
                        .into_any_element(),
                    density,
                    cx,
                ),
            ]
        });
        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Md, density))
            .child(self.warning(&palette, density, cx))
            .children(current_field)
            .children(new_fields.into_iter().flatten());

        let card = modal(self.purpose.title(), body, &palette)
            .header_icon(Icon::Lock, palette.brand)
            .subtitle(self.purpose.subtitle())
            .width(modal_width(ModalSize::Sm))
            .footer(self.footer(ready, &palette, density, cx))
            .on_close(
                "backup-passphrase-close",
                cx.listener(|this, _: &ClickEvent, _, cx| this.cancel(cx)),
            );

        let view = cx.entity();
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(overlay(card, &palette).on_dismiss(
                "backup-passphrase-scrim",
                move |_window, cx| {
                    view.update(cx, |this, cx| this.cancel(cx));
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::test_support::install_presentation;

    fn chars(c: char, n: usize) -> String {
        std::iter::repeat_n(c, n).collect()
    }

    impl BackupPassphraseModal {
        pub(crate) fn fill(
            &mut self,
            current: Option<&str>,
            passphrase: &str,
            confirmation: &str,
            cx: &mut Context<Self>,
        ) {
            if let (Some(field), Some(text)) = (&self.current, current) {
                let text = text.to_owned();
                field.update(cx, |input, cx| input.set_content(text, cx));
            }
            let (passphrase, confirmation) = (passphrase.to_owned(), confirmation.to_owned());
            self.passphrase
                .update(cx, |input, cx| input.set_content(passphrase, cx));
            self.confirmation
                .update(cx, |input, cx| input.set_content(confirmation, cx));
        }

        pub(crate) fn submit(&mut self, cx: &mut Context<Self>) {
            self.confirm(cx);
        }

        pub(crate) fn shown_current_error(&self) -> Option<String> {
            self.current_error.clone()
        }

        fn typed_current(&self, cx: &gpui::App) -> Option<String> {
            self.current
                .as_ref()
                .map(|current| current.read(cx).content().to_owned())
        }

        fn typed_passphrase(&self, cx: &gpui::App) -> String {
            self.passphrase.read(cx).content().to_owned()
        }
    }

    fn prompt(
        cx: &mut TestAppContext,
        purpose: PassphrasePurpose,
    ) -> Entity<BackupPassphraseModal> {
        install_presentation(cx);
        cx.update(|cx| cx.new(|cx| BackupPassphraseModal::with_purpose(purpose, cx)))
    }

    fn confirmations(
        cx: &mut TestAppContext,
        modal: &Entity<BackupPassphraseModal>,
    ) -> std::rc::Rc<std::cell::Cell<usize>> {
        let count = std::rc::Rc::new(std::cell::Cell::new(0));
        let seen = std::rc::Rc::clone(&count);
        cx.update(|cx| {
            cx.subscribe(modal, move |_, event: &BackupPassphraseEvent, _| {
                if matches!(event, BackupPassphraseEvent::Confirmed) {
                    seen.set(seen.get() + 1);
                }
            })
            .detach();
        });
        count
    }

    fn submitted(
        cx: &mut TestAppContext,
        purpose: PassphrasePurpose,
        current: Option<&str>,
        passphrase: &str,
    ) -> usize {
        let modal = prompt(cx, purpose);
        let confirmed = confirmations(cx, &modal);
        modal.update(cx, |modal, cx| {
            modal.fill(current, passphrase, passphrase, cx);
            modal.submit(cx);
        });
        cx.run_until_parked();
        confirmed.get()
    }

    mod change_prompt {
        use super::*;

        #[gpui::test]
        fn stays_unconfirmed_without_current_passphrase(cx: &mut TestAppContext) {
            let new = chars('n', MIN_PASSPHRASE_CHARS);

            let confirmed = submitted(cx, PassphrasePurpose::ScheduleChange, Some(""), &new);

            assert_eq!(confirmed, 0);
        }

        #[gpui::test]
        fn confirms_with_current_passphrase(cx: &mut TestAppContext) {
            let new = chars('n', MIN_PASSPHRASE_CHARS);

            let confirmed = submitted(
                cx,
                PassphrasePurpose::ScheduleChange,
                Some("old passphrase"),
                &new,
            );

            assert_eq!(confirmed, 1);
        }
    }

    mod renew_prompt {
        use super::*;

        #[gpui::test]
        fn stays_unconfirmed_without_current_passphrase(cx: &mut TestAppContext) {
            let confirmed = submitted(cx, PassphrasePurpose::ScheduleRenew, Some(""), "");

            assert_eq!(confirmed, 0);
        }

        #[gpui::test]
        fn confirms_on_current_passphrase_alone(cx: &mut TestAppContext) {
            let confirmed = submitted(
                cx,
                PassphrasePurpose::ScheduleRenew,
                Some("old passphrase"),
                "",
            );

            assert_eq!(confirmed, 1);
        }
    }

    mod setup_prompt {
        use super::*;

        #[gpui::test]
        fn asks_no_current_passphrase(cx: &mut TestAppContext) {
            let modal = prompt(cx, PassphrasePurpose::ScheduleSetup);

            let asks_current = modal.read_with(cx, |modal, cx| modal.typed_current(cx).is_some());

            assert!(!asks_current);
        }

        #[gpui::test]
        fn confirms_on_matching_passphrase(cx: &mut TestAppContext) {
            let new = chars('n', MIN_PASSPHRASE_CHARS);

            let confirmed = submitted(cx, PassphrasePurpose::ScheduleSetup, None, &new);

            assert_eq!(confirmed, 1);
        }
    }

    mod working_prompt {
        use super::*;

        #[gpui::test]
        fn ignores_confirm(cx: &mut TestAppContext) {
            let modal = prompt(cx, PassphrasePurpose::ScheduleSetup);
            let confirmed = confirmations(cx, &modal);
            let new = chars('n', MIN_PASSPHRASE_CHARS);

            modal.update(cx, |modal, cx| {
                modal.fill(None, &new, &new, cx);
                modal.set_working(true, cx);
                modal.submit(cx);
            });
            cx.run_until_parked();

            assert_eq!(confirmed.get(), 0);
        }
    }

    mod reject_current {
        use super::*;

        fn rejected(cx: &mut TestAppContext) -> (Entity<BackupPassphraseModal>, String) {
            let modal = prompt(cx, PassphrasePurpose::ScheduleChange);
            let new = chars('n', MIN_PASSPHRASE_CHARS);
            modal.update(cx, |modal, cx| {
                modal.fill(Some("wrong passphrase"), &new, &new, cx);
                modal.set_working(true, cx);
                modal.reject_current(cx);
            });
            cx.run_until_parked();
            (modal, new)
        }

        #[gpui::test]
        fn shows_error(cx: &mut TestAppContext) {
            let (modal, _) = rejected(cx);

            assert!(modal.read_with(cx, |modal, _| modal.shown_current_error().is_some()));
        }

        #[gpui::test]
        fn clears_current_field(cx: &mut TestAppContext) {
            let (modal, _) = rejected(cx);

            let current = modal.read_with(cx, |modal, cx| modal.typed_current(cx));

            assert_eq!(current, Some(String::new()));
        }

        #[gpui::test]
        fn keeps_new_passphrase(cx: &mut TestAppContext) {
            let (modal, new) = rejected(cx);

            let passphrase = modal.read_with(cx, |modal, cx| modal.typed_passphrase(cx));

            assert_eq!(passphrase, new);
        }

        #[gpui::test]
        fn leaves_modal_not_ready(cx: &mut TestAppContext) {
            let (modal, _) = rejected(cx);

            let ready = modal.update(cx, |modal, cx| modal.ready(cx));

            assert!(!ready);
        }
    }

    mod current_error {
        use super::*;

        #[gpui::test]
        fn clears_when_current_passphrase_edited(cx: &mut TestAppContext) {
            let modal = prompt(cx, PassphrasePurpose::ScheduleChange);
            modal.update(cx, |modal, cx| modal.reject_current(cx));

            let current = modal.read_with(cx, |modal, _| modal.current.clone().unwrap());
            current.update(cx, |_, cx| cx.emit(InputEvent::Changed("o".into())));
            cx.run_until_parked();

            assert_eq!(
                modal.read_with(cx, |modal, _| modal.shown_current_error()),
                None
            );
        }

        #[gpui::test]
        fn stays_when_new_passphrase_edited(cx: &mut TestAppContext) {
            let modal = prompt(cx, PassphrasePurpose::ScheduleChange);
            modal.update(cx, |modal, cx| modal.reject_current(cx));

            let passphrase = modal.read_with(cx, |modal, _| modal.passphrase.clone());
            passphrase.update(cx, |_, cx| cx.emit(InputEvent::Changed("n".into())));
            cx.run_until_parked();

            assert!(
                modal
                    .read_with(cx, |modal, _| modal.shown_current_error())
                    .is_some()
            );
        }
    }

    mod passphrase_check {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::at_minimum(chars('a', MIN_PASSPHRASE_CHARS))]
        #[case::cyrillic_at_minimum(chars('ж', MIN_PASSPHRASE_CHARS))]
        fn accepts_matching_passphrase(#[case] passphrase: String) {
            assert!(PassphraseCheck::of(&passphrase, &passphrase).is_valid());
        }

        #[rstest]
        #[case::below_minimum(chars('a', MIN_PASSPHRASE_CHARS - 1), chars('a', MIN_PASSPHRASE_CHARS - 1))]
        #[case::cyrillic_below_minimum(chars('ж', MIN_PASSPHRASE_CHARS - 1), chars('ж', MIN_PASSPHRASE_CHARS - 1))]
        #[case::mismatched(chars('a', MIN_PASSPHRASE_CHARS), chars('b', MIN_PASSPHRASE_CHARS))]
        #[case::empty_confirmation(chars('a', MIN_PASSPHRASE_CHARS), String::new())]
        #[case::empty_passphrase(String::new(), String::new())]
        fn rejects(#[case] passphrase: String, #[case] confirmation: String) {
            assert!(!PassphraseCheck::of(&passphrase, &confirmation).is_valid());
        }

        #[test]
        fn shows_too_short_below_minimum() {
            let below = chars('a', MIN_PASSPHRASE_CHARS - 1);

            assert!(PassphraseCheck::of(&below, &below).shows_too_short());
        }

        #[test]
        fn hides_too_short_for_empty_passphrase() {
            assert!(!PassphraseCheck::of("", "").shows_too_short());
        }

        #[test]
        fn shows_mismatch_for_different_confirmation() {
            let check = PassphraseCheck::of(
                &chars('a', MIN_PASSPHRASE_CHARS),
                &chars('b', MIN_PASSPHRASE_CHARS),
            );

            assert!(check.shows_mismatch());
        }

        #[test]
        fn hides_mismatch_for_empty_confirmation() {
            let check = PassphraseCheck::of(&chars('a', MIN_PASSPHRASE_CHARS), "");

            assert!(!check.shows_mismatch());
        }
    }
}
