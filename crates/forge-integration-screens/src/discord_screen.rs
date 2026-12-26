mod sections;

use forge_components::Density;
use forge_components::FONT_BADGE;
use forge_components::FONT_HERO;
use forge_components::FONT_LABEL;
use forge_components::FONT_MICRO;
use forge_components::FONT_XXS;
use forge_components::Spacing;
use forge_components::design_rems;
use forge_components::spacing;
use std::collections::HashSet;
use std::sync::Arc;

use forge_bus::EventBus;
use forge_components::OverflowRevealingFocus;
use forge_components::{
    ActivePresentation, BORDER_THIN, BreadcrumbCrumb, ConfirmTone, FONT_XS, ForgePalette, Icon,
    MenuPlacement, SectionLabel, ToastKind, badge, card, confirm_modal, fmt_display_relative, icon,
    menu_button, menu_divider, menu_item, overlay, pad_tile, page_frame, scaled, status_dot, tr,
};
use forge_discord::vocabulary::event_kinds as discord_kinds;
use forge_discord::{DiscordClient, DiscordSendHealth, WebhookPost};
use forge_storage::ActionRepo;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, Pixels, Point, Rems, Rgba, Subscription,
    Task, Window, div, prelude::*, px,
};
use time::OffsetDateTime;

use crate::discord_failure::discord_failure;
use crate::discord_webhook_modal::{
    DiscordWebhookModal, DiscordWebhookModalEvent, WebhookDraft, WebhookModalLaunch,
};
use crate::discord_webhooks::{WebhookRow, distinct_linked_actions, load_webhooks, name_is_taken};
use forge_components::PushToast;
use forge_components::{grow_cell, stat_card};
use forge_host::integrations::BuiltinObject;
use forge_integration_lifecycle::IntegrationSlot;
use forge_integration_presence::hub_crumb;
use forge_ui_base::NavRequested;
use forge_ui_base::RepoFailure;
use forge_ui_base::{BridgeFlow, Loadable, drain_events};
use forge_ui_base::{LoadNotice, NoticeWidth, load_notice};

const SCROLL_PAD_X: Pixels = px(22.0);
const SCROLL_PAD_Y: Pixels = px(18.0);

const HERO_PAD_V: Pixels = px(14.0);
const HERO_PAD_H: Pixels = px(18.0);
const HERO_GAP: Pixels = px(14.0);
const HERO_MARGIN_B: Pixels = px(14.0);
const HERO_TILE: Rems = design_rems(40.0);
const HERO_TILE_RADIUS: Rems = design_rems(10.0);
const HERO_GLYPH: Rems = design_rems(20.0);
const HERO_TITLE_FS: Rems = FONT_HERO;
const HERO_BLURB_MT: Rems = design_rems(1.0);

const COUNT_TILE: Rems = design_rems(26.0);
const COUNT_TILE_RADIUS: Rems = design_rems(7.0);
const COUNT_GLYPH: Rems = design_rems(13.0);
const COUNT_GAP: Pixels = px(8.0);
const COUNT_VALUE_FS: Rems = FONT_XS;
const COUNT_SUB_FS: Rems = FONT_MICRO;

const STAT_MARGIN_B: Pixels = px(14.0);

const COLUMN_GAP: Pixels = px(12.0);
const COLUMN_FLEX: f32 = 1.0;

const SECTION_HINT_FS: Rems = FONT_MICRO;

const ROW_PAD_V: Pixels = px(9.0);
const ROW_PAD_H: Pixels = px(12.0);
const ROW_GAP: Pixels = px(9.0);
const ROW_GLYPH: Rems = design_rems(13.0);
const ROW_NAME_MIN_W: Rems = design_rems(78.0);
const ROW_NAME_FS: Rems = FONT_XS;
const ROW_SUMMARY_FS: Rems = FONT_LABEL;
const ROW_DOT: Rems = design_rems(6.0);
const KIND_BADGE_FS: Rems = FONT_BADGE;
const POST_TIME_FS: Rems = FONT_XXS;
const EMPTY_PAD_V: Pixels = px(14.0);

const ADD_BAR_GLYPH: Rems = design_rems(13.0);

const FOOTER_FS: Rems = FONT_XXS;
const FOOTER_DOT: Rems = design_rems(6.0);
const FOOTER_PAD_V: Pixels = px(7.0);
const FOOTER_PAD_H: Pixels = px(14.0);
const FOOTER_MT: Rems = design_rems(14.0);
const FOOTER_SEPARATOR: &str = "·";

