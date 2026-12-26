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

    use super::*;

    #[test]
    fn control_failure_display_is_coarse_and_carries_no_transport_detail() {
        const SECRET: &str = "DEADBEEF_BEARER";
        const SECRET_URL: &str = "https://id.twitch.tv/oauth2/token?access_token=DEADBEEF_BEARER";
        for failure in [
            ControlFailure::NotConnected,
            ControlFailure::Unauthorized,
            ControlFailure::Unsupported,
            ControlFailure::Transport,
        ] {
            let shown = failure.to_string();
            assert!(!shown.is_empty(), "{failure:?} display is empty");
            assert!(
                !shown.contains(SECRET) && !shown.contains(SECRET_URL),
                "{failure:?} display leaked a token-shaped string: {shown}"
            );
            for shape in ["http://", "https://", "://", "Bearer ", "token=", "?", "@"] {
                assert!(
                    !shown.contains(shape),
                    "{failure:?} display contains URL/token shape {shape:?}: {shown}"
                );
            }
        }
    }

    #[test]
    fn control_failure_debug_carries_no_transport_detail() {
        for (failure, expected) in [
            (ControlFailure::NotConnected, "NotConnected"),
            (ControlFailure::Unauthorized, "Unauthorized"),
            (ControlFailure::Unsupported, "Unsupported"),
            (ControlFailure::Transport, "Transport"),
        ] {
            assert_eq!(format!("{failure:?}"), expected);
        }
    }

    #[test]
    fn builtin_id_serde_transparent() {
        let id = IntegrationId::new("kick");
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, r#""kick""#);
        let back: IntegrationId = serde_json::from_str(&json).unwrap();
        assert_eq!(back, id);
    }

    #[test]
    fn section_icon_roundtrip() {
        let icon = SectionIcon::new("eye");
        assert_eq!(icon.as_str(), "eye");
        let json = serde_json::to_string(&icon).unwrap();
        assert_eq!(json, r#""eye""#);
        let back: SectionIcon = serde_json::from_str(&json).unwrap();
        assert_eq!(back, icon);
    }

    #[test]
    fn health_metric_serde_roundtrip() {
        let metric = HealthMetric {
            id: HealthMetricId::VIEWERS,
            value: HealthValue::Status {
                label: VerbatimText::new("Connected").into(),
                active: true,
                detail: None,
            },
        };
        let json = serde_json::to_string(&metric).unwrap();
        let back: HealthMetric = serde_json::from_str(&json).unwrap();
        assert_eq!(back, metric);
    }

    #[test]
    fn health_value_serde_roundtrip_each_variant() {
        for v in [
            HealthValue::Status {
                label: VerbatimText::new("Connected").into(),
                active: true,
                detail: None,
            },
            HealthValue::Text {
                primary: VerbatimText::new("42 msg/s").into(),
                secondary: Some(VerbatimText::new("peak: 150").into()),
            },
            HealthValue::Text {
                primary: VerbatimText::new("idle").into(),
                secondary: None,
            },
            HealthValue::Pair {
                left: VerbatimText::new("60 fps").into(),
                right: VerbatimText::new("2.4%").into(),
            },
            HealthValue::Ratio {
                used: 800,
                total: 1000,
                reset_hint: Some(VerbatimText::new("resets hourly").into()),
            },
            HealthValue::Ratio {
                used: 0,
                total: 100,
                reset_hint: None,
            },
        ] {
            let json = serde_json::to_string(&v).unwrap();
            let back: HealthValue = serde_json::from_str(&json).unwrap();
            assert_eq!(back, v);
        }
    }

    #[test]
    fn health_delta_metric_id_travels_as_bare_string_and_matches_declared_const() {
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
        let back: HealthDelta = serde_json::from_value(json).unwrap();
        assert_eq!(back.metric, HealthMetricId::VIEWERS);
        assert_eq!(back.new_value, delta.new_value);
    }

    #[test]
    fn capability_flags_serde_roundtrip_with_and_without_label() {
        for flags in [
            CapabilityFlags {
                limited: true,
                label: Some(VerbatimText::new("read-only").into()),
            },
            CapabilityFlags {
                limited: false,
                label: None,
            },
        ] {
            let json = serde_json::to_string(&flags).unwrap();
            let back: CapabilityFlags = serde_json::from_str(&json).unwrap();
            assert_eq!(back, flags);
        }
    }

    #[test]
    fn header_action_serde_variants() {
        let cases = [
            (HeaderAction::Reconnect, r#""reconnect""#),
            (HeaderAction::RefreshToken, r#""refresh_token""#),
            (HeaderAction::Disconnect, r#""disconnect""#),
            (HeaderAction::Settings, r#""settings""#),
        ];
        for (action, expected_json) in &cases {
            let json = serde_json::to_string(action).unwrap();
            assert_eq!(json, *expected_json);
            let back: HeaderAction = serde_json::from_str(&json).unwrap();
            assert_eq!(back, *action);
        }
    }

    #[test]
    fn detail_section_warning_banner_roundtrip() {
        let section = DetailSection::WarningBanner {
            level: BannerLevel::Warning,
            title: VerbatimText::new("Limited API").into(),
            body: VerbatimText::new("Kick has no public OAuth API.").into(),
            cta: Some(VerbatimText::new("Learn more").into()),
        };
        let json = serde_json::to_string(&section).unwrap();
        let back: DetailSection = serde_json::from_str(&json).unwrap();
        assert_eq!(back, section);
    }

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

    #[test]
    fn detail_section_two_column_lists_roundtrip_preserves_per_side_header_options() {
        let section = DetailSection::TwoColumnLists {
            left: Box::new(ContentList {
                inline_label: Some(VerbatimText::new("in Gameplay").into()),
                row_spacing: RowSpacing::Relaxed,
                refreshable: true,
                ..content_list_fixture("Sources")
            }),
            right: Box::new(content_list_fixture("Scenes")),
        };
        let json = serde_json::to_string(&section).unwrap();
        let back: DetailSection = serde_json::from_str(&json).unwrap();
        assert_eq!(back, section);
    }

    #[test]
    fn content_list_json_omits_absent_inline_label() {
        let json = serde_json::to_string(&content_list_fixture("Scenes")).unwrap();
        assert!(!json.contains("inline_label"), "unexpected key in {json}");
    }

    #[test]
    fn content_list_without_header_options_deserializes_to_compact_row_defaults() {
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

    #[test]
    fn detail_section_info_card_roundtrip() {
        let section = DetailSection::InfoCard {
            title: VerbatimText::new("Live Broadcast").into(),
            live: true,
            fields: vec![InfoField {
                label: VerbatimText::new("Viewers").into(),
                value: VerbatimText::new("1 234").into(),
                value_is_identifier: false,
            }],
            health_bar: Some(HealthBar {
                fraction: 0.72,
                label: VerbatimText::new("72%").into(),
                level: HealthLevel::Good,
            }),
        };
        let json = serde_json::to_string(&section).unwrap();
        let back: DetailSection = serde_json::from_str(&json).unwrap();
        assert_eq!(back, section);
    }

    #[test]
    fn quick_action_serde_roundtrip() {
        let action = QuickAction {
            label: VerbatimText::new("Switch to Main").into(),
            icon: SectionIcon::new("play"),
            enabled: false,
            locked_reason: Some(VerbatimText::new("Requires Twitch Affiliate or Partner").into()),
            liveness: QuickActionLiveness::Unknown,
            group: Some(QuickActionGroup {
                label: VerbatimText::new("Raids & ads").into(),
                icon: SectionIcon::new("businessplan"),
                accent: QuickActionAccent::Bits,
            }),
            destructive: true,
            accent: QuickActionAccent::Danger,
            subaction_template: SubActionStep {
                kind_id: "obs.scene.switch_current".to_owned(),
                config: BTreeMap::from([(
                    "scene".to_owned(),
                    Variant::String("Main Scene".to_owned()),
                )]),
                enabled: true,
                continue_on_error: false,
                condition: None,
                label: None,
            },
            fields: vec![QuickActionField {
                key: "scene".to_owned(),
                label: VerbatimText::new("Scene").into(),
                kind: QuickActionFieldKind::Choice(QuickActionChoiceSource::OptionList(
                    crate::OptionListId::new("obs.scenes"),
                )),
                default: None,
                placeholder: None,
                hint: None,
                required: false,
                reads_current: true,
            }],
            collection: Some(crate::collections::CollectionId::new("rewards")),
        };
        let json = serde_json::to_string(&action).unwrap();
        let back: QuickAction = serde_json::from_str(&json).unwrap();
        assert_eq!(back, action);
    }

    #[test]
    fn quick_action_deserializes_legacy_json_missing_new_fields_as_defaults() {
        let template = SubActionStep {
            kind_id: "obs.scene.switch_current".to_owned(),
            config: BTreeMap::new(),
            enabled: true,
            continue_on_error: false,
            condition: None,
            label: None,
        };
        let legacy = serde_json::json!({
            "label": { "verbatim": "Switch to Main" },
            "icon": "play",
            "enabled": true,
            "subaction_template": serde_json::to_value(&template).unwrap(),
        });
        let action: QuickAction = serde_json::from_value(legacy).unwrap();
        assert!(action.locked_reason.is_none());
        assert!(action.group.is_none());
        assert!(!action.destructive);
        assert_eq!(action.accent, QuickActionAccent::Brand);
        assert!(action.collection.is_none());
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

    #[test]
    fn an_action_runs_unless_it_is_disabled_or_its_target_entity_is_known_absent() {
        let cases = [
            (true, QuickActionLiveness::Unknown, true),
            (true, QuickActionLiveness::Live, true),
            (true, QuickActionLiveness::Absent, false),
            (false, QuickActionLiveness::Unknown, false),
            (false, QuickActionLiveness::Live, false),
            (false, QuickActionLiveness::Absent, false),
        ];
        for (enabled, liveness, expected) in cases {
            let action = QuickAction {
                enabled,
                liveness,
                ..qa_with(qa_template(BTreeMap::new()), Vec::new())
            };

            assert_eq!(
                action.is_runnable(),
                expected,
                "enabled={enabled} liveness={liveness:?}"
            );
        }
    }

    #[test]
    fn merge_config_prefers_supplied_value_over_field_default() {
        let action = qa_with(
            qa_template(BTreeMap::new()),
            vec![qa_field(
                "title",
                QuickActionFieldKind::Text,
                Some(QuickActionFieldValue::Text("default title".to_owned())),
            )],
        );
        let mut values = BTreeMap::new();
        values.insert(
            "title".to_owned(),
            QuickActionFieldValue::Text("user title".to_owned()),
        );

        let merged = action.merge_config(&values);

        assert_eq!(
            merged.config.get("title"),
            Some(&Variant::String("user title".to_owned()))
        );
    }

    #[test]
    fn merge_config_falls_back_to_field_default_when_value_absent() {
        let action = qa_with(
            qa_template(BTreeMap::new()),
            vec![qa_field(
                "title",
                QuickActionFieldKind::Text,
                Some(QuickActionFieldValue::Text("default title".to_owned())),
            )],
        );

        let merged = action.merge_config(&BTreeMap::new());

        assert_eq!(
            merged.config.get("title"),
            Some(&Variant::String("default title".to_owned()))
        );
    }

    #[test]
    fn merge_config_leaves_key_untouched_when_no_value_and_no_default() {
        let template = qa_template(BTreeMap::from([(
            "reason".to_owned(),
            Variant::String("template value".to_owned()),
        )]));
        let action = qa_with(
            template,
            vec![
                qa_field("reason", QuickActionFieldKind::Text, None),
                qa_field("ghost", QuickActionFieldKind::Text, None),
            ],
        );

        let merged = action.merge_config(&BTreeMap::new());

        assert_eq!(
            merged.config.get("reason"),
            Some(&Variant::String("template value".to_owned())),
            "a field with neither supplied value nor default must not overwrite the template"
        );
        assert_eq!(
            merged.config.get("ghost"),
            None,
            "a valueless, defaultless field must not introduce a key"
        );
    }

    #[test]
    fn marshal_scalar_kinds_produce_matching_scalar_variants() {
        let choice = QuickActionFieldKind::Choice(QuickActionChoiceSource::Static(vec![
            QuickActionChoiceOption {
                value: "primary".to_owned(),
                label: VerbatimText::new("Primary").into(),
            },
        ]));
        let cases = [
            (
                QuickActionFieldKind::Text,
                QuickActionFieldValue::Text("hi".to_owned()),
                Variant::String("hi".to_owned()),
            ),
            (
                QuickActionFieldKind::Multiline,
                QuickActionFieldValue::Text("a\nb".to_owned()),
                Variant::String("a\nb".to_owned()),
            ),
            (
                QuickActionFieldKind::Toggle,
                QuickActionFieldValue::Toggle(true),
                Variant::Bool(true),
            ),
            (
                QuickActionFieldKind::Toggle,
                QuickActionFieldValue::Toggle(false),
                Variant::Bool(false),
            ),
            (
                choice,
                QuickActionFieldValue::Text("primary".to_owned()),
                Variant::String("primary".to_owned()),
            ),
            (
                QuickActionFieldKind::Int { min: 15, max: 1800 },
                QuickActionFieldValue::Int(60),
                Variant::Int(60),
            ),
        ];
        for (kind, value, expected) in cases {
            assert_eq!(kind.marshal(&value), expected, "kind {kind:?}");
        }
    }

    #[test]
    fn marshal_multiline_list_splits_text_into_array_per_line() {
        let cases: [(&str, Vec<&str>); 5] = [
            ("one", vec!["one"]),
            ("a\nb\nc", vec!["a", "b", "c"]),
            ("a\n\nb", vec!["a", "", "b"]),
            ("a\nb\n", vec!["a", "b"]),
            ("", vec![]),
        ];
        for (input, lines) in cases {
            let got = QuickActionFieldKind::MultilineList
                .marshal(&QuickActionFieldValue::Text(input.to_owned()));
            let expected = Variant::Array(
                lines
                    .into_iter()
                    .map(|s| Variant::String(s.to_owned()))
                    .collect(),
            );
            assert_eq!(got, expected, "input {input:?}");
        }
    }

    #[test]
    fn option_list_choice_source_keeps_its_snake_case_wire_tag_through_a_round_trip() {
        let source = QuickActionChoiceSource::OptionList(OptionListId::new("obs.scenes"));
        let wire = serde_json::json!({ "option_list": "obs.scenes" });
        assert_eq!(serde_json::to_value(&source).unwrap(), wire);
        assert_eq!(
            serde_json::from_value::<QuickActionChoiceSource>(wire).unwrap(),
            source
        );
    }

    #[expect(dead_code, reason = "held only to keep the channel open")]
    fn dyn_all(
        _: &dyn BuiltinStatus,
        _: &dyn BuiltinHealth,
        _: &dyn BuiltinContent,
        _: &dyn QuickActions,
    ) {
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

    #[test]
    fn a_field_accepts_only_values_its_kind_can_carry() {
        let bounded = QuickActionFieldKind::Int { min: 1, max: 10 };
        let options = static_choice(&["a", "b"]);
        let live_list = QuickActionFieldKind::Choice(QuickActionChoiceSource::OptionList(
            OptionListId::new("scenes"),
        ));
        for (kind, value, accepted) in [
            (&bounded, QuickActionFieldValue::Int(1), true),
            (&bounded, QuickActionFieldValue::Int(10), true),
            (&bounded, QuickActionFieldValue::Int(0), false),
            (&bounded, QuickActionFieldValue::Int(11), false),
            (&bounded, text("5"), false),
            (&options, text("a"), true),
            (&options, text(""), true),
            (&options, text("c"), false),
            (&options, QuickActionFieldValue::Toggle(true), false),
            (&live_list, text("not known yet"), true),
            (&live_list, QuickActionFieldValue::Int(1), false),
            (
                &QuickActionFieldKind::Toggle,
                QuickActionFieldValue::Toggle(false),
                true,
            ),
            (&QuickActionFieldKind::Toggle, text("true"), false),
            (&QuickActionFieldKind::Text, text("x"), true),
            (&QuickActionFieldKind::Multiline, text("x"), true),
            (&QuickActionFieldKind::MultilineList, text("x"), true),
            (
                &QuickActionFieldKind::Text,
                QuickActionFieldValue::Int(1),
                false,
            ),
        ] {
            assert_eq!(kind.accepts(&value), accepted, "{kind:?} with {value:?}");
        }
    }

    #[test]
    fn first_mismatched_field_names_the_first_offender_in_field_order() {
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

    #[test]
    fn first_mismatched_field_judges_the_value_merge_config_would_use() {
        let bad_default = Some(QuickActionFieldValue::Int(99));
        let action = qa_with(
            qa_template(BTreeMap::new()),
            vec![qa_field(
                "count",
                QuickActionFieldKind::Int { min: 0, max: 10 },
                bad_default,
            )],
        );
        let unset = qa_with(
            qa_template(BTreeMap::new()),
            vec![qa_field("count", QuickActionFieldKind::Text, None)],
        );
        let supplied = BTreeMap::from([("count".to_owned(), QuickActionFieldValue::Int(5))]);

        assert!(
            action.first_mismatched_field(&BTreeMap::new()).is_some(),
            "an out-of-range default is what would be sent"
        );
        assert!(action.first_mismatched_field(&supplied).is_none());
        assert!(unset.first_mismatched_field(&BTreeMap::new()).is_none());
    }

    #[test]
    fn a_field_stored_without_the_read_marker_loads_as_not_reading_its_current_value() {
        let stored = serde_json::json!({
            "key": "title",
            "label": { "verbatim": "Title" },
            "kind": "text",
        });

        let field: QuickActionField = serde_json::from_value(stored).unwrap();

        assert!(!field.reads_current);
    }

    #[test]
    fn current_value_keys_lists_only_the_marked_fields_in_field_order() {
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
