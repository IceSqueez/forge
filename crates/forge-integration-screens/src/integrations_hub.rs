use forge_components::Density;
use forge_components::FONT_MD;
use forge_components::FONT_META;
use forge_components::FONT_ROW;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::spacing;
use forge_components::wrap_grid;
use std::collections::HashMap;
use std::sync::Arc;

use forge_integration_presence::load_references;
use forge_integration_presence::{
    BadgeMarker, HUB_TILE_SIZE, HubTileGlyph, card_status_badge, hub_card, hub_section_header,
    hub_tile, lifecycle_badge,
};

use forge_components::OverflowRevealingFocus;
use forge_components::{
    ActivePresentation, BreadcrumbCrumb, ForgePalette, Icon, KeyActivated, ToastKind, icon,
    page_frame, scaled, tr,
};
use forge_platform_core::{
    ConnectionAffordance, ControlFailure, ControlOutcome, IntegrationCategory,
    IntegrationDeclaration,
};
use forge_registry::{IntegrationReferences, SubActionRegistry, TriggerRegistry};
use forge_storage::DataProvider;
use forge_types::{IntegrationId, MessageRef};
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, EventEmitter, FontWeight, Pixels,
    Rems, SharedString, Subscription, Window, div, prelude::*, px,
};

use crate::integration_disable_modal::{DisablePrompt, render_disable_modal};
use crate::platforms::PlatformConnectivity;
use forge_components::PushToast;
use forge_host::{BuiltinObject, BuiltinRegistry, PreConnectionPorts};
use forge_host::{declaration_of, declarations};
use forge_integration_lifecycle::{IntegrationSupervisor, LifecycleState};
use forge_integration_presence::LiveDetailRequested;
use forge_integration_presence::{CardStatus, IntegrationLifecycle, is_desired_on};
use forge_integration_presence::{
    CoreFeature, core_features, detail_warning_of, look_of, tint_color,
};
use forge_ui_base::Generation;
use forge_ui_base::NavRequested;
use forge_ui_base::Screen;
use forge_ui_base::StartRemedy;

mod card_parts;
mod welcome;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConnectFollowUp {
    Done,
    OpenSignIn,
    Report,
}

impl ConnectFollowUp {
    fn resolve(connect: bool, outcome: &ControlOutcome) -> Self {
        match outcome {
            Ok(()) => Self::Done,
            Err(ControlFailure::NotConnected) if connect => Self::OpenSignIn,
            Err(ControlFailure::NotConnected) => Self::Done,
            Err(_) => Self::Report,
        }
    }
}

const BODY_PAD_V: Pixels = px(22.0);
const BODY_PAD_H: Pixels = px(28.0);
const INTRO_MB: Rems = design_rems(20.0);
const INTRO_TITLE: Rems = FONT_MD;
const INTRO_TEXT: Rems = FONT_ROW;
const HEADER_COUNT: Rems = FONT_META;
const SECTION_MB: Rems = design_rems(22.0);
const GRID_COLUMNS: usize = 3;
const GRID_CELL_MIN_WIDTH: Rems = design_rems(250.0);
const FOOTER_TEXT: Rems = FONT_META;
const FOOTER_ICON: Rems = design_rems(11.0);
const FOOTER_GAP: Pixels = px(5.0);
const OPEN_GAP: Pixels = px(3.0);
const OPEN_CHEVRON: Rems = design_rems(12.0);

pub struct HubLaunch {
    pub supervisor: IntegrationSupervisor<BuiltinObject>,
    pub builtins: BuiltinRegistry,
    pub backend: Arc<dyn DataProvider>,
    pub sub_actions: Arc<SubActionRegistry>,
    pub triggers: Arc<TriggerRegistry>,
    pub rt_handle: tokio::runtime::Handle,
    pub pre_connection: PreConnectionPorts,
}

pub struct IntegrationsHubView {
    focus: Option<IntegrationCategory>,
    lifecycle: Entity<IntegrationLifecycle>,
    connectivity: Entity<PlatformConnectivity>,
    launch: HubLaunch,
    references: HashMap<IntegrationId, IntegrationReferences>,
    references_loaded: bool,
    refresh_gen: Generation,
    activity: HashMap<IntegrationId, usize>,
    pending_disable: Option<IntegrationId>,
    welcome: bool,
    _observers: [Subscription; 2],
}

impl EventEmitter<NavRequested> for IntegrationsHubView {}

impl EventEmitter<LiveDetailRequested> for IntegrationsHubView {}

impl IntegrationsHubView {
    pub fn new(
        focus: Option<IntegrationCategory>,
        lifecycle: Entity<IntegrationLifecycle>,
        connectivity: Entity<PlatformConnectivity>,
        launch: HubLaunch,
        cx: &mut Context<Self>,
    ) -> Self {
        let lifecycle_obs = cx.observe(&lifecycle, |this, _, cx| {
            this.refresh(cx);
            cx.notify();
        });
        let connectivity_obs = cx.observe(&connectivity, |_, _, cx| cx.notify());
        let mut view = Self {
            focus,
            lifecycle,
            connectivity,
            launch,
            references: HashMap::new(),
            references_loaded: false,
            refresh_gen: Generation::default(),
            activity: HashMap::new(),
            pending_disable: None,
            welcome: false,
            _observers: [lifecycle_obs, connectivity_obs],
        };
        view.refresh(cx);
        view
    }

