use std::sync::Arc;

use forge_audio::{AudioRoute, AudioSink};
use forge_components::{
    ActivePresentation, Density, FONT_SM, FONT_XS, ForgePalette, Icon, SettingRow, Spacing,
    drive_overlay_focus, dropdown, dropdown_list, dropdown_row, ghost_button_with_icon, icon,
    segment, segmented, setting_block, setting_choice_trigger, setting_row, setting_rows, spacing,
    tr,
};
use forge_overlay_delivery::OverlayServiceHandle;
use forge_storage::{OverlayId, OverlayRepo, SettingsRepo};
use gpui::{
    AnyElement, App, ClickEvent, Context, FocusHandle, SharedString, Window, div, prelude::*, px,
};

use crate::settings_audio::test_tone;
use forge_audio_screens::audio_failure;
use forge_host::{
    AppliedRoutes, AudioDomain, AudioRouter, RouteFallback, RoutePlan, load_audio_routes,
    plan_route, resolve_destination, set_destination, set_route,
};
use forge_ui_base::Loadable;
use forge_ui_base::RepoFailure;
use forge_ui_base::{LoadNotice, NoticeWidth, load_notice};

const ROUTE_LOCAL_KEY: &str = "settings_audio_route_local";
const ROUTE_OVERLAY_KEY: &str = "settings_audio_route_overlay";
const ROUTE_BOTH_KEY: &str = "settings_audio_route_both";
const EVERY_ROUTE: [(AudioRoute, &str); 3] = [
    (AudioRoute::Local, ROUTE_LOCAL_KEY),
    (AudioRoute::Overlay, ROUTE_OVERLAY_KEY),
    (AudioRoute::Both, ROUTE_BOTH_KEY),
];

const SINGLE_PAGE: usize = 1;

struct OverlayChoice {
    id: OverlayId,
    name: String,
}

struct Loaded {
    speech: AudioRoute,
    clips: AudioRoute,
    destination: Option<OverlayId>,
    choices: Vec<OverlayChoice>,
    speech_plan: RoutePlan,
    clips_plan: RoutePlan,
}

struct InEffect {
    speech: RoutePlan,
    clips: RoutePlan,
}

pub(crate) struct SettingsAudioRoutingView {
    settings: Arc<dyn SettingsRepo>,
    overlays: Arc<dyn OverlayRepo>,
    overlay_service: OverlayServiceHandle,
    rt_handle: tokio::runtime::Handle,
    speech_sink: Arc<dyn AudioSink>,
    router: Arc<AudioRouter>,
    server_available: bool,
    routes_load: Loadable<()>,
    speech: AudioRoute,
    clips: AudioRoute,
    destination: Option<OverlayId>,
    choices: Vec<OverlayChoice>,
    connected_pages: Option<usize>,
    pages_gen: forge_ui_base::Generation,
    apply_gen: forge_ui_base::Generation,
    in_effect: Option<InEffect>,
    picker_open: bool,
    overlay_focus: FocusHandle,
    focus_restore: Option<FocusHandle>,
    persist_error: Option<String>,
    testing: bool,
    test_error: Option<String>,
}

