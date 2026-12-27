use forge_components::Density;
use forge_components::FONT_MD;
use forge_components::FONT_META;
use forge_components::FONT_ROW;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::spacing;
use std::sync::Arc;

use forge_components::OverflowRevealingFocus;
use forge_components::{
    ActivePresentation, BORDER_THIN, BreadcrumbCrumb, FONT_XS, FONT_XXS, ForgePalette, Icon,
    KeyActivated, Radius, ghost_button_with_icon, health_tile, icon, integration_inactive_badge,
    page_frame, primary_button_with_icon, radius, scaled, tr,
};
use forge_platform_core::{ConnectionAffordance, IntegrationDeclaration};
use forge_registry::ReferencingAction;
use forge_registry::{IntegrationReferences, SubActionRegistry, TriggerRegistry};
use forge_storage::{DataProvider, has_credentials_for};
use forge_types::IntegrationId;
use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, EventEmitter, FontWeight, Pixels,
    Rems, SharedString, Subscription, Window, div, prelude::*, px, relative,
};

use crate::hub_card::card_status_badge;
use crate::hub_card::hub_tile;
use crate::integration_catalog::{detail_warning_of, look_of, notice_text};
use crate::integration_lifecycle::{CardStatus, IntegrationLifecycle};
use crate::integration_references::load_references;
use forge_components::grow_cell;
use forge_host::declaration_of;
use forge_ui_base::NavRequested;
use forge_ui_base::Screen;

use crate::hub_crumb::hub_crumb;
use forge_components::{PushToast, ToastKind};
use forge_host::BuiltinObject;
use forge_integration_lifecycle::{IntegrationSlot, IntegrationStartError, LifecycleState};
use forge_ui_base::integration_name;

const BODY_PAD_V: Pixels = px(18.0);
const BODY_PAD_H: Pixels = px(22.0);
const HERO_PAD_H: Pixels = px(18.0);
const HERO_MB: Rems = design_rems(14.0);
const HERO_TILE: Rems = design_rems(48.0);
const HERO_IDENTITY_MIN_W: Rems = design_rems(240.0);
const HERO_TITLE: Rems = FONT_MD;
const HERO_TITLE_MB: Rems = design_rems(2.0);
const DISCLAIMER_ICON: Rems = design_rems(11.0);
const DISCLAIMER_ICON_MT: Rems = design_rems(2.0);
const DISCLAIMER_LINE_HEIGHT: f32 = 1.45;
const DISCLAIMER_MB: Rems = design_rems(14.0);
const PANEL_GAP: Pixels = px(12.0);
const AFFECTED_WEIGHT: f32 = 1.4;
const KEPT_WEIGHT: f32 = 1.0;
const PANEL_MIN_W: Rems = design_rems(260.0);
const PANEL_HEAD_PAD_H: Pixels = px(14.0);
const PANEL_TITLE: Rems = FONT_ROW;
const PANEL_TITLE_GAP: Pixels = px(7.0);
const PANEL_TITLE_ICON: Rems = design_rems(14.0);
const EMPTY_PAD_V: Pixels = px(18.0);
const ROW_PAD_V: Pixels = px(7.0);
const ROW_HINT: Rems = FONT_META;
const ROW_CHEVRON: Rems = design_rems(13.0);
const KEPT_PAD_TOP: Pixels = px(8.0);
const KEPT_PAD_BOTTOM: Pixels = px(12.0);
const KEPT_ROW_GAP: Pixels = px(8.0);
const KEPT_ICON: Rems = design_rems(12.0);

pub struct DisabledLaunch {
    pub slot: Option<IntegrationSlot<BuiltinObject>>,
    pub backend: Arc<dyn DataProvider>,
    pub sub_actions: Arc<SubActionRegistry>,
    pub triggers: Arc<TriggerRegistry>,
    pub rt_handle: tokio::runtime::Handle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    Credentials,
}

pub struct IntegrationDisabledView {
    id: IntegrationId,
    declaration: Option<IntegrationDeclaration>,
    lifecycle: Entity<IntegrationLifecycle>,
    launch: DisabledLaunch,
    references: IntegrationReferences,
    kept: Vec<Kept>,
    _lifecycle_observer: Subscription,
}

impl EventEmitter<NavRequested> for IntegrationDisabledView {}