    #[must_use]
    pub fn welcome(mut self) -> Self {
        self.welcome = true;
        self
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let ticket = self.refresh_gen.next();
        let backend = Arc::clone(&self.launch.backend);
        let sub_actions = Arc::clone(&self.launch.sub_actions);
        let triggers = Arc::clone(&self.launch.triggers);
        let builtins = self.launch.builtins.clone();
        let reply = forge_ui_base::on_runtime(&self.launch.rt_handle, async move {
            let references = match load_references(backend.as_ref(), &sub_actions, &triggers).await
            {
                Ok(references) => Some(references),
                Err(e) => {
                    tracing::warn!(error = %e, "could not count integration references");
                    None
                }
            };
            let activity: HashMap<IntegrationId, usize> = builtins
                .snapshot()
                .into_iter()
                .filter_map(|object| {
                    let count = object.status.activity_count()?;
                    Some((object.status.id().clone(), count))
                })
                .collect();
            (references, activity)
        });
        cx.spawn(async move |this, cx| {
            let Ok((references, activity)) = reply.await else {
                return;
            };
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the view may close before the result arrives"
            )]
            let _ = this.update(cx, |view, cx| {
                if view.refresh_gen.is_current(ticket) {
                    view.apply_refresh(references, activity);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn apply_refresh(
        &mut self,
        references: Option<HashMap<IntegrationId, IntegrationReferences>>,
        activity: HashMap<IntegrationId, usize>,
    ) {
        if let Some(references) = references {
            self.references = references;
            self.references_loaded = true;
        }
        self.activity = activity;
    }

    fn references_of(&self, id: &IntegrationId) -> IntegrationReferences {
        self.references.get(id).cloned().unwrap_or_default()
    }

    fn request_enabled(&mut self, id: IntegrationId, enabled: bool, cx: &mut Context<Self>) {
        let may_be_referenced = !self.references_loaded || self.references_of(&id).total() > 0;
        if !enabled && !self.welcome && may_be_referenced {
            self.pending_disable = Some(id);
            cx.notify();
            return;
        }
        self.dispatch_enabled(&id, enabled);
    }

    pub(crate) fn confirm_disable(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.pending_disable.take() {
            self.dispatch_enabled(&id, false);
        }
        cx.notify();
    }

    pub(crate) fn cancel_disable(&mut self, cx: &mut Context<Self>) {
        if self.pending_disable.take().is_some() {
            cx.notify();
        }
    }

    fn retry(&mut self, id: &IntegrationId) {
        self.dispatch_enabled(id, true);
    }

    fn dispatch_enabled(&self, id: &IntegrationId, enabled: bool) {
        let Some(slot) = self.launch.supervisor.slot(id) else {
            return;
        };
        self.launch.rt_handle.spawn(async move {
            if let Err(e) = slot.set_enabled(enabled).await {
                tracing::warn!(integration = %slot.id(), error = %e, "could not change whether the integration is enabled");
            }
        });
    }

    fn set_connected(&mut self, id: &IntegrationId, connect: bool, cx: &mut Context<Self>) {
        let control = self
            .launch
            .builtins
            .get(id)
            .and_then(|object| object.control);
        let Some(control) = control else {
            self.go(Screen::BuiltinDetail(id.clone()), cx);
            return;
        };
        let id = id.clone();
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move {
                if connect {
                    control.reconnect().await
                } else {
                    control.disconnect().await
                }
            },
            move |this, outcome, cx| this.apply_connect_outcome(id, connect, outcome, cx),
            cx,
        );
    }

    fn apply_connect_outcome(
        &mut self,
        id: IntegrationId,
        connect: bool,
        outcome: ControlOutcome,
        cx: &mut Context<Self>,
    ) {
        match ConnectFollowUp::resolve(connect, &outcome) {
            ConnectFollowUp::Done => {}
            ConnectFollowUp::OpenSignIn => self.go(Screen::BuiltinDetail(id), cx),
            ConnectFollowUp::Report => {
                if let Err(e) = outcome {
                    tracing::warn!(integration = %id, error = %e, "integration connection change failed");
                }
                let name = declaration_of(&id)
                    .map(|declaration| declaration.brand_name)
                    .unwrap_or(id.as_str())
                    .to_owned();
                let message = if connect {
                    tr!("integration_connect_failed", name = name)
                } else {
                    tr!("integration_disconnect_failed", name = name)
                };
                cx.push_toast(ToastKind::Error, message);
            }
        }
    }

    fn apply_remedy(&mut self, id: &IntegrationId, remedy: StartRemedy, cx: &mut Context<Self>) {
        if remedy.opens_detail() {
            cx.emit(LiveDetailRequested(id.clone()));
        } else {
            self.retry(id);
        }
    }

    fn remedy_link(
        &self,
        id: &IntegrationId,
        remedy: StartRemedy,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let remedy_id = id.clone();
        div()
            .id(ElementId::Name(format!("hub-remedy-{id}").into()))
            .flex_none()
            .flex()
            .items_center()
            .gap(scaled(OPEN_GAP, density))
            .cursor_pointer()
            .font_family(cx.body_family())
            .text_size(FOOTER_TEXT)
            .text_color(palette.brand)
            .child(icon(remedy.icon(), FOOTER_ICON, palette.brand))
            .child(remedy.label())
            .key_activated(palette.text_primary)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.apply_remedy(&remedy_id, remedy, cx)
            }))
            .into_any_element()
    }