impl SettingsAudioRoutingView {
    pub(crate) fn new(
        settings: Arc<dyn SettingsRepo>,
        overlays: Arc<dyn OverlayRepo>,
        overlay_service: OverlayServiceHandle,
        rt_handle: tokio::runtime::Handle,
        router: Arc<AudioRouter>,
        server_available: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            settings,
            overlays,
            overlay_service,
            rt_handle,
            speech_sink: router.speech_sink(),
            router,
            server_available,
            routes_load: Loadable::Loading,
            speech: AudioRoute::default(),
            clips: AudioRoute::default(),
            destination: None,
            choices: Vec::new(),
            connected_pages: None,
            pages_gen: forge_ui_base::Generation::default(),
            apply_gen: forge_ui_base::Generation::default(),
            in_effect: None,
            picker_open: false,
            overlay_focus: cx.focus_handle(),
            focus_restore: None,
            persist_error: None,
            testing: false,
            test_error: None,
        };
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        forge_ui_base::run_async(
            &self.rt_handle,
            load_routing(
                Arc::clone(&self.settings),
                Arc::clone(&self.overlays),
                self.server_available,
            ),
            |this, result, cx| this.apply_loaded(result, cx),
            cx,
        );
    }

    fn apply_loaded(&mut self, result: Result<Loaded, RepoFailure>, cx: &mut Context<Self>) {
        match result {
            Ok(loaded) => {
                self.routes_load = Loadable::Loaded(());
                self.speech = loaded.speech;
                self.clips = loaded.clips;
                self.destination = loaded.destination;
                self.choices = loaded.choices;
                self.in_effect = Some(InEffect {
                    speech: loaded.speech_plan,
                    clips: loaded.clips_plan,
                });
                self.count_pages(cx);
            }
            Err(message) => {
                tracing::warn!(error = %message, "failed to read the audio routing settings");
                self.routes_load = Loadable::Failed(message);
            }
        }
        cx.notify();
    }

    fn choose_route(&mut self, domain: AudioDomain, route: AudioRoute, cx: &mut Context<Self>) {
        match domain {
            AudioDomain::Speech => self.speech = route,
            AudioDomain::Clips => self.clips = route,
        }
        self.persist_error = None;
        let settings = Arc::clone(&self.settings);
        let router = Arc::clone(&self.router);
        let ticket = self.apply_gen.next();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                set_route(settings.as_ref(), domain, route)
                    .await
                    .map_err(RepoFailure::from)?;
                Ok(router.apply().await)
            },
            move |this, result, cx| this.settle_apply(ticket, result, cx),
            cx,
        );
        cx.notify();
    }

    fn choose_destination(&mut self, destination: Option<OverlayId>, cx: &mut Context<Self>) {
        self.destination = destination.clone();
        self.picker_open = false;
        self.persist_error = None;
        self.connected_pages = None;
        self.count_pages(cx);
        let settings = Arc::clone(&self.settings);
        let router = Arc::clone(&self.router);
        let ticket = self.apply_gen.next();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move {
                set_destination(settings.as_ref(), destination.as_ref())
                    .await
                    .map_err(RepoFailure::from)?;
                Ok(router.apply().await)
            },
            move |this, result, cx| this.settle_apply(ticket, result, cx),
            cx,
        );
        cx.notify();
    }

    fn count_pages(&mut self, cx: &mut Context<Self>) {
        let ticket = self.pages_gen.next();
        let Some(id) = self.destination.clone() else {
            self.connected_pages = None;
            cx.notify();
            return;
        };
        let service = self.overlay_service.clone();
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { service.receivers(&id).await.sources },
            move |this, sources, cx| {
                if this.pages_gen.is_current(ticket) {
                    this.connected_pages = Some(sources);
                    cx.notify();
                }
            },
            cx,
        );
    }

    fn settle_apply(
        &mut self,
        ticket: u64,
        result: Result<Option<AppliedRoutes>, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        if result.is_err() || self.apply_gen.is_current(ticket) {
            self.apply_persisted(result, cx);
        }
    }

    fn apply_persisted(
        &mut self,
        result: Result<Option<AppliedRoutes>, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(Some(applied)) => {
                self.in_effect = Some(InEffect {
                    speech: applied.speech,
                    clips: applied.clips,
                });
            }
            Ok(None) => return,
            Err(message) => {
                tracing::warn!(error = %message, "failed to persist an audio routing setting");
                self.persist_error = Some(message.text());
            }
        }
        cx.notify();
    }

    fn test_on_overlay(&mut self, cx: &mut Context<Self>) {
        if self.testing {
            return;
        }
        self.testing = true;
        self.test_error = None;
        let sink = Arc::clone(&self.speech_sink);
        forge_ui_base::run_async(
            &self.rt_handle,
            async move { sink.play(test_tone()).await.map_err(audio_failure) },
            |this, result, cx| this.apply_tested(result, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_tested(&mut self, result: Result<(), RepoFailure>, cx: &mut Context<Self>) {
        self.testing = false;
        if let Err(message) = result {
            tracing::warn!(error = %message, "the audio overlay test tone did not play");
            self.test_error = Some(message.text());
        }
        self.count_pages(cx);
        cx.notify();
    }

    fn toggle_picker(&mut self, cx: &mut Context<Self>) {
        self.picker_open = !self.picker_open;
        cx.notify();
    }

    fn close_picker(&mut self, cx: &mut Context<Self>) {
        if self.picker_open {
            self.picker_open = false;
            cx.notify();
        }
    }

    fn destination_label(&self) -> SharedString {
        let Some(id) = &self.destination else {
            return tr!("settings_audio_routing_destination_none").into();
        };
        self.choices
            .iter()
            .find(|choice| &choice.id == id)
            .map(|choice| SharedString::from(choice.name.clone()))
            .unwrap_or_else(|| SharedString::from(id.as_str().to_owned()))
    }

    fn route_control(
        &self,
        domain: AudioDomain,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let current = match domain {
            AudioDomain::Speech => self.speech,
            AudioDomain::Clips => self.clips,
        };
        let group = match domain {
            AudioDomain::Speech => "settings-audio-route-speech",
            AudioDomain::Clips => "settings-audio-route-clips",
        };
        let segments = EVERY_ROUTE
            .into_iter()
            .enumerate()
            .map(|(idx, (route, key))| {
                segment(
                    (group, idx),
                    tr!(key),
                    current == route,
                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.choose_route(domain, route, cx)
                    }),
                )
            })
            .collect();
        segmented(segments, palette)
    }

    fn destination_section(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(text) = no_overlays_text(&self.choices) {
            return div()
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(palette.text_muted)
                .child(text)
                .into_any_element();
        }

        let trigger = setting_choice_trigger(
            "settings-audio-destination-trigger",
            self.destination_label(),
            palette,
            cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_picker(cx)),
            density,
            cx,
        );

        let mut field = div().relative().flex_1().min_w(px(0.0)).child(trigger);
        if self.picker_open {
            field = field.child(self.picker_overlay(palette, cx));
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(spacing(Spacing::Sm, density))
                    .child(field)
                    .child(self.test_button(palette, cx)),
            )
            .children(self.pages_section(palette, density, cx))
            .into_any_element()
    }

    fn pages_section(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> Option<impl IntoElement> {
        let connected = self.connected_pages?;
        let mut column = div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xxs, density))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_muted)
                    .child(connected_pages_text(connected)),
            );
        if let Some(warning) = duplicate_pages_text(connected) {
            column = column.child(
                div()
                    .flex()
                    .flex_row()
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
                            .child(warning),
                    ),
            );
        }
        Some(column)
    }

    fn test_button(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> impl IntoElement {
        let label = if self.testing {
            tr!("settings_audio_routing_testing")
        } else {
            tr!("settings_audio_routing_test")
        };
        ghost_button_with_icon(Icon::PlayerPlay, label, palette)
            .disabled(self.testing)
            .on_click(
                "settings-audio-routing-test",
                cx.listener(|this, _: &ClickEvent, _, cx| this.test_on_overlay(cx)),
            )
    }

    fn picker_overlay(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let mut panel =
            dropdown_list("settings-audio-destination-list", palette).child(self.picker_entry(
                0,
                tr!("settings_audio_routing_destination_none").into(),
                self.destination.is_none(),
                None,
                palette,
                cx,
            ));
        for (idx, choice) in self.choices.iter().enumerate() {
            let selected = self.destination.as_ref() == Some(&choice.id);
            panel = panel.child(self.picker_entry(
                idx + 1,
                choice.name.clone().into(),
                selected,
                Some(choice.id.clone()),
                palette,
                cx,
            ));
        }

        let view = cx.entity();
        dropdown(panel)
            .dismiss_on_escape(&self.overlay_focus)
            .on_dismiss(move |_window, cx| {
                view.update(cx, |this, cx| this.close_picker(cx));
            })
            .into_any_element()
    }

    fn picker_entry(
        &self,
        idx: usize,
        label: SharedString,
        selected: bool,
        target: Option<OverlayId>,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        dropdown_row(("settings-audio-destination", idx), label, palette)
            .current(selected)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.choose_destination(target.clone(), cx)
            }))
    }

    fn in_effect_row(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> Option<SettingRow> {
        let in_effect = self.in_effect.as_ref()?;
        let lines = div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xxs, density))
            .child(self.in_effect_line(
                tr!("settings_audio_routing_speech_label"),
                &in_effect.speech,
                palette,
                density,
                cx,
            ))
            .child(self.in_effect_line(
                tr!("settings_audio_routing_clips_label"),
                &in_effect.clips,
                palette,
                density,
                cx,
            ));
        Some(
            setting_row(
                tr!("settings_audio_routing_in_effect"),
                None,
                lines,
                palette,
                density,
            )
            .stacked(),
        )
    }

    fn in_effect_line(
        &self,
        label: String,
        plan: &RoutePlan,
        palette: &ForgePalette,
        density: Density,
        cx: &App,
    ) -> impl IntoElement {
        let value = in_effect_text(plan);
        let tone = match plan.fallback {
            Some(_) => palette.warning,
            None => palette.text_secondary,
        };
        div()
            .flex()
            .flex_row()
            .items_baseline()
            .gap(spacing(Spacing::Sm, density))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_muted)
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(tone)
                    .child(value),
            )
    }

    fn error_text(
        &self,
        key: &'static str,
        message: &str,
        palette: &ForgePalette,
        cx: &App,
    ) -> impl IntoElement {
        div()
            .font_family(cx.body_family())
            .text_size(FONT_SM)
            .text_color(palette.danger)
            .child(tr!(key, error = message))
    }
}

