use gpui::{AppContext, Context, Entity, SharedString};

use crate::text_input::{InputEvent, TextInput, search_input, search_input_on_surface};

pub struct SearchState {
    field: Entity<TextInput>,
    typed: String,
    query: String,
}

impl SearchState {
    pub fn new<V: 'static>(cx: &mut Context<V>, placeholder: impl Into<SharedString>) -> Self {
        Self::from_field(cx.new(|cx| search_input(placeholder, cx)))
    }

    pub fn on_surface<V: 'static>(
        cx: &mut Context<V>,
        placeholder: impl Into<SharedString>,
    ) -> Self {
        Self::from_field(cx.new(|cx| search_input_on_surface(placeholder, cx)))
    }

    pub fn from_field(field: Entity<TextInput>) -> Self {
        Self {
            field,
            typed: String::new(),
            query: String::new(),
        }
    }

    pub fn field(&self) -> &Entity<TextInput> {
        &self.field
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn typed(&self) -> &str {
        &self.typed
    }

    pub fn is_empty(&self) -> bool {
        self.query.is_empty()
    }

    pub fn on_changed(&mut self, event: &InputEvent) -> bool {
        let InputEvent::Changed(text) = event else {
            return false;
        };
        self.typed = text.to_string();
        self.query = self.typed.trim().to_lowercase();
        true
    }

    pub fn matches(&self, hay: &str) -> bool {
        contains_folded(hay, &self.query)
    }

    pub fn clear<V: 'static>(&mut self, cx: &mut Context<V>) {
        self.typed.clear();
        self.query.clear();
        self.field.update(cx, |input, cx| input.set_content("", cx));
    }
}

pub fn contains_folded(hay: &str, folded_query: &str) -> bool {
    folded_query.is_empty() || hay.to_lowercase().contains(folded_query)
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, VisualTestContext};
    use rstest::rstest;

    use super::*;
    use crate::test_support::in_test_app;

    struct Host {
        search: SearchState,
    }

    impl gpui::Render for Host {
        fn render(
            &mut self,
            _window: &mut gpui::Window,
            _cx: &mut Context<Self>,
        ) -> impl gpui::IntoElement {
            gpui::div()
        }
    }

    fn mount(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        cx.add_window_view(|_window, cx| Host {
            search: SearchState::new(cx, "search"),
        })
    }

    fn typed(text: &str) -> InputEvent {
        InputEvent::Changed(SharedString::from(text.to_owned()))
    }

    fn after_typing<R>(
        cx: &mut TestAppContext,
        text: &str,
        read: impl FnOnce(&mut SearchState) -> R,
    ) -> R {
        let (host, vcx) = mount(cx);
        host.update(vcx, |host, _cx| {
            host.search.on_changed(&typed(text));
            read(&mut host.search)
        })
    }

    #[gpui::test]
    fn typed_query_reports_change(cx: &mut TestAppContext) {
        let (host, vcx) = mount(cx);

        let changed = host.update(vcx, |host, _cx| host.search.on_changed(&typed("  ЗіРКа ")));

        assert!(changed);
    }

    #[gpui::test]
    fn typed_query_is_trimmed_then_folded(cx: &mut TestAppContext) {
        let query = after_typing(cx, "  ЗіРКа ", |search| search.query().to_owned());

        assert_eq!(query, "зірка");
    }

    #[rstest]
    #[case::containing_query_in_other_case("Нова ЗІРКА сходить", true)]
    #[case::without_query("місяць", false)]
    fn folded_query_matches_text_containing_it(#[case] text: &'static str, #[case] expected: bool) {
        in_test_app(move |cx| {
            let matched = after_typing(cx, "  ЗіРКа ", |search| search.matches(text));

            assert_eq!(matched, expected);
        });
    }

    #[gpui::test]
    fn blank_query_is_empty(cx: &mut TestAppContext) {
        let empty = after_typing(cx, "   ", |search| search.is_empty());

        assert!(empty);
    }

    #[gpui::test]
    fn blank_query_matches_everything(cx: &mut TestAppContext) {
        let matched = after_typing(cx, "   ", |search| search.matches("anything"));

        assert!(matched);
    }

    #[rstest]
    #[case::submitted(InputEvent::Submitted("other".into()))]
    #[case::blurred(InputEvent::Blurred("other".into()))]
    #[case::cancelled(InputEvent::Cancelled)]
    fn non_change_event_keeps_query_reporting_no_change(#[case] event: InputEvent) {
        in_test_app(move |cx| {
            let outcome = after_typing(cx, "kept", |search| {
                (search.on_changed(&event), search.query().to_owned())
            });

            assert_eq!(outcome, (false, "kept".to_owned()));
        });
    }
}