const HEADER_GAP: Pixels = px(5.0);
const HEADER_GLYPH: Rems = design_rems(13.0);
const HEADER_FS: Rems = FONT_LABEL;

const NO_VALUE: &str = "-";
const SUMMARY_INLINE_LIMIT: usize = 42;
const ACTION_JOIN: &str = ", ";

struct OpenModal {
    view: Entity<DiscordWebhookModal>,
    _sub: Subscription,
}

struct DeletePrompt {
    name: String,
    linked: usize,
}

struct DiscordServices {
    client: Arc<DiscordClient>,
    integration: Option<IntegrationSlot<BuiltinObject>>,
    action_repo: Arc<dyn ActionRepo>,
    rt_handle: tokio::runtime::Handle,
}

struct WebhooksData {
    rows: Vec<WebhookRow>,
    load: Loadable<()>,
    posts: Vec<WebhookPost>,
    health: DiscordSendHealth,
    saving: bool,
    testing_rows: HashSet<String>,
}

#[derive(Default)]
struct RowMenuState {
    open: Option<String>,
    click_pos: Option<Point<Pixels>>,
}

pub struct DiscordScreenView {
    services: DiscordServices,
    data: WebhooksData,
    row_menu: RowMenuState,
    modal: Option<OpenModal>,
    delete_prompt: Option<DeletePrompt>,
    _bus_bridge: Task<()>,
}

impl DiscordScreenView {
    pub fn new(
        client: Arc<DiscordClient>,
        integration: Option<IntegrationSlot<BuiltinObject>>,
        action_repo: Arc<dyn ActionRepo>,
        bus: Arc<EventBus>,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let bus_bridge = Self::spawn_bus_bridge(bus, cx);
        let mut view = Self {
            data: WebhooksData {
                rows: Vec::new(),
                load: Loadable::Loading,
                posts: client.recent_posts(),
                health: client.send_health(),
                saving: false,
                testing_rows: HashSet::new(),
            },
            services: DiscordServices {
                client,
                integration,
                action_repo,
                rt_handle,
            },
            row_menu: RowMenuState::default(),
            modal: None,
            delete_prompt: None,
            _bus_bridge: bus_bridge,
        };
        view.load(cx);
        view
    }