impl IntegrationDisabledView {
    pub fn new(
        id: IntegrationId,
        lifecycle: Entity<IntegrationLifecycle>,
        launch: DisabledLaunch,
        cx: &mut Context<Self>,
    ) -> Self {
        let observer = cx.observe(&lifecycle, |_, _, cx| cx.notify());
        let mut view = Self {
            declaration: declaration_of(&id),
            id,
            lifecycle,
            launch,
            references: IntegrationReferences::default(),
            kept: Vec::new(),
            _lifecycle_observer: observer,
        };
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.launch.backend);
        let sub_actions = Arc::clone(&self.launch.sub_actions);
        let triggers = Arc::clone(&self.launch.triggers);
        let id = self.id.clone();
        let rt_handle = self.launch.rt_handle.clone();
        let load = async move {
            let references = match load_references(backend.as_ref(), &sub_actions, &triggers).await
            {
                Ok(mut all) => all.remove(&id).unwrap_or_default(),
                Err(e) => {
                    tracing::warn!(integration = %id, error = %e, "could not count integration references");
                    IntegrationReferences::default()
                }
            };
            let credentials = backend.credentials_repo();
            let has_credentials = match has_credentials_for(credentials.as_ref(), &id).await {
                Ok(present) => present,
                Err(e) => {
                    tracing::warn!(integration = %id, error = %e, "could not check stored credentials");
                    false
                }
            };
            (references, has_credentials)
        };
        forge_ui_base::run_async(
            &rt_handle,
            load,
            |view, (references, has_credentials), cx| {
                view.apply_loaded(references, has_credentials);
                cx.notify();
            },
            cx,
        );
    }

    fn apply_loaded(&mut self, references: IntegrationReferences, has_credentials: bool) {
        self.references = references;
        self.kept = if has_credentials {
            vec![Kept::Credentials]
        } else {
            Vec::new()
        };
    }

    fn enable(&mut self, cx: &mut Context<Self>) {
        let Some(slot) = self.launch.slot.clone() else {
            return;
        };
        forge_ui_base::run_async(
            &self.launch.rt_handle,
            async move { slot.set_enabled(true).await },
            |this, outcome, cx| this.apply_enable_outcome(outcome, cx),
            cx,
        );
    }

    fn apply_enable_outcome(
        &mut self,
        outcome: Result<LifecycleState, IntegrationStartError>,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = outcome {
            tracing::warn!(integration = %self.id, error = %e, "could not enable the integration");
            cx.push_toast(
                ToastKind::Error,
                tr!("integration_enable_failed", name = self.name().to_string()),
            );
        }
    }

    fn go(&mut self, screen: Screen, cx: &mut Context<Self>) {
        cx.emit(NavRequested(screen));
    }

    fn name(&self) -> SharedString {
        integration_name(&self.id)
    }

    fn state(&self, cx: &Context<Self>) -> LifecycleState {
        self.lifecycle.read(cx).state_of(&self.id)
    }

    fn crumbs(&self, cx: &mut Context<Self>) -> Vec<BreadcrumbCrumb> {
        let category = self.declaration.as_ref().map(|d| d.category);
        vec![hub_crumb(category, cx), BreadcrumbCrumb::leaf(self.name())]
    }

    fn hero(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let name = self.name();
        let starting = matches!(
            self.state(cx),
            LifecycleState::Starting | LifecycleState::Stopping
        );
        let all =
            ghost_button_with_icon(Icon::LayoutGrid, tr!("integration_disabled_all"), palette)
                .on_click(
                    "integration-disabled-all",
                    cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.go(Screen::Integrations(None), cx)
                    }),
                );
        let enable = primary_button_with_icon(
            Icon::Power,
            tr!("integration_disabled_enable", name = name.to_string()),
            palette,
        )
        .busy(starting)
        .on_click(
            "integration-disabled-enable",
            cx.listener(|this, _: &ClickEvent, _, cx| this.enable(cx)),
        );
        hero_card(
            &self.id,
            tr!("integration_disabled_title", name = name.to_string()),
            div()
                .text_size(FONT_XS)
                .text_color(palette.text_muted)
                .child(tr!("integration_disabled_lead"))
                .into_any_element(),
            vec![all.into_any_element(), enable.into_any_element()],
            palette,
            density,
            cx,
        )
    }

    fn disclaimer(&self, palette: &ForgePalette, density: Density, cx: &App) -> Option<AnyElement> {
        disclaimer_block(&self.id, palette, density, cx)
    }
}