    fn go(&self, screen: Screen, cx: &mut Context<Self>) {
        cx.emit(NavRequested(screen));
    }

    fn visible_categories(&self) -> Vec<IntegrationCategory> {
        IntegrationCategory::DISPLAY_ORDER
            .iter()
            .copied()
            .filter(|category| self.focus.is_none_or(|focus| focus == *category))
            .collect()
    }

    fn hub_declarations(&self, cx: &Context<Self>) -> Vec<IntegrationDeclaration> {
        let lifecycle = self.lifecycle.read(cx);
        declarations()
            .into_iter()
            .filter(|declaration| lifecycle.is_known(&declaration.id))
            .collect()
    }

    fn is_connected(&self, id: &IntegrationId, cx: &Context<Self>) -> bool {
        self.connectivity.read(cx).is_connected(id)
    }

    fn connect_failure_of(&self, id: &IntegrationId) -> Option<MessageRef> {
        self.launch.pre_connection.connect_failure(id)
    }

    fn reference_chip(
        &self,
        id: &IntegrationId,
        references: &IntegrationReferences,
        warn: bool,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        if references.total() == 0 {
            return div()
                .font_family(cx.body_family())
                .text_size(FOOTER_TEXT)
                .italic()
                .text_color(palette.text_faint)
                .child(tr!("integration_refs_none"))
                .into_any_element();
        }
        let (glyph, ink) = if warn {
            (Icon::AlertTriangle, palette.warning)
        } else {
            (Icon::Link, palette.text_secondary)
        };
        let target = Screen::BuiltinDetail(id.clone());
        div()
            .id(ElementId::Name(format!("hub-refs-{id}").into()))
            .flex()
            .items_center()
            .gap(scaled(FOOTER_GAP, density))
            .cursor_pointer()
            .font_family(cx.body_family())
            .text_size(FOOTER_TEXT)
            .text_color(ink)
            .child(icon(glyph, FOOTER_ICON, ink))
            .child(
                div()
                    .underline()
                    .text_decoration_color(palette.border_input)
                    .child(reference_summary(references)),
            )
            .key_activated(palette.text_primary)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.go(target.clone(), cx)
            }))
            .into_any_element()
    }

    fn integration_card(
        &self,
        declaration: &IntegrationDeclaration,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let id = declaration.id.clone();
        let state = self.lifecycle.read(cx).state_of(&id);
        let connected = self.is_connected(&id, cx);
        let status = CardStatus::resolve(&state, declaration.connection, connected);
        let on = is_desired_on(&state);
        let look = look_of(&id, palette);
        let references = self.references_of(&id);

        let switch = Self::card_switch(&id, on, palette, cx);

        let notice = detail_warning_of(&id);
        let note = self.card_note(&id, &status, notice.as_ref(), palette, cx);
        let footer_retry = Self::footer_retry(&id, &status, notice.is_some(), palette, density, cx);

        let mut card = hub_card(
            ElementId::Name(format!("hub-card-{id}").into()),
            declaration.brand_name,
            tr!(declaration.description_key),
            palette,
        )
        .muted(!on)
        .tile(hub_tile(
            look.tile_glyph(),
            look.tint,
            !on,
            HUB_TILE_SIZE,
            palette,
            cx,
        ))
        .badge(card_status_badge(&status, palette, density, cx))
        .trailing(switch)
        .note(note);
        if !self.welcome {
            let detail_target = Screen::BuiltinDetail(id.clone());
            card =
                card.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.go(detail_target.clone(), cx)
                }));
        }
        card = if self.welcome {
            card.footer_left(welcome_footer_note(&status, palette, cx))
        } else {
            card.footer_left(self.reference_chip(&id, &references, !on, palette, cx))
        };

        if let Some(retry) = footer_retry {
            card = card.footer_action(retry);
        }

        let running = state == LifecycleState::Running;
        let connectable = running && declaration.connection == ConnectionAffordance::Connectable;
        if connectable && !(self.welcome && connected) {
            card = card.footer_action(Self::connection_button(
                &id, connected, palette, density, cx,
            ));
        }

        if self.welcome {
            return card.into_any_element();
        }
        card = card.footer_action(Self::settings_button(declaration, palette, density, cx));
        card.into_any_element()
    }

    fn core_card(
        &self,
        feature: &CoreFeature,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let density = cx.density();
        let target = feature.screen.clone();
        let open = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(scaled(OPEN_GAP, density))
            .font_family(cx.body_family())
            .text_size(FOOTER_TEXT)
            .text_color(palette.text_secondary)
            .child(tr!("integration_core_open"))
            .child(icon(Icon::ChevronRight, OPEN_CHEVRON, palette.text_faint));
        hub_card(
            ElementId::Name(format!("hub-core-{}", feature.key).into()),
            tr!(feature.name_key),
            tr!(feature.description_key),
            palette,
        )
        .tile(hub_tile(
            HubTileGlyph::Icon(feature.glyph),
            tint_color(feature.tint, palette),
            false,
            HUB_TILE_SIZE,
            palette,
            cx,
        ))
        .badge(lifecycle_badge(
            BadgeMarker::None,
            tr!("integration_status_built_in"),
            palette.text_muted,
            palette,
            density,
            cx,
        ))
        .footer_left(
            div()
                .font_family(cx.body_family())
                .text_size(FOOTER_TEXT)
                .text_color(palette.text_faint)
                .child(tr!("integration_core_always_on")),
        )
        .footer_action(open)
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.go(target.clone(), cx)))
        .into_any_element()
    }

    fn section(
        &self,
        category: IntegrationCategory,
        hub: &[IntegrationDeclaration],
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let density = cx.density();
        let members: Vec<&IntegrationDeclaration> = hub
            .iter()
            .filter(|declaration| declaration.category == category)
            .collect();
        let cores: Vec<CoreFeature> = core_features()
            .into_iter()
            .filter(|feature| !self.welcome && feature.category == category)
            .collect();
        if members.is_empty() && cores.is_empty() {
            return None;
        }
        let count = (!members.is_empty()).then(|| {
            let on = self
                .lifecycle
                .read(cx)
                .on_count(members.iter().map(|declaration| &declaration.id));
            SharedString::from(tr!(
                "integration_category_on_count",
                on = i64::try_from(on).unwrap_or(i64::MAX),
                total = i64::try_from(members.len()).unwrap_or(i64::MAX)
            ))
        });
        let mut cards: Vec<AnyElement> = members
            .iter()
            .map(|declaration| self.integration_card(declaration, palette, cx))
            .collect();
        cards.extend(
            cores
                .iter()
                .map(|feature| self.core_card(feature, palette, cx)),
        );
        Some(
            div()
                .mb(SECTION_MB)
                .child(hub_section_header(
                    tr!(category.label_key()),
                    tr!(category.blurb_key()),
                    count,
                    palette,
                    density,
                    cx,
                ))
                .child(card_grid(cards, density))
                .into_any_element(),
        )
    }

    fn header_count(
        &self,
        hub: &[IntegrationDeclaration],
        palette: &ForgePalette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let on = self
            .lifecycle
            .read(cx)
            .on_count(hub.iter().map(|declaration| &declaration.id));
        div()
            .flex()
            .items_center()
            .font_family(cx.mono_family())
            .text_size(HEADER_COUNT)
            .text_color(palette.text_muted)
            .child(
                div()
                    .text_color(palette.text_primary)
                    .child(SharedString::from(on.to_string())),
            )
            .child(SharedString::from(tr!(
                "integration_enabled_of_total",
                total = i64::try_from(hub.len()).unwrap_or(i64::MAX)
            )))
            .into_any_element()
    }

    fn crumbs(&self, cx: &mut Context<Self>) -> Vec<BreadcrumbCrumb> {
        match self.focus {
            None => vec![BreadcrumbCrumb::leaf(tr!("integrations_breadcrumb"))],
            Some(category) => vec![
                BreadcrumbCrumb::link(
                    tr!("integrations_breadcrumb"),
                    "integrations-crumb-hub",
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.go(Screen::Integrations(None), cx)
                    }),
                ),
                BreadcrumbCrumb::leaf(tr!(category.label_key())),
            ],
        }
    }

    fn disable_prompt(&self) -> Option<DisablePrompt> {
        let id = self.pending_disable.as_ref()?;
        let declaration = declaration_of(id)?;
        Some(DisablePrompt {
            name: declaration.brand_name,
            references: self.references_of(id),
            references_known: self.references_loaded,
        })
    }
}