    fn spawn_bus_bridge(bus: Arc<EventBus>, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            drain_events(&bus, cx, move |batch, cx| {
                if !batch
                    .iter()
                    .any(|event| event.kind.starts_with(discord_kinds::PREFIX))
                {
                    return BridgeFlow::Continue;
                }
                match this.update(cx, |this, cx| this.refresh_from_client(cx)) {
                    Ok(()) => BridgeFlow::Continue,
                    Err(_) => BridgeFlow::Stop,
                }
            })
            .await;
        })
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let client = Arc::clone(&self.services.client);
        let actions = Arc::clone(&self.services.action_repo);
        forge_ui_base::run_async(
            &self.services.rt_handle,
            load_webhooks(client, actions),
            |this, result, cx| this.apply_webhooks(result, cx),
            cx,
        );
    }

    fn apply_webhooks(
        &mut self,
        result: Result<Vec<WebhookRow>, RepoFailure>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(rows) => {
                self.data.rows = rows;
                self.data.load = Loadable::Loaded(());
            }
            Err(failure) => {
                if !self.data.rows.is_empty() {
                    self.on_error(&failure.text(), cx);
                }
                self.data.load = Loadable::Failed(failure);
            }
        }
        self.refresh_from_client(cx);
    }

    fn retry_webhooks_load(&mut self, cx: &mut Context<Self>) {
        self.data.load = Loadable::Loading;
        self.load(cx);
        cx.notify();
    }

    fn refresh_from_client(&mut self, cx: &mut Context<Self>) {
        self.data.posts = self.services.client.recent_posts();
        self.data.health = self.services.client.send_health();
        cx.notify();
    }

    fn on_error(&mut self, message: &str, cx: &mut Context<Self>) {
        tracing::warn!(error = %message, "discord webhook operation failed");
        cx.push_toast(
            ToastKind::Error,
            tr!("discord_toast_error", message = message),
        );
        cx.notify();
    }

    fn last_send_at(&self) -> Option<OffsetDateTime> {
        self.data.posts.first().map(|post| post.sent_at)
    }

    fn linked_total(&self) -> usize {
        distinct_linked_actions(&self.data.rows)
    }

    fn linked_count(&self, name: &str) -> usize {
        self.data
            .rows
            .iter()
            .find(|row| row.name == name)
            .map_or(0, |row| row.linked_actions.len())
    }

    fn summary_of(row: &WebhookRow) -> String {
        if row.linked_actions.is_empty() {
            return tr!("discord_binding_no_actions");
        }
        let joined = row.linked_actions.join(ACTION_JOIN);
        if joined.chars().count() <= SUMMARY_INLINE_LIMIT {
            joined
        } else {
            tr!(
                "discord_binding_action_count",
                count = i64::try_from(row.linked_actions.len()).unwrap_or(i64::MAX)
            )
        }
    }

    fn open_add_modal(&mut self, cx: &mut Context<Self>) {
        self.open_modal(
            WebhookModalLaunch {
                original_name: None,
                name: String::new(),
                url: String::new(),
            },
            cx,
        );
    }

    fn edit_webhook(&mut self, name: String, cx: &mut Context<Self>) {
        self.row_menu.open = None;
        let client = Arc::clone(&self.services.client);
        let lookup = name.clone();
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move {
                client
                    .webhook_url(&lookup)
                    .await
                    .map_err(discord_failure)
                    .map(|url| (lookup, url))
            },
            |this, result, cx| match result {
                Ok((name, url)) => this.open_modal(
                    WebhookModalLaunch {
                        original_name: Some(name.clone()),
                        name,
                        url,
                    },
                    cx,
                ),
                Err(message) => this.on_error(&message.text(), cx),
            },
            cx,
        );
        cx.notify();
    }

    fn open_modal(&mut self, launch: WebhookModalLaunch, cx: &mut Context<Self>) {
        let view = cx.new(|cx| DiscordWebhookModal::new(launch, cx));
        let sub = cx.subscribe(&view, Self::on_modal_event);
        self.modal = Some(OpenModal { view, _sub: sub });
        self.row_menu.open = None;
        cx.notify();
    }

    fn close_modal(&mut self, cx: &mut Context<Self>) {
        self.modal = None;
        cx.notify();
    }

    fn on_modal_event(
        &mut self,
        _view: Entity<DiscordWebhookModal>,
        event: &DiscordWebhookModalEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            DiscordWebhookModalEvent::Save(draft) => self.save_webhook(draft, cx),
            DiscordWebhookModalEvent::Test(draft) => self.test_draft(draft, cx),
            DiscordWebhookModalEvent::Cancel => self.close_modal(cx),
        }
    }

    fn save_webhook(&mut self, draft: &WebhookDraft, cx: &mut Context<Self>) {
        if self.data.saving {
            return;
        }
        let name = draft.name.clone();
        if draft.original_name.is_none() && name_is_taken(&self.data.rows, &name) {
            cx.push_toast(
                ToastKind::Error,
                tr!("discord_toast_name_taken", name = name.as_str()),
            );
            cx.notify();
            return;
        }

        self.data.saving = true;
        let client = Arc::clone(&self.services.client);
        let url = draft.url.clone();
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move {
                client
                    .save_webhook(&name, &url)
                    .await
                    .map_err(discord_failure)
            },
            |this, result, cx| {
                this.data.saving = false;
                match result {
                    Ok(()) => {
                        this.close_modal(cx);
                        cx.push_toast(ToastKind::Success, tr!("discord_toast_saved"));
                        if let Some(integration) = &this.services.integration {
                            integration.request_enable();
                        }
                        this.load(cx);
                    }
                    Err(message) => this.on_error(&message.text(), cx),
                }
            },
            cx,
        );
    }

    fn test_draft(&mut self, draft: &WebhookDraft, cx: &mut Context<Self>) {
        let client = Arc::clone(&self.services.client);
        let name = draft.name.clone();
        let url = draft.url.clone();
        let content = tr!("discord_test_content");
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move {
                client
                    .post_test(&name, &url, &content)
                    .await
                    .map(|_| ())
                    .map_err(discord_failure)
            },
            |this, result, cx| {
                if let Some(open) = &this.modal {
                    open.view
                        .update(cx, |modal, cx| modal.set_testing(false, cx));
                }
                this.report_test(result, cx);
            },
            cx,
        );
    }

    fn test_webhook(&mut self, name: String, cx: &mut Context<Self>) {
        self.row_menu.open = None;
        if !self.data.testing_rows.insert(name.clone()) {
            cx.notify();
            return;
        }
        let settled_name = name.clone();
        let client = Arc::clone(&self.services.client);
        let content = tr!("discord_test_content");
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move {
                client
                    .post_text(&name, &content, forge_discord::MentionPolicy::default())
                    .await
                    .map(|_| ())
                    .map_err(discord_failure)
            },
            move |this, result, cx| {
                this.data.testing_rows.remove(&settled_name);
                this.report_test(result, cx);
            },
            cx,
        );
        cx.notify();
    }

    fn report_test(&mut self, result: Result<(), RepoFailure>, cx: &mut Context<Self>) {
        match result {
            Ok(()) => cx.push_toast(ToastKind::Success, tr!("discord_toast_test_sent")),
            Err(message) => cx.push_toast(
                ToastKind::Error,
                tr!("discord_toast_test_failed", message = message.text()),
            ),
        }
        self.refresh_from_client(cx);
    }

    fn prompt_delete(&mut self, name: String, cx: &mut Context<Self>) {
        self.row_menu.open = None;
        self.delete_prompt = Some(DeletePrompt {
            linked: self.linked_count(&name),
            name,
        });
        cx.notify();
    }

    fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.delete_prompt = None;
        cx.notify();
    }

    fn confirm_delete(&mut self, cx: &mut Context<Self>) {
        let Some(prompt) = self.delete_prompt.take() else {
            return;
        };
        let client = Arc::clone(&self.services.client);
        let name = prompt.name;
        forge_ui_base::run_async(
            &self.services.rt_handle,
            async move {
                client
                    .delete_webhook(&name)
                    .await
                    .map(|_| ())
                    .map_err(discord_failure)
            },
            |this, result, cx| match result {
                Ok(()) => {
                    cx.push_toast(ToastKind::Success, tr!("discord_toast_deleted"));
                    this.load(cx);
                }
                Err(message) => this.on_error(&message.text(), cx),
            },
            cx,
        );
        cx.notify();
    }

    fn toggle_menu(&mut self, name: &str, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.row_menu.open = if self.row_menu.open.as_deref() == Some(name) {
            None
        } else {
            self.row_menu.click_pos = Some(position);
            Some(name.to_owned())
        };
        cx.notify();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.row_menu.open = None;
        cx.notify();
    }
}