pub(crate) fn hero_card(
    id: &IntegrationId,
    title: String,
    lead: AnyElement,
    actions: Vec<AnyElement>,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> AnyElement {
    let look = look_of(id, palette);
    let identity = div()
        .flex_1()
        .min_w(HERO_IDENTITY_MIN_W)
        .flex()
        .items_center()
        .gap(spacing(Spacing::Md, density))
        .child(hub_tile(
            look.tile_glyph(),
            look.tint,
            true,
            HERO_TILE,
            palette,
            cx,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(cx.body_family())
                .child(
                    div()
                        .mb(HERO_TITLE_MB)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(HERO_TITLE)
                        .text_color(palette.text_primary)
                        .child(title),
                )
                .child(lead),
        );
    div()
        .mb(HERO_MB)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(spacing(Spacing::Md, density))
        .py(spacing(Spacing::Md, density))
        .px(scaled(HERO_PAD_H, density))
        .bg(palette.shell)
        .border(BORDER_THIN)
        .border_color(palette.border_regular)
        .rounded(radius(Radius::Md))
        .child(identity)
        .child(
            div()
                .ml_auto()
                .flex()
                .flex_wrap()
                .justify_end()
                .items_center()
                .gap(spacing(Spacing::Md, density))
                .children(actions),
        )
        .into_any_element()
}

pub(crate) fn disclaimer_block(
    id: &IntegrationId,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Option<AnyElement> {
    disclaimer_line(id, palette, density, cx)
        .map(|line| div().mb(DISCLAIMER_MB).child(line).into_any_element())
}

pub fn disclaimer_line(
    id: &IntegrationId,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> Option<AnyElement> {
    let notice = detail_warning_of(id)?;
    Some(
        div()
            .flex()
            .items_start()
            .gap(spacing(Spacing::Xs, density))
            .font_family(cx.body_family())
            .text_size(FONT_XXS)
            .line_height(relative(DISCLAIMER_LINE_HEIGHT))
            .text_color(palette.text_muted)
            .child(div().mt(DISCLAIMER_ICON_MT).child(icon(
                Icon::AlertTriangle,
                DISCLAIMER_ICON,
                palette.warning,
            )))
            .child(div().flex_1().min_w_0().child(notice_text(&notice)))
            .into_any_element(),
    )
}

impl IntegrationDisabledView {
    fn affected(&self, palette: &ForgePalette, cx: &mut Context<Self>) -> AnyElement {
        let density = cx.density();
        let name = self.name();
        let total = self.references.total();
        let head = panel_head(palette, density)
            .justify_between()
            .child(panel_title(
                Icon::AlertTriangle,
                palette.warning,
                tr!("integration_disabled_affected"),
                palette,
                density,
                cx,
            ))
            .child(
                div()
                    .font_family(cx.mono_family())
                    .text_size(FONT_XXS)
                    .text_color(palette.text_faint)
                    .child(SharedString::from(total.to_string())),
            );
        let body = if total == 0 {
            empty_line(
                tr!("integration_disabled_unused", name = name.to_string()),
                palette,
                density,
                cx,
            )
            .py(scaled(EMPTY_PAD_V, density))
            .into_any_element()
        } else {
            let mut rows = div().py(spacing(Spacing::Xs, density)).flex().flex_col();
            for (index, action) in self.references.actions.iter().enumerate() {
                rows = rows.child(self.affected_action_row(index, action, palette, density, cx));
            }
            if self.references.triggers > 0 {
                rows = rows.child(self.affected_triggers_row(palette, density, cx));
            }
            rows.into_any_element()
        };
        panel(palette).child(head).child(body).into_any_element()
    }

    fn affected_action_row(
        &self,
        index: usize,
        action: &ReferencingAction,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        affected_row(
            ElementId::NamedInteger("integration-disabled-action".into(), index as u64),
            palette,
            density,
        )
        .child(health_tile(Icon::PlugOff, palette.warning))
        .child(
            div()
                .flex_none()
                .font_family(cx.mono_family())
                .text_size(FONT_XS)
                .text_color(palette.text_primary)
                .child(SharedString::from(action.name.clone())),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(cx.body_family())
                .text_size(ROW_HINT)
                .text_color(palette.text_faint)
                .child(tr!(
                    "integration_disabled_steps_fail",
                    name = self.name().to_string()
                )),
        )
        .child(icon(Icon::ChevronRight, ROW_CHEVRON, palette.text_faint))
        .key_activated(palette.text_primary)
        .on_click({
            let action_id = action.id;
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.go(Screen::Actions(Some(action_id)), cx)
            })
        })
    }

    fn affected_triggers_row(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        affected_row("integration-disabled-triggers".into(), palette, density)
            .child(integration_inactive_badge(
                tr!("integration_inactive_short"),
                palette,
                density,
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_secondary)
                    .child(tr!(
                        "integration_disabled_triggers_idle",
                        count = i64::try_from(self.references.triggers).unwrap_or(i64::MAX)
                    )),
            )
            .child(icon(Icon::ChevronRight, ROW_CHEVRON, palette.text_faint))
            .key_activated(palette.text_primary)
            .on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| this.go(Screen::Triggers(None), cx)),
            )
    }

    fn kept_panel(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        let head = panel_head(palette, density).child(panel_title(
            Icon::Lock,
            palette.success,
            tr!("integration_disabled_kept"),
            palette,
            density,
            cx,
        ));
        let mut body = div()
            .pt(scaled(KEPT_PAD_TOP, density))
            .pb(scaled(KEPT_PAD_BOTTOM, density))
            .px(scaled(PANEL_HEAD_PAD_H, density))
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density));
        if self.kept.is_empty() {
            body = body.child(empty_line(
                tr!("integration_disabled_nothing_kept"),
                palette,
                density,
                cx,
            ));
        }
        for kept in &self.kept {
            let label = match kept {
                Kept::Credentials => match self.declaration.as_ref().map(|d| d.connection) {
                    Some(ConnectionAffordance::Connectable) => tr!("integration_kept_sign_in"),
                    _ => tr!("integration_kept_credentials"),
                },
            };
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(scaled(KEPT_ROW_GAP, density))
                    .font_family(cx.body_family())
                    .text_size(FONT_XS)
                    .text_color(palette.text_secondary)
                    .child(icon(Icon::Check, KEPT_ICON, palette.success))
                    .child(label),
            );
        }
        panel(palette).child(head).child(body).into_any_element()
    }
}

