use forge_components::design_rems;
use std::ops::RangeInclusive;
use std::sync::Arc;

use forge_components::{
    ActivePresentation, DISABLED_OPACITY, Density, FONT_SM, FONT_XS, ForgePalette, Icon,
    InputEvent, KeyActivated, PushToast, Radius, SettingRow, Spacing, TextInput, ToastKind,
    error_row_with_retry, icon, icon_button, radius, setting_block, setting_groups, setting_row,
    setting_rows, spacing, toggle, tr,
};
use forge_script::{EngineConfig, ScriptHttpConfig, stored_script_http_allowed_domains};
use forge_storage::{
    Count, DataProvider, Flag, Setting, SettingsRepo, StorageError, read_setting_or_default,
    write_setting,
};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Rems, SharedString, Subscription, Window, div,
    prelude::*, px,
};

use crate::settings_pane_header::SettingsPaneHeader;
use forge_ui_base::SettingsSection;
use forge_ui_base::{
    Debounced, ErrorSink, Loadable, SLIDER_PERSIST_DEBOUNCE, SnapshotWriter, WriteOutcome,
};

const REMOVE_GLYPH: Rems = design_rems(11.0);
const NUMERIC_INPUT_WIDTH: Rems = design_rems(120.0);
const BYTES_PER_KIB: u64 = 1024;

const OP_LIMIT_RANGE: RangeInclusive<u64> = 1_000..=10_000_000;
const ENGINE_TIMEOUT_MS_RANGE: RangeInclusive<u64> = 50..=10_000;
const MAX_CALLS_RANGE: RangeInclusive<u64> = 1..=100;
const HTTP_TIMEOUT_MS_RANGE: RangeInclusive<u64> = 100..=30_000;
const MAX_RESPONSE_KIB_RANGE: RangeInclusive<u64> = 1..=10_240;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NumericSetting {
    OpLimit,
    EngineTimeoutMs,
    MaxCalls,
    HttpTimeoutMs,
    MaxResponseKib,
}

impl NumericSetting {
    const ALL: [NumericSetting; 5] = [
        NumericSetting::OpLimit,
        NumericSetting::EngineTimeoutMs,
        NumericSetting::MaxCalls,
        NumericSetting::HttpTimeoutMs,
        NumericSetting::MaxResponseKib,
    ];

    fn range(self) -> RangeInclusive<u64> {
        match self {
            NumericSetting::OpLimit => OP_LIMIT_RANGE,
            NumericSetting::EngineTimeoutMs => ENGINE_TIMEOUT_MS_RANGE,
            NumericSetting::MaxCalls => MAX_CALLS_RANGE,
            NumericSetting::HttpTimeoutMs => HTTP_TIMEOUT_MS_RANGE,
            NumericSetting::MaxResponseKib => MAX_RESPONSE_KIB_RANGE,
        }
    }

    fn declaration(self) -> &'static Setting<Count> {
        match self {
            NumericSetting::OpLimit => &forge_script::settings::OP_LIMIT,
            NumericSetting::EngineTimeoutMs => &forge_script::settings::TIMEOUT_MS,
            NumericSetting::MaxCalls => &forge_script::settings::HTTP_MAX_CALLS,
            NumericSetting::HttpTimeoutMs => &forge_script::settings::HTTP_TIMEOUT_MS,
            NumericSetting::MaxResponseKib => &forge_script::settings::HTTP_MAX_RESPONSE_BYTES,
        }
    }

    fn stored_value_from_text(self, text: &str) -> Option<u64> {
        let value = text
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|v| self.range().contains(v))?;
        Some(match self {
            NumericSetting::MaxResponseKib => value * BYTES_PER_KIB,
            _ => value,
        })
    }

    fn display_from_stored(self, stored: u64) -> u64 {
        match self {
            NumericSetting::MaxResponseKib => stored / BYTES_PER_KIB,
            _ => stored,
        }
    }

    fn label(self) -> String {
        match self {
            NumericSetting::OpLimit => tr!("settings_scripting_op_limit_label"),
            NumericSetting::EngineTimeoutMs => tr!("settings_scripting_engine_timeout_label"),
            NumericSetting::MaxCalls => tr!("settings_scripting_max_calls_label"),
            NumericSetting::HttpTimeoutMs => tr!("settings_scripting_http_timeout_label"),
            NumericSetting::MaxResponseKib => tr!("settings_scripting_max_response_label"),
        }
    }

    fn hint(self) -> String {
        match self {
            NumericSetting::OpLimit => tr!("settings_scripting_op_limit_hint"),
            NumericSetting::EngineTimeoutMs => tr!("settings_scripting_engine_timeout_hint"),
            NumericSetting::MaxCalls => tr!("settings_scripting_max_calls_hint"),
            NumericSetting::HttpTimeoutMs => tr!("settings_scripting_http_timeout_hint"),
            NumericSetting::MaxResponseKib => tr!("settings_scripting_max_response_hint"),
        }
    }

    fn range_error(self) -> String {
        let range = self.range();
        tr!(
            "settings_scripting_range_error",
            min = range.start().to_string(),
            max = range.end().to_string()
        )
    }
}