impl EventEmitter<NavRequested> for DiscordScreenView {}

impl Render for DiscordScreenView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();

        let header_right = div()
            .flex()
            .items_center()
            .gap(scaled(HEADER_GAP, density))
            .child(icon(Icon::BrandDiscord, HEADER_GLYPH, palette.brand))
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(HEADER_FS)
                    .text_color(palette.text_muted)
                    .child(tr!(
                        "discord_header_summary",
                        webhooks = i64::try_from(self.data.rows.len()).unwrap_or(i64::MAX),
                        actions = i64::try_from(self.linked_total()).unwrap_or(i64::MAX)
                    )),
            );

        let columns = div()
            .w_full()
            .flex()
            .items_start()
            .gap(scaled(COLUMN_GAP, density))
            .child(grow_cell(self.render_bindings(&palette, cx), COLUMN_FLEX))
            .child(grow_cell(
                self.render_posts(&palette, density, cx),
                COLUMN_FLEX,
            ));

        let body = div()
            .id("discord-scroll")
            .flex_1()
            .h_full()
            .overflow_y_revealing_focus()
            .bg(palette.base)
            .child(
                div()
                    .w_full()
                    .py(scaled(SCROLL_PAD_Y, density))
                    .px(scaled(SCROLL_PAD_X, density))
                    .flex()
                    .flex_col()
                    .child(self.render_hero(&palette, density, cx))
                    .child(self.render_stats(&palette, density, cx))
                    .child(columns)
                    .child(self.render_footer(&palette, density, cx)),
            );

        let frame = page_frame(
            vec![
                hub_crumb(Some(forge_discord::DISCORD_INTEGRATION.category), cx),
                BreadcrumbCrumb::leaf(tr!("discord_hero_title")),
            ],
            &palette,
        )
        .header_right(header_right)
        .density(density)
        .body(body);

        let prompt = self
            .delete_prompt
            .as_ref()
            .map(|prompt| self.render_delete_confirm(prompt, &palette, cx));

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.base)
            .child(frame)
            .children(self.modal.as_ref().map(|open| open.view.clone()))
            .children(prompt)
    }
}