fn panel(palette: &ForgePalette) -> gpui::Div {
    div()
        .w_full()
        .flex()
        .h_full()
        .flex_col()
        .bg(palette.elevated)
        .border(BORDER_THIN)
        .border_color(palette.border_regular)
        .rounded(radius(Radius::Md))
        .overflow_hidden()
}

fn panel_head(palette: &ForgePalette, density: Density) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .py(spacing(Spacing::Sm, density))
        .px(scaled(PANEL_HEAD_PAD_H, density))
        .border_b(BORDER_THIN)
        .border_color(palette.border_regular)
}

fn panel_title(
    glyph: Icon,
    tint: gpui::Rgba,
    label: String,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(scaled(PANEL_TITLE_GAP, density))
        .font_family(cx.body_family())
        .font_weight(FontWeight::MEDIUM)
        .text_size(PANEL_TITLE)
        .text_color(palette.text_primary)
        .child(icon(glyph, PANEL_TITLE_ICON, tint))
        .child(label)
}

fn empty_line(text: String, palette: &ForgePalette, density: Density, cx: &App) -> gpui::Div {
    div()
        .px(scaled(PANEL_HEAD_PAD_H, density))
        .font_family(cx.body_family())
        .text_size(FONT_XS)
        .italic()
        .text_color(palette.text_faint)
        .child(text)
}

fn affected_row(
    id: ElementId,
    palette: &ForgePalette,
    density: Density,
) -> gpui::Stateful<gpui::Div> {
    let hover = palette.surface_overlay;
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .flex()
        .items_center()
        .gap(spacing(Spacing::Sm, density))
        .py(scaled(ROW_PAD_V, density))
        .px(scaled(PANEL_HEAD_PAD_H, density))
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
}