impl Render for SettingsAudioRoutingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drive_overlay_focus(
            self.picker_open,
            &self.overlay_focus,
            &mut self.focus_restore,
            window,
            cx,
        );

        let palette = cx.palette();
        let density = cx.density();

        let mut content = div().flex().flex_col().gap(spacing(Spacing::Xs, density));

        let notice = load_notice(
            &self.routes_load,
            LoadNotice {
                id: "settings-audio-routing-load",
                loading: tr!("settings_audio_routing_loading"),
                width: NoticeWidth::Pane,
            },
            cx.listener(|this, _: &ClickEvent, _, cx| {
                this.routes_load = Loadable::Loading;
                this.load(cx);
                cx.notify();
            }),
            &palette,
            density,
            cx,
        );
        if let Some(notice) = notice {
            content = content.child(notice);
        } else {
            let rows = setting_rows(&palette)
                .row(setting_row(
                    tr!("settings_audio_routing_speech_label"),
                    Some(tr!("settings_audio_routing_speech_hint").into()),
                    self.route_control(AudioDomain::Speech, &palette, cx),
                    &palette,
                    density,
                ))
                .row(setting_row(
                    tr!("settings_audio_routing_clips_label"),
                    Some(tr!("settings_audio_routing_clips_hint").into()),
                    self.route_control(AudioDomain::Clips, &palette, cx),
                    &palette,
                    density,
                ))
                .row(
                    setting_row(
                        tr!("settings_audio_routing_destination"),
                        None,
                        self.destination_section(&palette, density, cx),
                        &palette,
                        density,
                    )
                    .stacked(),
                )
                .rows(
                    self.in_effect_row(&palette, density, cx)
                        .map(IntoElement::into_any_element),
                )
                .in_card(&palette);
            content = content.child(rows);

            if let Some(message) = &self.test_error {
                content = content.child(self.error_text(
                    "settings_audio_routing_test_error",
                    message,
                    &palette,
                    cx,
                ));
            }
            if let Some(message) = &self.persist_error {
                content = content.child(self.error_text(
                    "settings_audio_routing_persist_error",
                    message,
                    &palette,
                    cx,
                ));
            }
        }

        setting_block(
            tr!("settings_audio_routing_title"),
            None,
            content,
            &palette,
            density,
            cx,
        )
    }
}

