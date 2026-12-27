use std::collections::BTreeMap;
use std::fmt;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use forge_types::{
    HEALTH_VIEWERS, IntegrationId, MessageCode, MessageRef, SubActionStep, UserText, Variant,
    VerbatimText,
};

use crate::collections::{CollectionId, CollectionRevisions};
use crate::credential_state::CredentialState;
use crate::option_source::OptionListId;
use forge_events::ConnectionState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SectionIcon(pub(crate) String);

impl SectionIcon {
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthText {
    Text(UserText),
    Count(u64),
    Span(Duration),
    Connection(ConnectionState),
}

impl HealthText {
    pub fn placeholder() -> Self {
        Self::Text(UserText::Verbatim(VerbatimText::new("-")))
    }
}

impl From<MessageRef> for HealthText {
    fn from(message: MessageRef) -> Self {
        Self::Text(UserText::Message(message))
    }
}

impl From<VerbatimText> for HealthText {
    fn from(text: VerbatimText) -> Self {
        Self::Text(UserText::Verbatim(text))
    }
}

impl From<UserText> for HealthText {
    fn from(text: UserText) -> Self {
        Self::Text(text)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HealthValue {
    Status {
        label: HealthText,
        active: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<HealthText>,
    },
    Text {
        primary: HealthText,
        secondary: Option<HealthText>,
    },
    Pair {
        left: HealthText,
        right: HealthText,
    },
    Ratio {
        used: u64,
        total: u64,
        reset_hint: Option<HealthText>,
    },
    Count {
        value: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct HealthMetricId(MessageCode);

impl HealthMetricId {
    pub const VIEWERS: Self = Self::new(HEALTH_VIEWERS);

    pub const fn new(label: MessageCode) -> Self {
        Self(label)
    }

    pub fn label(&self) -> MessageRef {
        MessageRef::new(self.0.clone())
    }
}

impl fmt::Display for HealthMetricId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthMetric {
    pub id: HealthMetricId,
    pub value: HealthValue,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthDelta {
    pub metric: HealthMetricId,
    pub new_value: HealthValue,
}

pub type HealthStream = Pin<Box<dyn futures_core::Stream<Item = HealthDelta> + Send + 'static>>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Positive,
    Caution,
    Critical,
    Muted,
    Accent,
    Subtle,
    Info,
    ThemeBrand,
    Highlight,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrailingToken {
    Badge(UserText, Tone),
    Icon(SectionIcon, Tone),
    Label(UserText),
    TintedLabel(UserText, Tone),
    ActionIcon {
        icon: SectionIcon,
        tint: Tone,
        step: SubActionStep,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowAction {
    Play,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ContentListItem {
    pub icon: SectionIcon,
    pub icon_tint: Option<Tone>,
    pub name: String,
    pub name_is_identifier: bool,
    pub active: bool,
    pub active_label: Option<UserText>,
    pub trailing: Vec<TrailingToken>,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_click: Option<SubActionStep>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowSpacing {
    #[default]
    Standard,
    Relaxed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContentList {
    pub title: UserText,
    pub icon: SectionIcon,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_tint: Option<Tone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline_label: Option<UserText>,
    pub count_label: Option<UserText>,
    pub visible_rows: Option<u16>,
    #[serde(default)]
    pub row_spacing: RowSpacing,
    #[serde(default)]
    pub refreshable: bool,
    pub items: Arc<[ContentListItem]>,
    pub footer: Option<ListFooter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyValueRow {
    pub icon: SectionIcon,
    pub name: UserText,
    pub tag: Option<UserText>,
    pub action: Option<RowAction>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveRow {
    pub name: String,
    pub active: bool,
    pub mode_label: Option<UserText>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BannerLevel {
    Warning,
    Info,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionStatus {
    Active,
    Degraded,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionRow {
    pub kind: String,
    pub name: UserText,
    pub status: SubscriptionStatus,
    pub version: Option<String>,
    pub event_count: Option<u64>,
    pub error_label: Option<UserText>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeroBadgeTone {
    Neutral,
    Positive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeroBadge {
    pub label: UserText,
    pub tone: HeroBadgeTone,
    pub is_identifier: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListFooter {
    pub cta_label: Option<UserText>,
    pub trailing_label: Option<UserText>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfoField {
    pub label: UserText,
    pub value: UserText,
    pub value_is_identifier: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthLevel {
    Good,
    Ok,
    Bad,
    NoData,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthBar {
    pub fraction: f32,
    pub label: UserText,
    pub level: HealthLevel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatColumn {
    pub label: UserText,
    pub value: UserText,
    pub subtitle: UserText,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DetailSection {
    TwoColumnLists {
        left: Box<ContentList>,
        right: Box<ContentList>,
    },
    KeyValueList {
        title: UserText,
        icon: SectionIcon,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon_tint: Option<Tone>,
        items: Vec<KeyValueRow>,
    },
    ActiveItemList {
        title: UserText,
        icon: SectionIcon,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon_tint: Option<Tone>,
        items: Vec<ActiveRow>,
    },
    WarningBanner {
        level: BannerLevel,
        title: UserText,
        body: UserText,
        cta: Option<UserText>,
    },
    SubscriptionList {
        title: UserText,
        icon: SectionIcon,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon_tint: Option<Tone>,
        items: Arc<[SubscriptionRow]>,
        footer: Option<ListFooter>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        banner: Option<UserText>,
    },
    ScopesList {
        title: UserText,
        icon: SectionIcon,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon_tint: Option<Tone>,
        scopes: Arc<[String]>,
        footer: Option<ListFooter>,
    },
    InfoCard {
        title: UserText,
        live: bool,
        fields: Vec<InfoField>,
        health_bar: Option<HealthBar>,
    },
    StatsGrid {
        title: UserText,
        icon: SectionIcon,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon_tint: Option<Tone>,
        columns: Vec<StatColumn>,
    },
    TwoColumn {
        left: Box<DetailSection>,
        right: Box<DetailSection>,
    },
    ChipGrid {
        title: UserText,
        icon: SectionIcon,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon_tint: Option<Tone>,
        chip_icon: SectionIcon,
        items: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickActionAccent {
    #[default]
    Brand,
    Success,
    Warning,
    Info,
    Bits,
    AccentPinkLight,
    Danger,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickActionChoiceOption {
    pub value: String,
    pub label: UserText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickActionChoiceSource {
    Static(Vec<QuickActionChoiceOption>),
    OptionList(OptionListId),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickActionFieldKind {
    Text,
    Multiline,
    MultilineList,
    Toggle,
    Choice(QuickActionChoiceSource),
    Int { min: i64, max: i64 },
}

impl QuickActionFieldKind {
    pub fn accepts(&self, value: &QuickActionFieldValue) -> bool {
        match (self, value) {
            (
                Self::Text | Self::Multiline | Self::MultilineList,
                QuickActionFieldValue::Text(_),
            )
            | (Self::Toggle, QuickActionFieldValue::Toggle(_)) => true,
            (
                Self::Choice(QuickActionChoiceSource::Static(options)),
                QuickActionFieldValue::Text(text),
            ) => text.is_empty() || options.iter().any(|option| option.value == *text),
            (Self::Choice(_), QuickActionFieldValue::Text(_)) => true,
            (Self::Int { min, max }, QuickActionFieldValue::Int(number)) => {
                (*min..=*max).contains(number)
            }
            _ => false,
        }
    }

    fn marshal(&self, value: &QuickActionFieldValue) -> Variant {
        match (self, value) {
            (Self::MultilineList, QuickActionFieldValue::Text(text)) => Variant::Array(
                text.lines()
                    .map(|line| Variant::String(line.to_owned()))
                    .collect(),
            ),
            (_, QuickActionFieldValue::Text(text)) => Variant::String(text.clone()),
            (_, QuickActionFieldValue::Toggle(toggle)) => Variant::Bool(*toggle),
            (_, QuickActionFieldValue::Int(n)) => Variant::Int(*n),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickActionFieldValue {
    Text(String),
    Toggle(bool),
    Int(i64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuickActionField {
    pub key: String,
    pub label: UserText,
    pub kind: QuickActionFieldKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<QuickActionFieldValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<UserText>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<UserText>,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub reads_current: bool,
}

impl QuickActionField {
    pub fn required(self) -> Self {
        Self {
            required: true,
            ..self
        }
    }

    pub fn reads_current(self) -> Self {
        Self {
            reads_current: true,
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickActionLiveness {
    #[default]
    Unknown,
    Live,
    Absent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickActionGroup {
    pub label: UserText,
    pub icon: SectionIcon,
    #[serde(default)]
    pub accent: QuickActionAccent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuickAction {
    pub label: UserText,
    pub icon: SectionIcon,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_reason: Option<UserText>,
    #[serde(default)]
    pub liveness: QuickActionLiveness,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<QuickActionGroup>,
    #[serde(default)]
    pub destructive: bool,
    #[serde(default)]
    pub accent: QuickActionAccent,
    pub subaction_template: SubActionStep,
    #[serde(default)]
    pub fields: Vec<QuickActionField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<CollectionId>,
}

impl QuickAction {
    pub fn is_runnable(&self) -> bool {
        self.enabled && self.liveness != QuickActionLiveness::Absent
    }

    pub fn current_value_keys(&self) -> Vec<String> {
        self.fields
            .iter()
            .filter(|field| field.reads_current)
            .map(|field| field.key.clone())
            .collect()
    }

    pub fn first_mismatched_field(
        &self,
        values: &BTreeMap<String, QuickActionFieldValue>,
    ) -> Option<&QuickActionField> {
        self.fields.iter().find(|field| {
            values
                .get(&field.key)
                .or(field.default.as_ref())
                .is_some_and(|value| !field.kind.accepts(value))
        })
    }

    pub fn merge_config(&self, values: &BTreeMap<String, QuickActionFieldValue>) -> SubActionStep {
        let mut step = self.subaction_template.clone();
        for field in &self.fields {
            if let Some(value) = values.get(&field.key).or(field.default.as_ref()) {
                step.config
                    .insert(field.key.clone(), field.kind.marshal(value));
            }
        }
        step
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityFlags {
    pub limited: bool,
    pub label: Option<UserText>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeaderAction {
    Reconnect,
    RefreshToken,
    Disconnect,
    Settings,
}

pub trait BuiltinStatus: Send + Sync {
    fn id(&self) -> &IntegrationId;
    fn display_name(&self) -> &str;
    fn version(&self) -> Option<String>;
    fn connection(&self) -> ConnectionState;
    fn uptime(&self) -> Option<Duration>;
    fn endpoint(&self) -> Option<UserText>;
    fn capability_flags(&self) -> CapabilityFlags;
    fn header_actions(&self) -> Vec<HeaderAction>;
    fn token_expiry(&self) -> Option<SystemTime> {
        None
    }
    fn limitation_ends_at(&self) -> Option<SystemTime> {
        None
    }
    fn name_badges(&self) -> Vec<HeroBadge> {
        Vec::new()
    }
    fn hero_name(&self) -> Option<String> {
        None
    }
    fn activity_count(&self) -> Option<usize> {
        None
    }
    fn connect_failure(&self) -> Option<MessageRef> {
        None
    }
    fn credential_state(&self) -> CredentialState;
    fn status_revisions(&self) -> Option<CollectionRevisions>;
}

pub const HEALTH_CHANNEL_CAPACITY: usize = 16;

pub trait BuiltinHealth: Send + Sync {
    fn metrics(&self) -> [HealthMetric; 4];
    fn stream(&self) -> HealthStream;
}

pub trait BuiltinContent: Send + Sync {
    fn sections(&self) -> Vec<DetailSection>;

    fn request_refresh(&self) {}

    fn content_revisions(&self) -> Option<CollectionRevisions>;
}

pub trait QuickActions: Send + Sync {
    fn actions(&self) -> Vec<QuickAction>;

    fn revisions(&self) -> Option<CollectionRevisions> {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlFailure {
    NotConnected,
    Unauthorized,
    Unsupported,
    Transport,
}

impl fmt::Display for ControlFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reason = match self {
            Self::NotConnected => "not connected",
            Self::Unauthorized => "authorization expired or revoked",
            Self::Unsupported => "operation not supported by this integration",
            Self::Transport => "connection transport error",
        };
        f.write_str(reason)
    }
}

impl std::error::Error for ControlFailure {}

pub type ControlOutcome = Result<(), ControlFailure>;

#[async_trait]
pub trait BuiltinControl: Send + Sync {
    async fn reconnect(&self) -> ControlOutcome;
    async fn disconnect(&self) -> ControlOutcome;
    async fn refresh_token(&self) -> ControlOutcome;
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_types::Variant;
    use rstest::rstest;

    use super::*;

    fn content_list_fixture(title: &str) -> ContentList {
        ContentList {
            title: VerbatimText::new(title).into(),
            icon: SectionIcon::new("list"),
            icon_tint: None,
            inline_label: None,
            count_label: Some(VerbatimText::new("3").into()),
            visible_rows: Some(8),
            row_spacing: RowSpacing::Standard,
            refreshable: false,
            items: vec![ContentListItem {
                icon: SectionIcon::new("camera"),
                icon_tint: Some(Tone::Accent),
                name: "Main Scene".to_owned(),
                name_is_identifier: false,
                active: true,
                active_label: Some(VerbatimText::new("LIVE").into()),
                trailing: vec![
                    TrailingToken::Badge(VerbatimText::new("HD").into(), Tone::Positive),
                    TrailingToken::TintedLabel(VerbatimText::new("-12.3 dB").into(), Tone::Subtle),
                ],
                enabled: true,
                on_click: None,
            }]
            .into(),
            footer: None,
        }
    }

    fn qa_template(config: BTreeMap<String, Variant>) -> SubActionStep {
        SubActionStep {
            kind_id: "test.kind".to_owned(),
            config,
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        }
    }

    fn qa_field(
        key: &str,
        kind: QuickActionFieldKind,
        default: Option<QuickActionFieldValue>,
    ) -> QuickActionField {
        QuickActionField {
            key: key.to_owned(),
            label: VerbatimText::new(key).into(),
            kind,
            default,
            placeholder: None,
            hint: None,
            required: false,
            reads_current: false,
        }
    }

    fn qa_with(template: SubActionStep, fields: Vec<QuickActionField>) -> QuickAction {
        QuickAction {
            label: VerbatimText::new("A").into(),
            icon: SectionIcon::new("x"),
            enabled: true,
            locked_reason: None,
            liveness: QuickActionLiveness::Unknown,
            group: None,
            destructive: false,
            accent: QuickActionAccent::default(),
            subaction_template: template,
            fields,
            collection: None,
        }
    }

    fn static_choice(values: &[&str]) -> QuickActionFieldKind {
        QuickActionFieldKind::Choice(QuickActionChoiceSource::Static(
            values
                .iter()
                .map(|value| QuickActionChoiceOption {
                    value: (*value).to_owned(),
                    label: forge_types::VerbatimText::new(*value).into(),
                })
                .collect(),
        ))
    }

    fn text(value: &str) -> QuickActionFieldValue {
        QuickActionFieldValue::Text(value.to_owned())
    }

    mod control_failure {
        use super::*;

        #[rstest]
        fn display_carries_no_transport_detail(
            #[values(
                ControlFailure::NotConnected,
                ControlFailure::Unauthorized,
                ControlFailure::Unsupported,
                ControlFailure::Transport
            )]
            failure: ControlFailure,
        ) {
            let shown = failure.to_string();

            for shape in ["http://", "https://", "://", "Bearer ", "token=", "?", "@"] {
                assert!(!shown.contains(shape), "{shape:?} in {shown}");
            }
        }
    }

    mod health_delta {
        use super::*;

        #[test]
        fn metric_id_serializes_as_bare_string() {
            let delta = HealthDelta {
                metric: HealthMetricId::VIEWERS,
                new_value: HealthValue::Ratio {
                    used: 450,
                    total: 800,
                    reset_hint: None,
                },
            };

            let json = serde_json::to_value(&delta).unwrap();

            assert_eq!(json["metric"], serde_json::json!("common.health_viewers"));
        }
    }

    mod header_action {
        use super::*;

        #[rstest]
        #[case::reconnect(HeaderAction::Reconnect, r#""reconnect""#)]
        #[case::refresh_token(HeaderAction::RefreshToken, r#""refresh_token""#)]
        #[case::disconnect(HeaderAction::Disconnect, r#""disconnect""#)]
        #[case::settings(HeaderAction::Settings, r#""settings""#)]
        fn serializes_to_wire_tag(#[case] action: HeaderAction, #[case] wire: &str) {
            assert_eq!(serde_json::to_string(&action).unwrap(), wire);
        }

        #[rstest]
        #[case::reconnect(HeaderAction::Reconnect, r#""reconnect""#)]
        #[case::refresh_token(HeaderAction::RefreshToken, r#""refresh_token""#)]
        #[case::disconnect(HeaderAction::Disconnect, r#""disconnect""#)]
        #[case::settings(HeaderAction::Settings, r#""settings""#)]
        fn parses_from_wire_tag(#[case] action: HeaderAction, #[case] wire: &str) {
            assert_eq!(serde_json::from_str::<HeaderAction>(wire).unwrap(), action);
        }
    }

    mod content_list {
        use super::*;

        #[test]
        fn json_omits_absent_inline_label() {
            let json = serde_json::to_string(&content_list_fixture("Scenes")).unwrap();
            assert!(!json.contains("inline_label"), "unexpected key in {json}");
        }

        #[test]
        fn json_without_header_options_loads_compact_row_defaults() {
            let json = r#"{
                "title": { "verbatim": "Scenes" },
                "icon": "list",
                "count_label": null,
                "visible_rows": null,
                "items": [],
                "footer": null
            }"#;

            let list: ContentList = serde_json::from_str(json).unwrap();

            assert_eq!(list.inline_label, None);
            assert_eq!(list.row_spacing, RowSpacing::Standard);
            assert!(!list.refreshable);
        }
    }

    mod quick_action {
        use super::*;

        #[test]
        fn legacy_json_missing_new_fields_loads_defaults() {
            let legacy = serde_json::json!({
                "label": { "verbatim": "Switch to Main" },
                "icon": "play",
                "enabled": true,
                "subaction_template": serde_json::to_value(qa_template(BTreeMap::new())).unwrap(),
            });

            let action: QuickAction = serde_json::from_value(legacy).unwrap();

            assert!(action.locked_reason.is_none());
            assert!(action.group.is_none());
            assert!(!action.destructive);
            assert_eq!(action.accent, QuickActionAccent::Brand);
            assert!(action.collection.is_none());
        }

        #[rstest]
        #[case::enabled_unknown(true, QuickActionLiveness::Unknown, true)]
        #[case::enabled_live(true, QuickActionLiveness::Live, true)]
        #[case::enabled_absent(true, QuickActionLiveness::Absent, false)]
        #[case::disabled_unknown(false, QuickActionLiveness::Unknown, false)]
        #[case::disabled_live(false, QuickActionLiveness::Live, false)]
        #[case::disabled_absent(false, QuickActionLiveness::Absent, false)]
        fn runs_unless_disabled_or_target_known_absent(
            #[case] enabled: bool,
            #[case] liveness: QuickActionLiveness,
            #[case] expected: bool,
        ) {
            let action = QuickAction {
                enabled,
                liveness,
                ..qa_with(qa_template(BTreeMap::new()), Vec::new())
            };

            assert_eq!(action.is_runnable(), expected);
        }

        #[test]
        fn current_value_keys_lists_only_marked_fields_in_field_order() {
            let action = qa_with(
                qa_template(BTreeMap::new()),
                vec![
                    qa_field("zeta", QuickActionFieldKind::Text, None).reads_current(),
                    qa_field("alpha", QuickActionFieldKind::Text, None),
                    qa_field("mid", QuickActionFieldKind::Text, None).reads_current(),
                ],
            );

            assert_eq!(action.current_value_keys(), vec!["zeta", "mid"]);
        }
    }

    mod merge_config {
        use super::*;

        fn titled(default: Option<QuickActionFieldValue>) -> QuickAction {
            qa_with(
                qa_template(BTreeMap::new()),
                vec![qa_field("title", QuickActionFieldKind::Text, default)],
            )
        }

        #[test]
        fn prefers_supplied_value_over_field_default() {
            let action = titled(Some(text("default title")));
            let values = BTreeMap::from([("title".to_owned(), text("user title"))]);

            let merged = action.merge_config(&values);

            assert_eq!(
                merged.config.get("title"),
                Some(&Variant::String("user title".to_owned()))
            );
        }

        #[test]
        fn falls_back_to_field_default_when_value_is_absent() {
            let action = titled(Some(text("default title")));

            let merged = action.merge_config(&BTreeMap::new());

            assert_eq!(
                merged.config.get("title"),
                Some(&Variant::String("default title".to_owned()))
            );
        }

        #[test]
        fn keeps_template_value_when_field_has_neither_value_nor_default() {
            let template = qa_template(BTreeMap::from([(
                "reason".to_owned(),
                Variant::String("template value".to_owned()),
            )]));
            let action = qa_with(
                template,
                vec![qa_field("reason", QuickActionFieldKind::Text, None)],
            );

            let merged = action.merge_config(&BTreeMap::new());

            assert_eq!(
                merged.config.get("reason"),
                Some(&Variant::String("template value".to_owned()))
            );
        }

        #[test]
        fn adds_no_key_for_field_without_value_or_default() {
            let action = titled(None);

            let merged = action.merge_config(&BTreeMap::new());

            assert_eq!(merged.config.get("title"), None);
        }
    }

    mod marshal {
        use super::*;

        #[rstest]
        #[case::text(QuickActionFieldKind::Text, text("hi"), Variant::String("hi".to_owned()))]
        #[case::multiline(
            QuickActionFieldKind::Multiline,
            text("a\nb"),
            Variant::String("a\nb".to_owned())
        )]
        #[case::toggle_on(
            QuickActionFieldKind::Toggle,
            QuickActionFieldValue::Toggle(true),
            Variant::Bool(true)
        )]
        #[case::toggle_off(
            QuickActionFieldKind::Toggle,
            QuickActionFieldValue::Toggle(false),
            Variant::Bool(false)
        )]
        #[case::static_choice(
            static_choice(&["primary"]),
            text("primary"),
            Variant::String("primary".to_owned())
        )]
        #[case::int(
            QuickActionFieldKind::Int { min: 15, max: 1800 },
            QuickActionFieldValue::Int(60),
            Variant::Int(60)
        )]
        fn scalar_kind_produces_matching_scalar_variant(
            #[case] kind: QuickActionFieldKind,
            #[case] value: QuickActionFieldValue,
            #[case] expected: Variant,
        ) {
            assert_eq!(kind.marshal(&value), expected);
        }

        #[rstest]
        #[case::single_line("one", &["one"])]
        #[case::several_lines("a\nb\nc", &["a", "b", "c"])]
        #[case::blank_middle_line("a\n\nb", &["a", "", "b"])]
        #[case::trailing_newline("a\nb\n", &["a", "b"])]
        #[case::empty("", &[])]
        fn multiline_list_splits_text_into_array_per_line(
            #[case] input: &str,
            #[case] lines: &[&str],
        ) {
            let expected = Variant::Array(
                lines
                    .iter()
                    .map(|line| Variant::String((*line).to_owned()))
                    .collect(),
            );

            assert_eq!(
                QuickActionFieldKind::MultilineList.marshal(&text(input)),
                expected
            );
        }
    }

    mod choice_source {
        use super::*;

        #[test]
        fn option_list_keeps_snake_case_wire_tag() {
            let source = QuickActionChoiceSource::OptionList(OptionListId::new("obs.scenes"));
            let wire = serde_json::json!({ "option_list": "obs.scenes" });

            assert_eq!(serde_json::to_value(&source).unwrap(), wire);
            assert_eq!(
                serde_json::from_value::<QuickActionChoiceSource>(wire).unwrap(),
                source
            );
        }
    }

    mod accepts {
        use super::*;

        #[rstest]
        #[case::low(QuickActionFieldValue::Int(1), true)]
        #[case::high(QuickActionFieldValue::Int(10), true)]
        #[case::below_low(QuickActionFieldValue::Int(0), false)]
        #[case::above_high(QuickActionFieldValue::Int(11), false)]
        #[case::text(text("5"), false)]
        fn bounded_int_takes_only_in_range_ints(
            #[case] value: QuickActionFieldValue,
            #[case] accepted: bool,
        ) {
            let kind = QuickActionFieldKind::Int { min: 1, max: 10 };

            assert_eq!(kind.accepts(&value), accepted);
        }

        #[rstest]
        #[case::listed(text("a"), true)]
        #[case::empty(text(""), true)]
        #[case::unlisted(text("c"), false)]
        #[case::toggle(QuickActionFieldValue::Toggle(true), false)]
        fn static_choice_takes_listed_or_empty_text(
            #[case] value: QuickActionFieldValue,
            #[case] accepted: bool,
        ) {
            assert_eq!(static_choice(&["a", "b"]).accepts(&value), accepted);
        }

        #[rstest]
        #[case::unknown_text(text("not known yet"), true)]
        #[case::int(QuickActionFieldValue::Int(1), false)]
        fn option_list_takes_any_text(
            #[case] value: QuickActionFieldValue,
            #[case] accepted: bool,
        ) {
            let kind = QuickActionFieldKind::Choice(QuickActionChoiceSource::OptionList(
                OptionListId::new("scenes"),
            ));

            assert_eq!(kind.accepts(&value), accepted);
        }

        #[rstest]
        #[case::toggle(QuickActionFieldValue::Toggle(false), true)]
        #[case::text(text("true"), false)]
        fn toggle_takes_only_toggle(#[case] value: QuickActionFieldValue, #[case] accepted: bool) {
            assert_eq!(QuickActionFieldKind::Toggle.accepts(&value), accepted);
        }

        #[rstest]
        fn text_kind_takes_text(
            #[values(
                QuickActionFieldKind::Text,
                QuickActionFieldKind::Multiline,
                QuickActionFieldKind::MultilineList
            )]
            kind: QuickActionFieldKind,
        ) {
            assert!(kind.accepts(&text("x")));
        }

        #[test]
        fn text_kind_rejects_int() {
            assert!(!QuickActionFieldKind::Text.accepts(&QuickActionFieldValue::Int(1)));
        }
    }

    mod first_mismatched_field {
        use super::*;

        #[test]
        fn names_first_offender_in_field_order() {
            let action = qa_with(
                qa_template(BTreeMap::new()),
                vec![
                    qa_field("fine", QuickActionFieldKind::Text, None),
                    qa_field("first", QuickActionFieldKind::Int { min: 0, max: 1 }, None),
                    qa_field("second", static_choice(&["a"]), None),
                ],
            );
            let values = BTreeMap::from([
                ("fine".to_owned(), text("ok")),
                ("first".to_owned(), QuickActionFieldValue::Int(2)),
                ("second".to_owned(), text("off the list")),
            ]);

            let offender = action
                .first_mismatched_field(&values)
                .map(|f| f.key.as_str());

            assert_eq!(offender, Some("first"));
        }

        fn counting_with_bad_default() -> QuickAction {
            qa_with(
                qa_template(BTreeMap::new()),
                vec![qa_field(
                    "count",
                    QuickActionFieldKind::Int { min: 0, max: 10 },
                    Some(QuickActionFieldValue::Int(99)),
                )],
            )
        }

        #[test]
        fn flags_out_of_range_default_when_value_is_absent() {
            let action = counting_with_bad_default();

            assert!(action.first_mismatched_field(&BTreeMap::new()).is_some());
        }

        #[test]
        fn accepts_supplied_value_over_bad_default() {
            let action = counting_with_bad_default();
            let supplied = BTreeMap::from([("count".to_owned(), QuickActionFieldValue::Int(5))]);

            assert!(action.first_mismatched_field(&supplied).is_none());
        }

        #[test]
        fn ignores_field_without_value_or_default() {
            let action = qa_with(
                qa_template(BTreeMap::new()),
                vec![qa_field("count", QuickActionFieldKind::Text, None)],
            );

            assert!(action.first_mismatched_field(&BTreeMap::new()).is_none());
        }
    }

    mod quick_action_field {
        use super::*;

        #[test]
        fn stored_without_read_marker_loads_as_not_reading_current_value() {
            let stored = serde_json::json!({
                "key": "title",
                "label": { "verbatim": "Title" },
                "kind": "text",
            });

            let field: QuickActionField = serde_json::from_value(stored).unwrap();

            assert!(!field.reads_current);
        }
    }

    #[test]
    fn a_code_missing_from_the_catalog_or_one_language_is_reported() {
        use forge_test_support::catalog_coverage::{emitted_codes, uncatalogued};
        use forge_types::{MessageCatalog, MessageCode};

        const KNOWN: MessageCode = MessageCode::from_static("demo", "known");
        const UNTRANSLATED: MessageCode = MessageCode::from_static("demo", "untranslated");
        const STRANGER: MessageCode = MessageCode::from_static("demo", "stranger");
        const CATALOG: MessageCatalog = MessageCatalog {
            namespace: "demo",
            codes: &[KNOWN, UNTRANSLATED],
            en_ftl: "msg-demo-known = Known\nmsg-demo-untranslated = Untranslated\n",
            uk_ftl: "msg-demo-known = Vidomo\n",
        };
        let emitted = emitted_codes(&serde_json::json!(vec![
            UserText::from(KNOWN),
            UserText::from(UNTRANSLATED),
            UserText::from(STRANGER),
            VerbatimText::new("demo.verbatim").into(),
        ]));

        assert_eq!(
            uncatalogued(&emitted, &[CATALOG]),
            ["demo.stranger", "demo.untranslated"]
        );
    }
}