impl Render for IntegrationDisabledView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let density = cx.density();
        let palette = cx.palette();
        let status =
            CardStatus::resolve(&self.state(cx), ConnectionAffordance::Connectionless, false);
        let badge = card_status_badge(&status, &palette, density, cx);

        let panels = div()
            .w_full()
            .flex()
            .flex_wrap()
            .gap(scaled(PANEL_GAP, density))
            .child(grow_cell(self.affected(&palette, cx), AFFECTED_WEIGHT).min_w(PANEL_MIN_W))
            .child(
                grow_cell(self.kept_panel(&palette, density, cx), KEPT_WEIGHT).min_w(PANEL_MIN_W),
            );

        let body = div()
            .id("integration-disabled-scroll")
            .flex_1()
            .overflow_y_revealing_focus()
            .bg(palette.base)
            .child(
                div()
                    .w_full()
                    .py(scaled(BODY_PAD_V, density))
                    .px(scaled(BODY_PAD_H, density))
                    .child(self.hero(&palette, cx))
                    .children(self.disclaimer(&palette, density, cx))
                    .child(panels),
            );

        let crumbs = self.crumbs(cx);
        page_frame(crumbs, &palette).header_right(badge).body(body)
    }
}

#[cfg(test)]
mod tests {

    use std::ops::Deref;

    use forge_storage::{CredentialId, integration_enabled_key};
    use forge_types::ActionId;
    use gpui::{TestAppContext, size};

    use super::*;
    use crate::test_support::{
        click_selector, idle_supervisor, link, owned_sub_actions, owned_triggers, pump, runtime,
        sandboxed_provider, seed_action, seed_trigger, settle_until, test_backend, toggled_step,
    };
    use forge_components::Presentation;
    use forge_integration_lifecycle::LifecycleStates;
    use forge_registry::ReferencingAction;

    const OBS_SCENE: &str = "obs.scene.set";
    const TWITCH_CHAT: &str = "twitch.chat";
    const WINDOW_W: f32 = 1000.0;
    const WINDOW_H: f32 = 800.0;
    const FIRST_ACTION_ROW: &str = "integration-disabled-action-0";

    fn obs() -> IntegrationId {
        IntegrationId::new("obs")
    }

    fn kick() -> IntegrationId {
        IntegrationId::new("kick")
    }

    fn seeded_storage(
        rt: &tokio::runtime::Runtime,
    ) -> (impl Deref<Target = Arc<dyn DataProvider>>, ActionId) {
        rt.block_on(async {
            let storage = sandboxed_provider().await;
            let scene = seed_action(&storage, "Scene", vec![toggled_step(OBS_SCENE, true)]).await;
            let chat = seed_trigger(&storage, TWITCH_CHAT).await;
            link(&storage, scene, chat).await;
            (storage.credentials_repo())
                .store(&CredentialId::new("obs:password"), "hunter2")
                .await
                .unwrap();
            (storage, scene)
        })
    }

    fn open(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        storage: &Arc<dyn DataProvider>,
        id: IntegrationId,
        slot: Option<IntegrationSlot<BuiltinObject>>,
    ) -> Entity<IntegrationDisabledView> {
        let launch = DisabledLaunch {
            slot,
            backend: Arc::clone(storage),
            sub_actions: Arc::new(owned_sub_actions(&[(OBS_SCENE, "obs")])),
            triggers: Arc::new(owned_triggers(&[(TWITCH_CHAT, "twitch")])),
            rt_handle: rt.handle().clone(),
        };
        cx.update(|cx| {
            let lifecycle = cx.new(|_| IntegrationLifecycle::new(LifecycleStates::new()));
            cx.new(|cx| IntegrationDisabledView::new(id, lifecycle, launch, cx))
        })
    }

    fn page_settles(
        cx: &mut TestAppContext,
        rt: &tokio::runtime::Runtime,
        view: &Entity<IntegrationDisabledView>,
        loaded: impl Fn(&IntegrationDisabledView) -> bool,
    ) {
        settle_until(cx, rt, |cx| view.read_with(cx, |view, _| loaded(view)));
    }

    mod page {
        use super::*;

        #[gpui::test]
        fn lists_affected_actions(cx: &mut TestAppContext) {
            let rt = runtime();
            let (storage, scene) = seeded_storage(&rt);
            let view = open(cx, &rt, &storage, obs(), None);

            page_settles(cx, &rt, &view, |view| !view.kept.is_empty());

            view.read_with(cx, |view, _| {
                assert_eq!(
                    view.references.actions,
                    vec![ReferencingAction {
                        id: scene,
                        name: "Scene".to_owned(),
                    }]
                );
                assert_eq!(view.references.triggers, 0);
            });
        }