fn welcome_footer_note(status: &CardStatus, palette: &ForgePalette, cx: &App) -> AnyElement {
    let label = match status {
        CardStatus::Disabled => tr!("integration_welcome_off"),
        CardStatus::Active | CardStatus::Connected | CardStatus::NotConnected => {
            tr!("integration_welcome_on")
        }
        CardStatus::Starting => tr!("integration_status_starting"),
        CardStatus::Stopping => tr!("integration_status_stopping"),
        CardStatus::Failed(_) => tr!("integration_status_failed"),
    };
    div()
        .font_family(cx.body_family())
        .text_size(FOOTER_TEXT)
        .text_color(palette.text_faint)
        .child(label)
        .into_any_element()
}

fn reference_summary(references: &IntegrationReferences) -> String {
    let mut parts = Vec::new();
    if !references.actions.is_empty() {
        parts.push(tr!(
            "integration_refs_actions",
            count = i64::try_from(references.actions.len()).unwrap_or(i64::MAX)
        ));
    }
    if references.triggers > 0 {
        parts.push(tr!(
            "integration_refs_triggers",
            count = i64::try_from(references.triggers).unwrap_or(i64::MAX)
        ));
    }
    tr!("integration_refs_used_by", parts = parts.join(" · "))
}

fn card_grid(cards: Vec<AnyElement>, density: Density) -> impl IntoElement {
    wrap_grid(
        cards,
        GRID_CELL_MIN_WIDTH,
        GRID_COLUMNS,
        spacing(Spacing::Sm, density),
    )
}

