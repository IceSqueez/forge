use gpui::{App, Context};

use super::{ActionEditor, AddTriggerStage};
use forge_form_kit::{ChoiceOptions, distinct_keys, resolve_options, watch_option_changes};

impl ActionEditor {
    fn option_keys(&self, cx: &App) -> Vec<String> {
        let trigger_fill = match self.modals.add_trigger.as_ref() {
            Some(AddTriggerStage::Fill(host)) => host.form.read(cx).option_keys(cx),
            _ => Vec::new(),
        };
        distinct_keys(self.choices.option_keys.iter().chain(&trigger_fill))
    }

    pub(super) fn start_option_choices(&mut self, cx: &mut Context<Self>) {
        self.refresh_trigger_fill_choices(cx);
        self.choices._option_watch = watch_option_changes(
            &self.choices.builtins,
            self.option_keys(cx),
            Self::reload_option_choices,
            cx,
        );
        self.reload_option_choices(cx);
    }

    fn reload_option_choices(&mut self, cx: &mut Context<Self>) {
        let keys = self.option_keys(cx);
        if keys.is_empty() {
            return;
        }
        let builtins = self.choices.builtins.clone();
        let ticket = self.choices.option_choices_gen.next();
        forge_ui_base::run_async(
            &self.deps.rt_handle,
            resolve_options(builtins, keys),
            move |this, options, cx| {
                if this.choices.option_choices_gen.is_current(ticket) {
                    this.apply_option_choices(options, cx);
                }
            },
            cx,
        );
    }

    fn apply_option_choices(&mut self, options: ChoiceOptions, cx: &mut Context<Self>) {
        self.choices.integration_options.extend(options);
        self.choices
            .select_options
            .extend(self.choices.integration_options.clone());
        self.refresh_trigger_fill_choices(cx);
        if let Some(form) = self.modals.sub_form.clone() {
            let merged = self.choices.select_options.clone();
            form.update(cx, |form, cx| form.apply_options(&merged, cx));
        }
        cx.notify();
    }

    fn refresh_trigger_fill_choices(&self, cx: &mut Context<Self>) {
        if let Some(AddTriggerStage::Fill(host)) = self.modals.add_trigger.as_ref() {
            let options = &self.choices.integration_options;
            host.form
                .update(cx, |form, cx| form.refresh_choices(options, cx));
        }
    }
}