struct NumericField {
    setting: NumericSetting,
    input: Entity<TextInput>,
    debounce: Debounced,
    invalid: bool,
}

struct ScriptingSnapshot {
    allow_local: bool,
    core_allow_local: bool,
    stored_numbers: [(NumericSetting, u64); 5],
}

pub(crate) struct SettingsScriptingView {
    backend: Arc<dyn DataProvider>,
    rt_handle: tokio::runtime::Handle,
    allowed_domains: Loadable<Vec<String>>,
    domains_writer: SnapshotWriter,
    allow_local: bool,
    core_allow_local: bool,
    numeric: Vec<NumericField>,
    domain_draft: Entity<TextInput>,
    domain_invalid: bool,
    _subs: Vec<Subscription>,
}

const WILDCARD_LABEL_PREFIX: &str = "*.";
const SCHEME_SEPARATOR: &str = "://";

fn normalized_domain(raw: &str) -> Option<String> {
    let lowered = raw.trim().to_lowercase();
    let after_scheme = lowered
        .split_once(SCHEME_SEPARATOR)
        .map_or(lowered.as_str(), |(_, rest)| rest);
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host = authority.split(':').next().unwrap_or_default();
    let bare = host.strip_prefix(WILDCARD_LABEL_PREFIX).unwrap_or(host);
    (!bare.is_empty() && crate::settings_websocket::host_is_valid(bare)).then(|| host.to_owned())
}

