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
use forge_host::audio_router::{AppliedRoutes, AudioRouter};
use forge_host::audio_routes::{
    AudioDomain, RouteFallback, RoutePlan, load_audio_routes, plan_route, resolve_destination,
    set_destination, set_route,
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