impl Render for IntegrationsHubView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let palette = cx.palette();
        let hub = self.hub_declarations(cx);
        if self.welcome {
            return self.render_welcome(&hub, &palette, cx);
        }

        let intro = div()
            .mb(INTRO_MB)
            .child(
                div()
                    .mb(spacing(Spacing::Xxs, density))
                    .font_family(cx.body_family())
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(INTRO_TITLE)
                    .text_color(palette.text_primary)
                    .child(tr!("integrations_title")),
            )
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(INTRO_TEXT)
                    .text_color(palette.text_muted)
                    .child(tr!("integrations_subtitle")),
            );

        let sections: Vec<AnyElement> = self
            .visible_categories()
            .into_iter()
            .filter_map(|category| self.section(category, &hub, &palette, cx))
            .collect();

        let scroll = div()
            .id("integrations-hub-scroll")
            .flex_1()
            .overflow_y_revealing_focus()
            .bg(palette.base)
            .child(
                div()
                    .w_full()
                    .py(scaled(BODY_PAD_V, density))
                    .px(scaled(BODY_PAD_H, density))
                    .child(intro)
                    .children(sections),
            );

        let modal = self
            .disable_prompt()
            .map(|prompt| render_disable_modal(&prompt, &palette, cx));

        let crumbs = self.crumbs(cx);
        let header_count = self.header_count(&hub, &palette, cx);
        div()
            .size_full()
            .relative()
            .child(
                page_frame(crumbs, &palette)
                    .header_right(header_count)
                    .body(scroll),
            )
            .children(modal)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use forge_storage::{MockActionRepo, MockTriggerInstanceRepo, integration_enabled_key};
    use gpui::TestAppContext;
    use std::sync::Mutex;
    use tempfile::TempDir;
    use tokio::sync::mpsc::UnboundedReceiver;

    use super::*;
    use crate::test_support::{
        ClickArea, SettingWrite, action_running, alive_tasks, click_grid, error_toasts,
        idle_supervisor, in_test_app, install_presentation, link, nav_log, owned_sub_actions,
        owned_triggers, pump, pump_until, runtime, sandboxed_provider, seed_action, seed_trigger,
        settle_until, settle_until_tasks_drain_to, test_backend,
        test_backend_with_actions_and_triggers, toggled_step, trigger_of,
    };
    use crate::test_support::{LaidOutText, shown_texts};
    use forge_components::Toasts;
    use forge_host::test_support::{LiveConnection, PreConnectionStandIns};
    use forge_host::{ObsInstallSeed, VTubeInstallSeed};
    use forge_integration_lifecycle::LifecycleStates;
    use forge_types::MessageCode;
    use rstest::rstest;

    const OBS_SCENE: &str = "obs.scene.set";
    const TWITCH_CHAT: &str = "twitch.chat";

    fn twitch() -> IntegrationId {
        IntegrationId::new("twitch")
    }

    fn obs() -> IntegrationId {
        IntegrationId::new("obs")
    }

    fn kick() -> IntegrationId {
        IntegrationId::new("kick")
    }

    struct Hub {
        view: Entity<IntegrationsHubView>,
        writes: UnboundedReceiver<SettingWrite>,
        _storage: (Arc<dyn DataProvider>, TempDir),
    }

    impl Hub {
        fn drain_writes(&mut self, rt: &tokio::runtime::Runtime) -> Vec<SettingWrite> {
            pump(rt);
            std::iter::from_fn(|| self.writes.try_recv().ok()).collect()
        }

        fn pending(&self, cx: &mut TestAppContext) -> Option<IntegrationId> {
            self.view
                .read_with(cx, |view, _| view.pending_disable.clone())
        }
    }

    fn enabled_write(id: &IntegrationId, enabled: bool) -> SettingWrite {
        (integration_enabled_key(id), enabled.to_string())
    }

    fn mount(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) -> Hub {
        mount_as(cx, rt, false)
    }

    fn mount_as(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime, welcome: bool) -> Hub {
        let mut hub = open_uncounted(cx, rt, welcome);
        settle_until(cx, rt, |cx| {
            hub.view
                .read_with(cx, |view, _| view.references_of(&obs()).total() > 0)
        });
        hub.drain_writes(rt);
        hub
    }

    fn open_uncounted(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime, welcome: bool) -> Hub {
        let storage = rt.block_on(async {
            let storage = sandboxed_provider().await;
            let scene = seed_action(&storage, "Scene", vec![toggled_step(OBS_SCENE, true)]).await;
            let chat = seed_trigger(&storage, TWITCH_CHAT).await;
            link(&storage, scene, chat).await;
            storage.into_parts()
        });
        open_over(cx, rt, welcome, storage)
    }

    fn open_over(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        welcome: bool,
        storage: (Arc<dyn DataProvider>, TempDir),
    ) -> Hub {
        let (settings, writes) = test_backend();
        let supervisor = idle_supervisor(rt, settings.settings_repo(), &[twitch(), obs(), kick()]);
        let launch = HubLaunch {
            supervisor,
            builtins: BuiltinRegistry::default(),
            backend: Arc::clone(&storage.0),
            sub_actions: Arc::new(owned_sub_actions(&[(OBS_SCENE, "obs")])),
            triggers: Arc::new(owned_triggers(&[(TWITCH_CHAT, "twitch")])),
            rt_handle: rt.handle().clone(),
            pre_connection: PreConnectionPorts::default(),
        };
        let view = cx.update(|cx| {
            let lifecycle = cx.new(|_| IntegrationLifecycle::new(LifecycleStates::new()));
            let connectivity = cx.new(|_| PlatformConnectivity::default());
            cx.new(|cx| {
                let hub = IntegrationsHubView::new(None, lifecycle, connectivity, launch, cx);
                if welcome { hub.welcome() } else { hub }
            })
        });
        Hub {
            view,
            writes,
            _storage: storage,
        }
    }

    mod disable_request {
        use super::*;

        #[rstest]
        #[case::wired_trigger(twitch())]
        #[case::action_step(obs())]
        fn referenced_integration_waits_for_confirmation(#[case] id: IntegrationId) {
            in_test_app(move |cx| {
                let rt = runtime();
                let mut hub = mount(cx, &rt);

                hub.view
                    .update(cx, |view, cx| view.request_enabled(id.clone(), false, cx));

                assert_eq!(
                    (hub.pending(cx), hub.drain_writes(&rt)),
                    (Some(id), Vec::new())
                );
            });
        }

        #[gpui::test]
        fn unreferenced_integration_applies_at_once(cx: &mut TestAppContext) {
            let rt = runtime();
            let mut hub = mount(cx, &rt);

            hub.view
                .update(cx, |view, cx| view.request_enabled(kick(), false, cx));

            assert_eq!(
                (hub.pending(cx), hub.drain_writes(&rt)),
                (None, vec![enabled_write(&kick(), false)])
            );
        }

        #[gpui::test]
        fn waits_for_confirmation_before_references_are_counted(cx: &mut TestAppContext) {
            let rt = runtime();
            let mut hub = open_uncounted(cx, &rt, false);

            hub.view
                .update(cx, |view, cx| view.request_enabled(kick(), false, cx));

            assert_eq!(
                (hub.pending(cx), hub.drain_writes(&rt)),
                (Some(kick()), Vec::new())
            );
        }

        #[gpui::test]
        fn waits_for_confirmation_after_failed_count(cx: &mut TestAppContext) {
            let rt = runtime();
            let hub = open_uncounted(cx, &rt, false);

            hub.view.update(cx, |view, cx| {
                view.apply_refresh(None, HashMap::new());
                view.request_enabled(kick(), false, cx);
            });

            assert_eq!(hub.pending(cx), Some(kick()));
        }

        #[gpui::test]
        fn welcome_hub_disables_referenced_integration_without_asking(cx: &mut TestAppContext) {
            let rt = runtime();
            let mut hub = mount_as(cx, &rt, true);

            hub.view
                .update(cx, |view, cx| view.request_enabled(obs(), false, cx));

            assert_eq!(
                (hub.pending(cx), hub.drain_writes(&rt)),
                (None, vec![enabled_write(&obs(), false)])
            );
        }
    }

    mod enable_request {
        use super::*;

        #[gpui::test]
        fn referenced_integration_applies_without_asking(cx: &mut TestAppContext) {
            let rt = runtime();
            let mut hub = mount(cx, &rt);

            hub.view
                .update(cx, |view, cx| view.request_enabled(obs(), true, cx));

            assert_eq!(
                (hub.pending(cx), hub.drain_writes(&rt)),
                (None, vec![enabled_write(&obs(), true)])
            );
        }
    }

    mod disable_prompt {
        use super::*;

        fn prompted(cx: &mut TestAppContext, rt: &tokio::runtime::Runtime) -> Hub {
            let hub = mount(cx, rt);
            hub.view
                .update(cx, |view, cx| view.request_enabled(twitch(), false, cx));
            hub
        }

        #[gpui::test]
        fn confirming_disables_integration_and_closes(cx: &mut TestAppContext) {
            let rt = runtime();
            let mut hub = prompted(cx, &rt);

            hub.view.update(cx, |view, cx| view.confirm_disable(cx));

            assert_eq!(
                (hub.pending(cx), hub.drain_writes(&rt)),
                (None, vec![enabled_write(&twitch(), false)])
            );
        }

        #[gpui::test]
        fn cancelling_keeps_integration_enabled(cx: &mut TestAppContext) {
            let rt = runtime();
            let mut hub = prompted(cx, &rt);

            hub.view.update(cx, |view, cx| view.cancel_disable(cx));

            assert_eq!((hub.pending(cx), hub.drain_writes(&rt)), (None, Vec::new()));
        }

        #[gpui::test]
        fn confirming_without_open_prompt_disables_nothing(cx: &mut TestAppContext) {
            let rt = runtime();
            let mut hub = mount(cx, &rt);

            hub.view.update(cx, |view, cx| view.confirm_disable(cx));

            assert_eq!(hub.drain_writes(&rt), Vec::new());
        }
    }

    mod reference_refresh {
        use super::*;

        #[gpui::test]
        fn overtaken_refresh_leaves_counts_alone(cx: &mut TestAppContext) {
            let rt = runtime();
            let actions = Arc::new(Mutex::new(vec![action_running(
                "Scene",
                vec![toggled_step(OBS_SCENE, true)],
            )]));
            let chat = trigger_of(TWITCH_CHAT);
            let mut action_repo = MockActionRepo::new();
            let listed = Arc::clone(&actions);
            action_repo
                .expect_list()
                .returning(move || Ok(listed.lock().unwrap().clone()));
            let mut trigger_repo = MockTriggerInstanceRepo::new();
            let chat_id = chat.id;
            trigger_repo
                .expect_list_all()
                .returning(move || Ok(vec![chat.clone()]));
            trigger_repo
                .expect_actions_by_instance()
                .returning(move || Ok(HashMap::from([(chat_id, Vec::new())])));
            let backend: Arc<dyn DataProvider> = test_backend_with_actions_and_triggers(
                Arc::new(action_repo),
                Arc::new(trigger_repo),
            );
            let storage = (
                backend,
                tempfile::tempdir().expect("a temporary media root"),
            );
            let mut hub = open_over(cx, &rt, false, storage);
            settle_until(cx, &rt, |cx| {
                hub.view
                    .read_with(cx, |view, _| view.references_of(&obs()).total() > 0)
            });
            hub.drain_writes(&rt);
            let counted = hub
                .view
                .read_with(cx, |view, _| view.references_of(&obs()).total());
            actions.lock().unwrap().push(action_running(
                "Second scene",
                vec![toggled_step(OBS_SCENE, true)],
            ));
            let background_tasks = alive_tasks(&rt);

            hub.view.update(cx, |view, cx| {
                view.refresh(cx);
                view.refresh_gen.next();
            });
            settle_until_tasks_drain_to(cx, &rt, background_tasks);

            assert_eq!(
                hub.view
                    .read_with(cx, |view, _| view.references_of(&obs()).total()),
                counted
            );
        }
    }

    mod connect_follow_up {
        use super::*;

        #[rstest]
        #[case::connect_ok(true, Ok(()), ConnectFollowUp::Done)]
        #[case::connect_not_connected(
            true,
            Err(ControlFailure::NotConnected),
            ConnectFollowUp::OpenSignIn
        )]
        #[case::connect_unauthorized(
            true,
            Err(ControlFailure::Unauthorized),
            ConnectFollowUp::Report
        )]
        #[case::connect_transport(true, Err(ControlFailure::Transport), ConnectFollowUp::Report)]
        #[case::connect_unsupported(
            true,
            Err(ControlFailure::Unsupported),
            ConnectFollowUp::Report
        )]
        #[case::disconnect_ok(false, Ok(()), ConnectFollowUp::Done)]
        #[case::disconnect_not_connected(
            false,
            Err(ControlFailure::NotConnected),
            ConnectFollowUp::Done
        )]
        #[case::disconnect_unauthorized(
            false,
            Err(ControlFailure::Unauthorized),
            ConnectFollowUp::Report
        )]
        #[case::disconnect_transport(
            false,
            Err(ControlFailure::Transport),
            ConnectFollowUp::Report
        )]
        #[case::disconnect_unsupported(
            false,
            Err(ControlFailure::Unsupported),
            ConnectFollowUp::Report
        )]
        fn follows_direction_and_failure(
            #[case] connect: bool,
            #[case] outcome: ControlOutcome,
            #[case] expected: ConnectFollowUp,
        ) {
            assert_eq!(ConnectFollowUp::resolve(connect, &outcome), expected);
        }
    }

    struct Applied {
        screens: Vec<Screen>,
        error_toasts: usize,
    }

    fn apply(
        cx: &mut TestAppContext,
        hub: &Hub,
        connect: bool,
        outcome: ControlOutcome,
    ) -> Applied {
        cx.update(|cx| cx.set_global(Toasts::new()));
        let log = cx.update(|cx| nav_log(&hub.view, cx));
        hub.view.update(cx, |view, cx| {
            view.apply_connect_outcome(kick(), connect, outcome, cx)
        });
        Applied {
            screens: log.read_with(cx, |log, _| log.screens()),
            error_toasts: cx.update(|cx| error_toasts(cx)),
        }
    }

    mod connect_outcome {
        use super::*;

        #[rstest]
        #[case::hub(false)]
        #[case::welcome(true)]
        fn missing_sign_in_opens_integration_page(#[case] welcome: bool) {
            in_test_app(move |cx| {
                let rt = runtime();
                let hub = mount_as(cx, &rt, welcome);

                let applied = apply(cx, &hub, true, Err(ControlFailure::NotConnected));

                assert_eq!(
                    (applied.screens, applied.error_toasts),
                    (vec![Screen::BuiltinDetail(kick())], 0)
                );
            });
        }

        #[rstest]
        #[case::connect_transport(true, ControlFailure::Transport)]
        #[case::connect_unauthorized(true, ControlFailure::Unauthorized)]
        #[case::disconnect_transport(false, ControlFailure::Transport)]
        fn failure_toasts_error_and_stays_put(
            #[case] connect: bool,
            #[case] failure: ControlFailure,
        ) {
            in_test_app(move |cx| {
                let rt = runtime();
                let hub = mount(cx, &rt);

                let applied = apply(cx, &hub, connect, Err(failure));

                assert_eq!((applied.screens, applied.error_toasts), (Vec::new(), 1));
            });
        }

        #[rstest]
        #[case::connected(true, Ok(()))]
        #[case::disconnected(false, Ok(()))]
        #[case::disconnect_while_not_connected(false, Err(ControlFailure::NotConnected))]
        fn settled_change_neither_navigates_nor_toasts(
            #[case] connect: bool,
            #[case] outcome: ControlOutcome,
        ) {
            in_test_app(move |cx| {
                let rt = runtime();
                let hub = mount(cx, &rt);

                let applied = apply(cx, &hub, connect, outcome);

                assert_eq!((applied.screens, applied.error_toasts), (Vec::new(), 0));
            });
        }
    }

    const CARD_WINDOW_W: f32 = 1200.0;
    const CARD_WINDOW_H: f32 = 600.0;
    const CARD_FOOTER_BAND: std::ops::Range<f32> = 150.0..400.0;
    const CARD_SCAN_STEP_X: f32 = 16.0;
    const CARD_SCAN_STEP_Y: f32 = 6.0;

    #[gpui::test]
    fn failed_cards_retry_with_or_without_disclaimer(cx: &mut TestAppContext) {
        let rt = runtime();
        let storage = rt.block_on(sandboxed_provider());
        let (settings, mut writes) = test_backend();
        let supervisor = idle_supervisor(&rt, settings.settings_repo(), &[twitch(), kick()]);
        pump(&rt);
        while writes.try_recv().is_ok() {}
        let launch = HubLaunch {
            supervisor,
            builtins: BuiltinRegistry::default(),
            backend: Arc::clone(&storage),
            sub_actions: Arc::new(owned_sub_actions(&[])),
            triggers: Arc::new(owned_triggers(&[])),
            rt_handle: rt.handle().clone(),
            pre_connection: PreConnectionPorts::default(),
        };
        let focus = declaration_of(&kick()).map(|declaration| declaration.category);
        assert_eq!(
            focus,
            declaration_of(&twitch()).map(|declaration| declaration.category),
            "both cards must share the focused section"
        );
        install_presentation(cx);
        let failed = LifecycleStates::from([
            (
                twitch(),
                LifecycleState::Failed(crate::test_support::start_failure("boom")),
            ),
            (
                kick(),
                LifecycleState::Failed(crate::test_support::start_failure("boom")),
            ),
        ]);
        let (_view, vcx) = cx.add_window_view(|_, cx| {
            let lifecycle = cx.new(|_| IntegrationLifecycle::new(failed));
            let connectivity = cx.new(|_| PlatformConnectivity::default());
            IntegrationsHubView::new(focus, lifecycle, connectivity, launch, cx)
        });
        vcx.simulate_resize(gpui::size(px(CARD_WINDOW_W), px(CARD_WINDOW_H)));
        vcx.run_until_parked();

        click_grid(
            vcx,
            ClickArea {
                x: 0.0..CARD_WINDOW_W,
                y: CARD_FOOTER_BAND,
                step_x: CARD_SCAN_STEP_X,
                step_y: CARD_SCAN_STEP_Y,
            },
        );
        let mut retried: HashSet<IntegrationId> = HashSet::new();
        pump_until(&rt, || {
            retried.extend(
                std::iter::from_fn(|| writes.try_recv().ok())
                    .filter(|(_, value)| value == "true")
                    .filter_map(|(key, _)| {
                        [twitch(), kick()]
                            .into_iter()
                            .find(|id| key == integration_enabled_key(id))
                    }),
            );
            retried.len() == 2
        });

        assert_eq!(retried, HashSet::from([twitch(), kick()]));
    }

    struct Refused(&'static str);

    #[async_trait::async_trait]
    impl LiveConnection for Refused {
        fn connect_failure(&self) -> Option<MessageRef> {
            Some(MessageRef::new(MessageCode::from_static(
                self.0,
                "connect_refused",
            )))
        }

        async fn disconnect(&self) -> ControlOutcome {
            Ok(())
        }
    }

    const OBS_REFUSED: &str =
        "OBS is not accepting connections. Start OBS and turn on its WebSocket server.";
    const VTUBE_REFUSED: &str =
        "VTube Studio is not accepting connections. Start it and turn on the API in its settings.";

    fn vtube() -> IntegrationId {
        IntegrationId::new("vtube")
    }

    fn shown_hub(obs_refused: bool, vtube_refused: bool) -> Arc<LaidOutText> {
        shown_texts(move |cx| {
            let rt = runtime();
            let storage = rt.block_on(sandboxed_provider());
            let (settings, _writes) = test_backend();
            let running = [twitch(), obs(), vtube()];
            let supervisor = idle_supervisor(&rt, settings.settings_repo(), &running);
            let obs_install_seed = ObsInstallSeed::new(Default::default());
            if obs_refused {
                obs_install_seed.install_connection(Arc::new(Refused("obs")));
            }
            let vtube_install_seed = VTubeInstallSeed::new(Default::default());
            if vtube_refused {
                vtube_install_seed.install_connection(Arc::new(Refused("vtube")));
            }
            let launch = HubLaunch {
                supervisor,
                builtins: BuiltinRegistry::default(),
                backend: Arc::clone(&storage),
                sub_actions: Arc::new(owned_sub_actions(&[])),
                triggers: Arc::new(owned_triggers(&[])),
                rt_handle: rt.handle().clone(),
                pre_connection: PreConnectionStandIns::default()
                    .connect_failures(obs(), Arc::new(obs_install_seed))
                    .connect_failures(vtube(), Arc::new(vtube_install_seed))
                    .ports(),
            };
            install_presentation(cx);
            let states = LifecycleStates::from(running.map(|id| (id, LifecycleState::Running)));
            let (_view, vcx) = cx.add_window_view(|_, cx| {
                let lifecycle = cx.new(|_| IntegrationLifecycle::new(states));
                let connectivity = cx.new(|_| PlatformConnectivity::default());
                IntegrationsHubView::new(None, lifecycle, connectivity, launch, cx)
            });
            vcx.run_until_parked();
        })
    }

    mod connect_failure {
        use super::*;

        #[rstest]
        #[case::obs_refused(true, false)]
        #[case::vtube_refused(false, true)]
        #[case::none_refused(false, false)]
        fn shows_on_own_card_only(#[case] obs_refused: bool, #[case] vtube_refused: bool) {
            let shown = shown_hub(obs_refused, vtube_refused);

            assert_eq!(
                (shown.shows(OBS_REFUSED), shown.shows(VTUBE_REFUSED)),
                (obs_refused, vtube_refused),
            );
        }
    }
}