fn in_effect_text(plan: &RoutePlan) -> String {
    match plan.fallback {
        Some(fallback) => tr!(
            "settings_audio_routing_in_effect_fallback",
            route = route_label(plan.route),
            reason = fallback_label(fallback)
        ),
        None => route_label(plan.route),
    }
}

fn no_overlays_text(choices: &[OverlayChoice]) -> Option<String> {
    choices
        .is_empty()
        .then(|| tr!("settings_audio_routing_no_overlays"))
}

fn connected_pages_text(connected: usize) -> String {
    if connected == 0 {
        return tr!("settings_audio_routing_pages_none");
    }
    tr!(
        "settings_audio_routing_pages_connected",
        count = i64::try_from(connected).unwrap_or(i64::MAX)
    )
}

fn duplicate_pages_text(connected: usize) -> Option<String> {
    (connected > SINGLE_PAGE).then(|| {
        tr!(
            "settings_audio_routing_pages_duplicate",
            count = i64::try_from(connected).unwrap_or(i64::MAX)
        )
    })
}

fn fallback_label(fallback: RouteFallback) -> String {
    tr!(match fallback {
        RouteFallback::NoDestinationChosen => "settings_audio_routing_fallback_unchosen",
        RouteFallback::ServerUnavailable => "settings_audio_routing_fallback_server_off",
        RouteFallback::DestinationUnreadable => "settings_audio_routing_fallback_unreadable",
        RouteFallback::DestinationNotFound => "settings_audio_routing_fallback_missing",
    })
}