impl SettingsScriptingView {
    pub(crate) fn new(
        backend: Arc<dyn DataProvider>,
        rt_handle: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> Self {
        let defaults = snapshot_defaults();

        let mut subs = Vec::new();
        let mut numeric = Vec::with_capacity(NumericSetting::ALL.len());
        for (setting, stored) in defaults.stored_numbers {
            let input = cx.new(|cx| {
                let mut input = TextInput::new("", cx).with_font_size(FONT_SM);
                input.set_content(setting.display_from_stored(stored).to_string(), cx);
                input
            });
            subs.push(
                cx.subscribe(&input, move |this, _input, event: &InputEvent, cx| {
                    if let InputEvent::Changed(text) | InputEvent::Submitted(text) = event {
                        this.commit_numeric(setting, text.as_ref(), cx);
                    }
                }),
            );
            numeric.push(NumericField {
                setting,
                input,
                debounce: Debounced::new(SLIDER_PERSIST_DEBOUNCE),
                invalid: false,
            });
        }

        let domain_draft = cx.new(|cx| {
            TextInput::new(tr!("settings_scripting_domains_placeholder"), cx)
                .with_font_size(FONT_SM)
                .read_only(true)
        });
        subs.push(cx.subscribe(
            &domain_draft,
            |this, _input, event: &InputEvent, cx| match event {
                InputEvent::Submitted(_) => this.add_domain(cx),
                InputEvent::Changed(_) => this.clear_domain_error(cx),
                _ => {}
            },
        ));

        let mut view = Self {
            backend,
            domains_writer: SnapshotWriter::new(&rt_handle),
            rt_handle,
            allowed_domains: Loadable::Loading,
            allow_local: defaults.allow_local,
            core_allow_local: defaults.core_allow_local,
            numeric,
            domain_draft,
            domain_invalid: false,
            _subs: subs,
        };
        view.load(cx);
        view.load_domains(cx);
        view
    }

    fn settings_repo(&self) -> Arc<dyn SettingsRepo> {
        self.backend.settings_repo()
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        forge_ui_base::run_async(
            &self.rt_handle,
            load_scripting_settings(self.settings_repo()),
            |this, snapshot, cx| this.apply_loaded(snapshot, cx),
            cx,
        );
    }

    fn load_domains(&mut self, cx: &mut Context<Self>) {
        self.allowed_domains = Loadable::Loading;
        self.domain_draft
            .update(cx, |input, cx| input.set_read_only(true, cx));
        forge_ui_base::run_async(
            &self.rt_handle,
            load_allowed_domains(self.settings_repo()),
            |this, result, cx| this.apply_domains(result, cx),
            cx,
        );
        cx.notify();
    }

    fn apply_domains(&mut self, result: Result<Vec<String>, StorageError>, cx: &mut Context<Self>) {
        if let Err(error) = &result {
            tracing::warn!(%error, "failed to load the script HTTP allowlist");
        }
        self.allowed_domains = Loadable::settled(result);
        let locked = !self.allowed_domains.is_loaded();
        self.domain_draft
            .update(cx, |input, cx| input.set_read_only(locked, cx));
        cx.notify();
    }

    fn apply_loaded(&mut self, snapshot: ScriptingSnapshot, cx: &mut Context<Self>) {
        self.allow_local = snapshot.allow_local;
        self.core_allow_local = snapshot.core_allow_local;
        for (setting, stored) in snapshot.stored_numbers {
            if let Some(field) = self.numeric.iter_mut().find(|f| f.setting == setting) {
                field.invalid = false;
                let text = setting.display_from_stored(stored).to_string();
                field.input.update(cx, |input, cx| {
                    input.set_content(text, cx);
                    input.set_invalid(false, cx);
                });
            }
        }
        cx.notify();
    }

    fn commit_numeric(&mut self, setting: NumericSetting, text: &str, cx: &mut Context<Self>) {
        let parsed = setting
            .stored_value_from_text(text)
            .and_then(|stored| u32::try_from(stored).ok());
        let repo = self.settings_repo();
        let handle = self.rt_handle.clone();
        let Some(field) = self.numeric.iter_mut().find(|f| f.setting == setting) else {
            return;
        };
        field.invalid = parsed.is_none();
        let invalid = field.invalid;
        field
            .input
            .update(cx, |input, cx| input.set_invalid(invalid, cx));
        if let Some(stored) = parsed {
            field.debounce.schedule_reporting(
                &handle,
                tr!("settings_scripting_persist_failed"),
                async move { write_setting(repo.as_ref(), setting.declaration(), &stored).await },
                ErrorSink::Toast,
                cx,
            );
        }
        cx.notify();
    }

    fn persist_domains(&self, domains: Vec<String>, cx: &mut Context<Self>) {
        let repo = self.settings_repo();
        self.domains_writer.write(
            async move {
                write_setting(
                    repo.as_ref(),
                    &forge_script::settings::HTTP_ALLOWED_DOMAINS,
                    &domains,
                )
                .await
            },
            Self::domains_write_settled,
            cx,
        );
    }

    fn domains_write_settled(&mut self, outcome: WriteOutcome, cx: &mut Context<Self>) {
        if let WriteOutcome::Failed(error) = outcome {
            cx.push_toast(
                ToastKind::Error,
                tr!(
                    "settings_scripting_domains_save_failed",
                    reason = error.text()
                ),
            );
            self.load_domains(cx);
        }
    }

    fn persist_flag(&self, setting: &'static Setting<Flag>, value: bool, cx: &mut Context<Self>) {
        let repo = self.settings_repo();
        forge_ui_base::report_failure(
            &self.rt_handle,
            async move { write_setting(repo.as_ref(), setting, &value).await },
            ErrorSink::Toast,
            tr!("settings_scripting_persist_failed"),
            cx,
        );
    }

    fn add_domain(&mut self, cx: &mut Context<Self>) {
        let draft = self.domain_draft.read(cx).content().trim().to_owned();
        if !self.allowed_domains.is_loaded() || draft.is_empty() {
            return;
        }
        let Some(normalized) = normalized_domain(&draft) else {
            self.domain_invalid = true;
            self.domain_draft
                .update(cx, |input, cx| input.set_invalid(true, cx));
            cx.notify();
            return;
        };
        self.clear_domain_error(cx);
        self.domain_draft.update(cx, |i, cx| i.clear(cx));
        let Some(domains) = self.allowed_domains.loaded_mut() else {
            return;
        };
        if !domains.contains(&normalized) {
            domains.push(normalized);
            let snapshot = domains.clone();
            self.persist_domains(snapshot, cx);
        }
        cx.notify();
    }

    fn clear_domain_error(&mut self, cx: &mut Context<Self>) {
        if self.domain_invalid {
            self.domain_invalid = false;
            self.domain_draft
                .update(cx, |input, cx| input.set_invalid(false, cx));
            cx.notify();
        }
    }

    fn remove_domain(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(domains) = self.allowed_domains.loaded_mut() else {
            return;
        };
        if index < domains.len() {
            domains.remove(index);
            let snapshot = domains.clone();
            self.persist_domains(snapshot, cx);
        }
        cx.notify();
    }

    fn toggle_allow_local(&mut self, cx: &mut Context<Self>) {
        self.allow_local = !self.allow_local;
        self.persist_flag(
            &forge_script::settings::HTTP_ALLOW_LOCAL,
            self.allow_local,
            cx,
        );
        cx.notify();
    }

    fn toggle_core_allow_local(&mut self, cx: &mut Context<Self>) {
        self.core_allow_local = !self.core_allow_local;
        self.persist_flag(
            &forge_engine::CORE_HTTP_ALLOW_LOCAL,
            self.core_allow_local,
            cx,
        );
        cx.notify();
    }

    fn numeric_row(
        &self,
        setting: NumericSetting,
        palette: &ForgePalette,
        density: Density,
    ) -> Option<SettingRow> {
        let field = self.numeric.iter().find(|f| f.setting == setting)?;
        let hint = if field.invalid {
            setting.range_error()
        } else {
            setting.hint()
        };
        let row = setting_row(
            setting.label(),
            Some(SharedString::from(hint)),
            div().w(NUMERIC_INPUT_WIDTH).child(field.input.clone()),
            palette,
            density,
        );
        Some(if field.invalid {
            row.hint_color(palette.danger)
        } else {
            row
        })
    }

    fn domain_list(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut chips = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(spacing(Spacing::Xxs, density));
        for (idx, domain) in self
            .allowed_domains
            .loaded()
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .enumerate()
        {
            chips = chips.child(self.domain_chip(idx, domain, palette, cx));
        }
        let failure = self.allowed_domains.failure().map(|reason| {
            error_row_with_retry(
                "settings-scripting-domains-retry",
                tr!("settings_scripting_domains_load_failed", reason = reason),
                palette,
                cx.listener(|this, _: &ClickEvent, _, cx| this.load_domains(cx)),
                density,
                cx,
            )
        });

        let add_btn = icon_button(Icon::Plus, palette).on_click(
            "settings-scripting-domain-add",
            cx.listener(|this, _: &ClickEvent, _, cx| this.add_domain(cx)),
        );

        let input_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(self.domain_draft.clone()),
            )
            .child(add_btn)
            .when(!self.allowed_domains.is_loaded(), |row| {
                row.opacity(DISABLED_OPACITY)
            });

        div()
            .flex()
            .flex_col()
            .gap(spacing(Spacing::Xs, density))
            .children(failure)
            .child(chips)
            .child(input_row)
    }