        #[gpui::test]
        fn lists_kept_sign_in(cx: &mut TestAppContext) {
            let rt = runtime();
            let (storage, _) = seeded_storage(&rt);
            let view = open(cx, &rt, &storage, obs(), None);

            page_settles(cx, &rt, &view, |view| !view.kept.is_empty());

            view.read_with(cx, |view, _| assert_eq!(view.kept, vec![Kept::Credentials]));
        }

        #[gpui::test]
        fn lists_nothing_when_integration_unused(cx: &mut TestAppContext) {
            let rt = runtime();
            let (storage, _) = seeded_storage(&rt);
            let view = open(cx, &rt, &storage, kick(), None);
            view.update(cx, |view, _| {
                view.apply_loaded(
                    IntegrationReferences {
                        actions: vec![ReferencingAction {
                            id: ActionId::new(),
                            name: "stale".to_owned(),
                        }],
                        triggers: 1,
                    },
                    true,
                )
            });

            page_settles(cx, &rt, &view, |view| view.kept.is_empty());

            view.read_with(cx, |view, _| assert_eq!(view.references.total(), 0));
        }

        #[gpui::test]
        fn enable_switches_integration_on(cx: &mut TestAppContext) {
            let rt = runtime();
            let (storage, _) = seeded_storage(&rt);
            let (settings, mut writes) = test_backend();
            let supervisor = idle_supervisor(&rt, settings.settings_repo(), &[obs()]);
            pump(&rt);
            while writes.try_recv().is_ok() {}
            let view = open(cx, &rt, &storage, obs(), supervisor.slot(&obs()));

            view.update(cx, |view, cx| view.enable(cx));
            pump(&rt);

            let written: Vec<_> = std::iter::from_fn(|| writes.try_recv().ok()).collect();
            assert_eq!(
                written,
                vec![(integration_enabled_key(&obs()), "true".to_owned())]
            );
        }

        #[gpui::test]
        fn raises_error_toast_when_enable_fails(cx: &mut TestAppContext) {
            let rt = runtime();
            let (storage, _) = seeded_storage(&rt);
            let view = open(cx, &rt, &storage, obs(), None);
            cx.update(|cx| cx.set_global(forge_components::Toasts::new()));

            view.update(cx, |view, cx| {
                view.apply_enable_outcome(
                    Err(crate::test_support::start_failure("port in use")),
                    cx,
                )
            });

            assert_eq!(cx.update(|cx| crate::test_support::error_toasts(cx)), 1);
        }

        struct Heard {
            screens: Vec<Screen>,
            _sub: gpui::Subscription,
        }

        #[gpui::test]
        fn affected_action_click_opens_action(cx: &mut TestAppContext) {
            cx.update(|cx| {
                cx.set_global(Presentation::new(
                    forge_components::ThemeId::ForgeDefault,
                    forge_components::Density::Cozy,
                ))
            });
            let rt = runtime();
            let (storage, scene) = seeded_storage(&rt);
            let launch = DisabledLaunch {
                slot: None,
                backend: Arc::clone(&storage),
                sub_actions: Arc::new(owned_sub_actions(&[(OBS_SCENE, "obs")])),
                triggers: Arc::new(owned_triggers(&[(TWITCH_CHAT, "twitch")])),
                rt_handle: rt.handle().clone(),
            };
            let (view, vcx) = cx.add_window_view(|_window, cx| {
                let lifecycle = cx.new(|_| IntegrationLifecycle::new(LifecycleStates::new()));
                IntegrationDisabledView::new(obs(), lifecycle, launch, cx)
            });
            let heard = vcx.update(|_window, cx| {
                cx.new(|cx| Heard {
                    screens: Vec::new(),
                    _sub: cx.subscribe(&view, |heard: &mut Heard, _, event: &NavRequested, _| {
                        heard.screens.push(event.0.clone());
                    }),
                })
            });
            vcx.simulate_resize(size(px(WINDOW_W), px(WINDOW_H)));
            page_settles(vcx, &rt, &view, |view| !view.references.actions.is_empty());

            click_selector(vcx, FIRST_ACTION_ROW);

            assert_eq!(
                heard.read_with(vcx, |heard, _| heard.screens.clone()),
                vec![Screen::Actions(Some(scene))]
            );
        }
    }
}
