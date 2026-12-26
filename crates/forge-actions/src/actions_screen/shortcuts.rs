use super::*;
use forge_ui_base::ScreenShortcuts;

impl ScreenActionsView {
    fn has_open_modal(&self, cx: &App) -> bool {
        self.screen_modal_open(cx) || self.editor.read(cx).has_open_modal()
    }
}

impl ScreenShortcuts for ScreenActionsView {
    fn save_shortcut(&mut self, cx: &mut Context<Self>) {
        if self
            .editor
            .update(cx, |editor, cx| editor.save_open_form(cx))
        {
            return;
        }
        let Some(form) = self
            .modals
            .action_form
            .as_ref()
            .map(|host| host.view.clone())
        else {
            return;
        };
        if form.read(cx).ready(cx) {
            form.update(cx, |form, cx| form.submit(cx));
        }
    }

    fn run_shortcut(&mut self, cx: &mut Context<Self>) {
        if self.has_open_modal(cx) {
            return;
        }
        self.editor
            .update(cx, |editor, cx| editor.start_test_run(cx));
    }

    fn new_action_shortcut(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.has_open_modal(cx) {
            return;
        }
        self.open_action_form(None, cx);
    }
}