    fn domain_chip(
        &self,
        idx: usize,
        domain: &str,
        palette: &ForgePalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let density = cx.density();
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(spacing(Spacing::Xxs, density))
            .px(spacing(Spacing::Sm, density))
            .py(spacing(Spacing::Xxs, density))
            .rounded(radius(Radius::Pill))
            .bg(palette.surface_overlay)
            .child(
                div()
                    .font_family(cx.body_family())
                    .text_size(FONT_SM)
                    .text_color(palette.text_primary)
                    .child(domain.to_owned()),
            )
            .child(
                div()
                    .id(SharedString::from(format!(
                        "settings-scripting-domain-{idx}"
                    )))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .key_activated(palette.text_primary)
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_domain(idx, cx)),
                    )
                    .child(icon(Icon::X, REMOVE_GLYPH, palette.text_muted)),
            )
    }

    fn engine_block(&self, palette: &ForgePalette, density: Density, cx: &App) -> AnyElement {
        let rows = setting_rows(palette)
            .rows(
                [NumericSetting::OpLimit, NumericSetting::EngineTimeoutMs]
                    .into_iter()
                    .filter_map(|s| self.numeric_row(s, palette, density))
                    .map(IntoElement::into_any_element),
            )
            .in_card(palette);
        setting_block(
            tr!("settings_scripting_engine_section"),
            None,
            rows,
            palette,
            density,
            cx,
        )
        .into_any_element()
    }

    fn script_http_block(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let domains_hint = if self.domain_invalid {
            tr!("settings_scripting_domain_invalid")
        } else {
            tr!("settings_scripting_allowed_domains_hint")
        };
        let domains_row = setting_row(
            tr!("settings_scripting_allowed_domains_label"),
            Some(domains_hint.into()),
            self.domain_list(palette, density, cx),
            palette,
            density,
        )
        .stacked();
        let rows = setting_rows(palette)
            .row(if self.domain_invalid {
                domains_row.hint_color(palette.danger)
            } else {
                domains_row
            })
            .rows(
                [
                    NumericSetting::MaxCalls,
                    NumericSetting::HttpTimeoutMs,
                    NumericSetting::MaxResponseKib,
                ]
                .into_iter()
                .filter_map(|s| self.numeric_row(s, palette, density))
                .map(IntoElement::into_any_element),
            )
            .row(setting_row(
                tr!("settings_scripting_allow_local_label"),
                Some(tr!("settings_scripting_allow_local_description").into()),
                toggle(self.allow_local, palette).on_click(
                    "settings-scripting-allow-local",
                    cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_allow_local(cx)),
                ),
                palette,
                density,
            ))
            .in_card(palette);
        setting_block(
            tr!("settings_scripting_http_section"),
            None,
            with_ssrf_warning(rows, self.allow_local, palette, density, cx),
            palette,
            density,
            cx,
        )
        .into_any_element()
    }

    fn http_action_block(
        &self,
        palette: &ForgePalette,
        density: Density,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = setting_rows(palette)
            .row(setting_row(
                tr!("settings_scripting_core_allow_local_label"),
                Some(tr!("settings_scripting_core_allow_local_description").into()),
                toggle(self.core_allow_local, palette).on_click(
                    "settings-scripting-core-allow-local",
                    cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_core_allow_local(cx)),
                ),
                palette,
                density,
            ))
            .in_card(palette);
        setting_block(
            tr!("settings_scripting_http_action_section"),
            None,
            with_ssrf_warning(rows, self.core_allow_local, palette, density, cx),
            palette,
            density,
            cx,
        )
        .into_any_element()
    }
}

