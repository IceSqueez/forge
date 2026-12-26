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
use forge_host::integration_catalog::{declaration_of, declarations};
use forge_host::integrations::{BuiltinObject, BuiltinRegistry, ObsInstallSeed, VTubeInstallSeed};
use forge_integration_lifecycle::{IntegrationSupervisor, LifecycleState};
use forge_integration_presence::LiveDetailRequested;
use forge_integration_presence::{CardStatus, IntegrationLifecycle, is_desired_on};
use forge_integration_presence::{CoreFeature, core_features, disclaimer_of, look_of, tint_color};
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
    pub obs_install_seed: ObsInstallSeed,
    pub vtube_install_seed: VTubeInstallSeed,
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
        if *id == forge_obs::OBS_INTEGRATION.id {
            self.launch.obs_install_seed.connect_failure()
        } else if *id == forge_vtube::VTUBE_INTEGRATION.id {
            self.launch.vtube_install_seed.connect_failure()
        } else {
            None
        }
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

        let disclaimer = disclaimer_of(&id);
        let note = self.card_note(&id, &status, disclaimer.as_ref(), palette, cx);
        let footer_retry =
            Self::footer_retry(&id, &status, disclaimer.is_some(), palette, density, cx);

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