fn route_label(route: AudioRoute) -> String {
    tr!(match route {
        AudioRoute::Local => ROUTE_LOCAL_KEY,
        AudioRoute::Overlay => ROUTE_OVERLAY_KEY,
        AudioRoute::Both => ROUTE_BOTH_KEY,
    })
}

async fn load_routing(
    settings: Arc<dyn SettingsRepo>,
    overlays: Arc<dyn OverlayRepo>,
    server_available: bool,
) -> Result<Loaded, RepoFailure> {
    let routes = load_audio_routes(settings.as_ref()).await;
    let choices = overlays
        .list()
        .await
        .map_err(RepoFailure::from)?
        .into_iter()
        .map(|definition| OverlayChoice {
            id: definition.id,
            name: definition.display_name,
        })
        .collect();
    let destination = resolve_destination(
        overlays.as_ref(),
        server_available,
        routes.destination.as_ref(),
    )
    .await;
    Ok(Loaded {
        speech_plan: plan_route(routes.speech, &destination),
        clips_plan: plan_route(routes.clips, &destination),
        speech: routes.speech,
        clips: routes.clips,
        destination: routes.destination,
        choices,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use forge_overlay::kinds::alert::KIND_ID as ALERT_OVERLAY_KIND;
    use forge_overlay::kinds::blank::KIND_ID as BLANK_OVERLAY_KIND;
    use forge_storage::settings::core_settings::AUDIO_OVERLAY_ID;
    use forge_storage::{Language, MockOverlayRepo, StorageError};

    use forge_host::SPEECH_ROUTE;

    use rstest::rstest;

    use super::*;
    use crate::test_support::install_language;
    use crate::test_support::{
        NoOverlayPages, NullEventLogRepo, RecordingSink, StubOverlays, audio_router_playing_on,
        overlay_named, test_backend,
    };

    const CHOSEN: &str = "stage-audio";

    const EVERY_FALLBACK: [RouteFallback; 4] = [
        RouteFallback::NoDestinationChosen,
        RouteFallback::ServerUnavailable,
        RouteFallback::DestinationUnreadable,
        RouteFallback::DestinationNotFound,
    ];

    fn reads_as_a_raw_key(text: &str) -> bool {
        text.starts_with("settings_audio_")
    }

    fn without_digits(text: &str) -> String {
        text.chars().filter(|c| !c.is_ascii_digit()).collect()
    }

    fn catalog(listed: Vec<forge_storage::OverlayDefinition>) -> Arc<dyn OverlayRepo> {
        let mut repo = MockOverlayRepo::new();
        let held = listed.clone();
        repo.expect_list().returning(move || Ok(held.clone()));
        repo.expect_get().returning(move |id| {
            Ok(listed
                .iter()
                .find(|definition| &definition.id == id)
                .cloned())
        });
        Arc::new(repo)
    }

    mod route_label {
        use super::*;

        #[rstest]
        #[case::local(AudioRoute::Local)]
        #[case::overlay(AudioRoute::Overlay)]
        #[case::both(AudioRoute::Both)]
        fn reads_from_catalog(#[case] route: AudioRoute) {
            install_language(Language::En);

            let label = route_label(route);

            assert!(
                label != route.as_str() && !reads_as_a_raw_key(&label),
                "{label}"
            );
        }

        #[test]
        fn distinct_per_route() {
            install_language(Language::En);

            let labels: BTreeSet<String> =
                [AudioRoute::Local, AudioRoute::Overlay, AudioRoute::Both]
                    .into_iter()
                    .map(route_label)
                    .collect();

            assert_eq!(labels.len(), 3);
        }
    }

    mod fallback_label {
        use super::*;

        #[rstest]
        #[case::no_destination(RouteFallback::NoDestinationChosen)]
        #[case::server_unavailable(RouteFallback::ServerUnavailable)]
        #[case::destination_unreadable(RouteFallback::DestinationUnreadable)]
        #[case::destination_not_found(RouteFallback::DestinationNotFound)]
        fn reads_in_user_language(#[case] fallback: RouteFallback) {
            install_language(Language::Uk);

            let reason = fallback_label(fallback);

            assert!(
                !reads_as_a_raw_key(&reason) && reason != fallback.to_string(),
                "{reason}"
            );
        }

        #[test]
        fn distinct_per_fallback() {
            install_language(Language::Uk);

            let reasons: BTreeSet<String> =
                EVERY_FALLBACK.into_iter().map(fallback_label).collect();

            assert_eq!(reasons.len(), EVERY_FALLBACK.len());
        }
    }

    mod in_effect_text {
        use super::*;

        fn fell_back() -> RoutePlan {
            RoutePlan {
                route: AudioRoute::Local,
                destination: None,
                fallback: Some(RouteFallback::ServerUnavailable),
            }
        }

        #[test]
        fn standing_plan_names_only_route() {
            install_language(Language::En);
            let standing = RoutePlan {
                route: AudioRoute::Overlay,
                destination: Some(OverlayId::new(CHOSEN)),
                fallback: None,
            };

            assert_eq!(in_effect_text(&standing), route_label(AudioRoute::Overlay));
        }

        #[test]
        fn fallback_names_playing_route() {
            install_language(Language::En);

            let line = in_effect_text(&fell_back());

            assert!(line.contains(&route_label(AudioRoute::Local)), "{line}");
        }

        #[test]
        fn fallback_names_reason() {
            install_language(Language::En);

            let line = in_effect_text(&fell_back());

            assert!(
                line.contains(&fallback_label(RouteFallback::ServerUnavailable)),
                "{line}"
            );
        }
    }

    mod no_overlays_text {
        use super::*;

        #[test]
        fn empty_picker_shows_note() {
            install_language(Language::En);

            let note = no_overlays_text(&[]);

            assert!(
                note.as_deref()
                    .is_some_and(|note| !reads_as_a_raw_key(note)),
                "{note:?}"
            );
        }

        #[test]
        fn offered_overlay_hides_note() {
            install_language(Language::En);
            let offered = [OverlayChoice {
                id: OverlayId::new(CHOSEN),
                name: "Stage audio".to_owned(),
            }];

            assert_eq!(no_overlays_text(&offered), None);
        }
    }

    mod connected_pages_text {
        use super::*;

        #[rstest]
        #[case::en(Language::En)]
        #[case::uk(Language::Uk)]
        fn zero_uses_wording_without_number(#[case] language: Language) {
            install_language(language);

            let empty = connected_pages_text(0);

            assert!(
                !empty.contains(|c: char| c.is_ascii_digit()) && !reads_as_a_raw_key(&empty),
                "{empty}"
            );
        }

        #[rstest]
        fn carries_count(
            #[values(Language::En, Language::Uk)] language: Language,
            #[values(1, 2, 5)] connected: usize,
        ) {
            install_language(language);

            let text = connected_pages_text(connected);

            assert!(text.contains(&connected.to_string()), "{text}");
        }

        #[test]
        fn uk_declines_per_plural_category() {
            install_language(Language::Uk);

            let wordings: BTreeSet<String> = [1_usize, 2, 5]
                .into_iter()
                .map(|connected| without_digits(&connected_pages_text(connected)))
                .collect();

            assert_eq!(wordings.len(), 3, "{wordings:?}");
        }
    }

    mod duplicate_pages_text {
        use super::*;

        #[rstest]
        #[case::zero(0)]
        #[case::single(SINGLE_PAGE)]
        fn silent_below_second_page(#[case] connected: usize) {
            install_language(Language::En);

            assert_eq!(duplicate_pages_text(connected), None);
        }

        #[rstest]
        #[case::two(2)]
        #[case::seven(7)]
        fn warning_carries_count(#[case] connected: usize) {
            install_language(Language::En);

            let warning = duplicate_pages_text(connected);

            assert!(
                warning
                    .as_deref()
                    .is_some_and(|warning| warning.contains(&connected.to_string())),
                "{warning:?}"
            );
        }
    }

    mod load_routing {
        use super::*;

        async fn stored_overlay_with_server_off() -> Loaded {
            let (backend, _writes) = test_backend();
            backend.seed_raw(&SPEECH_ROUTE, AudioRoute::Overlay.as_str());
            backend.seed_raw(&AUDIO_OVERLAY_ID, CHOSEN);
            let overlays = catalog(vec![overlay_named(CHOSEN, BLANK_OVERLAY_KIND)]);

            load_routing(backend.settings_repo(), overlays, false)
                .await
                .expect("the routing settings load")
        }

        #[tokio::test]
        async fn offers_every_overlay_whatever_its_look() {
            let (backend, _writes) = test_backend();
            let overlays = catalog(vec![
                overlay_named("alert-box", ALERT_OVERLAY_KIND),
                overlay_named(CHOSEN, BLANK_OVERLAY_KIND),
            ]);

            let loaded = load_routing(backend.settings_repo(), overlays, true)
                .await
                .expect("the routing settings load");

            assert_eq!(
                loaded
                    .choices
                    .iter()
                    .map(|choice| choice.id.as_str().to_owned())
                    .collect::<Vec<_>>(),
                vec!["alert-box".to_owned(), CHOSEN.to_owned()]
            );
        }

        #[tokio::test]
        async fn fails_on_unreadable_overlay_list() {
            let (backend, _writes) = test_backend();
            let mut repo = MockOverlayRepo::new();
            repo.expect_list().returning(|| {
                Err(StorageError::Connection {
                    reason: "the database went away".to_owned(),
                })
            });

            let refused = load_routing(
                backend.settings_repo(),
                Arc::new(repo) as Arc<dyn OverlayRepo>,
                true,
            )
            .await;

            assert!(refused.is_err());
        }

        #[tokio::test]
        async fn keeps_stored_choice_on_fallback() {
            let loaded = stored_overlay_with_server_off().await;

            assert_eq!(
                (loaded.speech, loaded.destination),
                (AudioRoute::Overlay, Some(OverlayId::new(CHOSEN)))
            );
        }

        #[tokio::test]
        async fn plans_local_fallback_while_server_off() {
            let loaded = stored_overlay_with_server_off().await;

            assert_eq!(
                (loaded.speech_plan.route, loaded.speech_plan.fallback),
                (AudioRoute::Local, Some(RouteFallback::ServerUnavailable))
            );
        }
    }

    fn routing_view(
        cx: &mut gpui::TestAppContext,
        rt: &tokio::runtime::Runtime,
    ) -> gpui::Entity<SettingsAudioRoutingView> {
        install_language(Language::En);
        cx.update(install_test_presentation);
        let (backend, _writes) = test_backend();
        let _entered = rt.enter();
        let overlay_service =
            OverlayServiceHandle::new(forge_overlay_delivery::OverlayServiceParts {
                default_root: std::path::PathBuf::new(),
                date_names: forge_bus::DateNamesHandle::default(),
                tasks: forge_net::TaskOwner::new(),
                repo: Arc::new(StubOverlays),
                settings: backend.settings_repo(),
                kinds: Arc::new(forge_overlay::OverlayKindRegistry::new()),
                bus: forge_bus::EventBus::new(
                    Arc::new(NullEventLogRepo),
                    forge_bus::EventBusConfig::default(),
                ),
                frames: Arc::new(NoOverlayPages),
                media: None,
                speaker: None,
                latest: None,
            });
        let router = Arc::new(audio_router_playing_on(
            Arc::clone(&backend) as Arc<dyn forge_storage::DataProvider>,
            None,
            overlay_service.clone(),
            RecordingSink::new() as Arc<dyn AudioSink>,
        ));
        let handle = rt.handle().clone();
        cx.new(|cx| {
            SettingsAudioRoutingView::new(
                backend.settings_repo(),
                catalog(Vec::new()),
                overlay_service,
                handle,
                router,
                false,
                cx,
            )
        })
    }

    fn install_test_presentation(cx: &mut gpui::App) {
        cx.set_global(forge_components::Presentation::new(
            forge_components::ThemeId::default(),
            Density::default(),
        ));
    }

    fn applied() -> AppliedRoutes {
        let plan = RoutePlan {
            route: AudioRoute::Local,
            destination: None,
            fallback: None,
        };
        AppliedRoutes {
            speech: plan.clone(),
            clips: plan,
        }
    }

    mod settle_apply {
        use super::*;

        #[gpui::test]
        fn ignores_stale_success(cx: &mut gpui::TestAppContext) {
            let rt = crate::test_support::runtime();
            let view = routing_view(cx, &rt);

            let (after_stale, after_current) = view.update(cx, |this, cx| {
                let stale = this.apply_gen.next();
                let current = this.apply_gen.next();
                this.settle_apply(stale, Ok(Some(applied())), cx);
                let after_stale = this.in_effect.is_some();
                this.settle_apply(current, Ok(Some(applied())), cx);
                (after_stale, this.in_effect.is_some())
            });

            assert_eq!((after_stale, after_current), (false, true));
        }

        #[gpui::test]
        fn shows_stale_refusal(cx: &mut gpui::TestAppContext) {
            let rt = crate::test_support::runtime();
            let view = routing_view(cx, &rt);

            let shown = view.update(cx, |this, cx| {
                let stale = this.apply_gen.next();
                this.apply_gen.next();
                let refused = RepoFailure::from(StorageError::Connection {
                    reason: "the database went away".to_owned(),
                });
                this.settle_apply(stale, Err(refused), cx);
                this.persist_error.is_some()
            });

            assert!(shown);
        }
    }
}