impl Render for SettingsScriptingView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let density = cx.density();

        div()
            .flex()
            .flex_col()
            .child(SettingsPaneHeader::new(SettingsSection::Scripting))
            .child(setting_groups(
                [
                    self.engine_block(&palette, density, cx),
                    self.script_http_block(&palette, density, cx),
                    self.http_action_block(&palette, density, cx),
                ],
                density,
            ))
    }
}

fn with_ssrf_warning(
    rows: impl IntoElement,
    allow_local: bool,
    palette: &ForgePalette,
    density: Density,
    cx: &App,
) -> impl IntoElement {
    let mut content = div()
        .flex()
        .flex_col()
        .gap(spacing(Spacing::Xs, density))
        .child(rows);
    if allow_local {
        content = content.child(
            div()
                .font_family(cx.body_family())
                .text_size(FONT_XS)
                .text_color(palette.danger)
                .child(tr!("settings_scripting_ssrf_warning")),
        );
    }
    content
}

fn snapshot_from(
    http: ScriptHttpConfig,
    engine: EngineConfig,
    core_allow_local: bool,
) -> ScriptingSnapshot {
    ScriptingSnapshot {
        stored_numbers: [
            (NumericSetting::OpLimit, engine.op_limit),
            (NumericSetting::EngineTimeoutMs, engine.wall_time_ms),
            (
                NumericSetting::MaxCalls,
                u64::from(http.max_calls_per_script),
            ),
            (NumericSetting::HttpTimeoutMs, u64::from(http.timeout_ms)),
            (
                NumericSetting::MaxResponseKib,
                u64::from(http.max_response_bytes),
            ),
        ],
        allow_local: http.allow_local,
        core_allow_local,
    }
}

fn snapshot_defaults() -> ScriptingSnapshot {
    snapshot_from(ScriptHttpConfig::default(), EngineConfig::default(), false)
}

async fn load_scripting_settings(repo: Arc<dyn SettingsRepo>) -> ScriptingSnapshot {
    let http = ScriptHttpConfig::read(repo.as_ref()).await;
    let engine = EngineConfig::read(repo.as_ref()).await;
    let core_allow_local =
        read_setting_or_default(repo.as_ref(), &forge_engine::CORE_HTTP_ALLOW_LOCAL).await;
    snapshot_from(http, engine, core_allow_local)
}

async fn load_allowed_domains(repo: Arc<dyn SettingsRepo>) -> Result<Vec<String>, StorageError> {
    stored_script_http_allowed_domains(repo.as_ref()).await
}
