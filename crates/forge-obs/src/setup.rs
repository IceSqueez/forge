use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use forge_events::EventPublisher;
use forge_platform_core::{
    IntegrationSetup, QuickActionField, QuickActionFieldKind, QuickActionFieldValue, SecretReveal,
    SetupDeclaration, SetupDraft, SetupFailure, SetupField, SetupForgetTexts, SetupFragment,
    SetupFragmentTone, SetupGlyph, SetupGuide, SetupGuideStep, SetupLiveSetting, SetupMarker,
    SetupMarkerTone, SetupOutcome, SetupProgress, SetupSecret, SetupStep, SetupSuccess,
    StoredSetup,
};
use forge_storage::{
    CredentialsRepo, Flag, Setting, SettingsRepo, StorageError, read_setting_or_default,
    write_setting,
};
use forge_types::{MessageCode, UserText, VerbatimText};

use crate::endpoint::DEFAULT_OBS_PORT;
use crate::vocabulary::messages::{
    self, SETUP_AUTO_RECONNECT_HINT, SETUP_AUTO_RECONNECT_LABEL, SETUP_CONNECT_ON_LAUNCH_HINT,
    SETUP_CONNECT_ON_LAUNCH_LABEL, SETUP_FORGET_ACTION, SETUP_FORGET_BODY, SETUP_FORGET_DONE,
    SETUP_FORGET_FAILED, SETUP_FORGET_TITLE, SETUP_GUIDE_INTRO, SETUP_HOST_LABEL,
    SETUP_INVALID_PORT, SETUP_PASSWORD_HINT, SETUP_PASSWORD_LABEL, SETUP_PORT_LABEL,
    SETUP_PROBLEM_LOCAL, SETUP_PROBLEM_STORAGE, SETUP_STEP_ENABLE_OPTION, SETUP_STEP_ENABLE_PREFIX,
    SETUP_STEP_MENU_PATH, SETUP_STEP_MENU_PREFIX, SETUP_STEP_PORT_DEFAULT_PREFIX,
    SETUP_STEP_PORT_FIELD, SETUP_STEP_PORT_PREFIX, SETUP_STEP_REVEAL_BUTTON,
    SETUP_STEP_REVEAL_PREFIX, SETUP_STEP_REVEAL_SUFFIX, SETUP_SUBTITLE,
};
use crate::vocabulary::setup_fields::{HOST, PASSWORD, PORT};
use crate::{
    OBS_AUTO_RECONNECT, OBS_CONNECT_ON_LAUNCH, ObsClient, ObsConnectConfig, ObsEndpoint, ObsError,
    ObsTiming, credentials, probe_connection,
};

const DEFAULT_HOST: &str = "localhost";
const LOWEST_PORT: i64 = 1;

#[async_trait]
pub trait ObsClientSlot: Send + Sync {
    fn live(&self) -> Option<Arc<ObsClient>>;

    async fn retire(&self);

    fn install(&self, client: Arc<ObsClient>);
}

pub struct ObsSetup {
    credentials: Arc<dyn CredentialsRepo>,
    settings: Arc<dyn SettingsRepo>,
    bus: Arc<dyn EventPublisher>,
    clients: Arc<dyn ObsClientSlot>,
}

impl ObsSetup {
    pub fn new(
        credentials: Arc<dyn CredentialsRepo>,
        settings: Arc<dyn SettingsRepo>,
        bus: Arc<dyn EventPublisher>,
        clients: Arc<dyn ObsClientSlot>,
    ) -> Self {
        Self {
            credentials,
            settings,
            bus,
            clients,
        }
    }

    async fn probe_draft(&self, draft: &SetupDraft) -> SetupOutcome<SetupSuccess> {
        let endpoint = endpoint_of(draft)?;
        let report = probe_connection(&endpoint)
            .await
            .map_err(|error| attempt_failure(&error))?;
        Ok(SetupSuccess {
            lines: vec![
                messages::setup_probe_detail(
                    &report.obs_websocket_version,
                    report.scene_count,
                    report.round_trip_ms,
                )
                .into(),
            ],
            saved_target: None,
        })
    }

    async fn commit_draft(&self, draft: &SetupDraft) -> SetupOutcome<SetupSuccess> {
        let endpoint = endpoint_of(draft)?;
        probe_connection(&endpoint)
            .await
            .map_err(|error| attempt_failure(&error))?;
        credentials::store(&*self.credentials, &endpoint)
            .await
            .map_err(|error| storage_failure(&error))?;
        let config = ObsConnectConfig {
            endpoint,
            timing: ObsTiming::default(),
        };
        self.clients.retire().await;
        let client = ObsClient::connect(config, Arc::clone(&self.bus))
            .await
            .map_err(|error| attempt_failure(&error))?;
        client.set_auto_reconnect(
            read_setting_or_default(&*self.settings, &OBS_AUTO_RECONNECT).await,
        );
        self.clients.install(Arc::new(client));
        Ok(SetupSuccess::default())
    }

    async fn forget_password(&self) -> Result<(), StorageError> {
        let Some(endpoint) = credentials::load(&*self.credentials).await? else {
            return Ok(());
        };
        let without_password = ObsEndpoint {
            password: None,
            ..endpoint
        };
        credentials::store(&*self.credentials, &without_password).await
    }

    async fn store_flag(
        &self,
        setting: &Setting<Flag>,
        on: bool,
    ) -> SetupOutcome<QuickActionFieldValue> {
        write_setting(&*self.settings, setting, &on)
            .await
            .map(|()| QuickActionFieldValue::Toggle(on))
            .map_err(|error| storage_failure(&error))
    }
}

fn attempt_failure(error: &ObsError) -> SetupFailure {
    tracing::warn!(%error, "obs connection attempt failed");
    let message = match error {
        ObsError::Connect(_) => messages::setup_unreachable(),
        ObsError::Authentication => messages::password_rejected(),
        ObsError::Timeout => messages::request_timed_out(),
        ObsError::Storage(_) => SETUP_PROBLEM_STORAGE.into(),
        _ => messages::connect_attempt_ended(),
    };
    SetupFailure::new(message)
}

fn storage_failure(error: &StorageError) -> SetupFailure {
    tracing::warn!(%error, "obs connection settings could not be stored");
    SetupFailure::new(SETUP_PROBLEM_STORAGE)
}

fn port_of(value: Option<&QuickActionFieldValue>) -> Option<u16> {
    let port = match value {
        None => return Some(DEFAULT_OBS_PORT),
        Some(QuickActionFieldValue::Text(text)) if text.trim().is_empty() => {
            return Some(DEFAULT_OBS_PORT);
        }
        Some(QuickActionFieldValue::Text(text)) => text.trim().parse::<u16>().ok(),
        Some(QuickActionFieldValue::Int(number)) => u16::try_from(*number).ok(),
        Some(QuickActionFieldValue::Toggle(_)) => None,
    };
    port.filter(|port| *port != 0)
}

fn endpoint_of(draft: &SetupDraft) -> SetupOutcome<ObsEndpoint> {
    let host = match draft.text(HOST) {
        "" => DEFAULT_HOST,
        host => host,
    };
    let port = port_of(draft.values.get(PORT)).ok_or_else(|| SetupFailure {
        message: SETUP_INVALID_PORT.into(),
        field: Some(PORT.to_owned()),
    })?;
    let password = match draft.values.get(PASSWORD) {
        Some(QuickActionFieldValue::Text(password)) => password.as_str(),
        _ => "",
    };
    Ok(ObsEndpoint::new(host, port, password))
}

fn forget_texts() -> SetupForgetTexts {
    SetupForgetTexts {
        action: SETUP_FORGET_ACTION.into(),
        title: SETUP_FORGET_TITLE.into(),
        body: SETUP_FORGET_BODY.into(),
        done: SETUP_FORGET_DONE.into(),
        failed: SETUP_FORGET_FAILED.into(),
    }
}

fn plain_field(key: &str, label: MessageCode, kind: QuickActionFieldKind) -> QuickActionField {
    QuickActionField {
        key: key.to_owned(),
        label: label.into(),
        kind,
        default: None,
        placeholder: None,
        hint: None,
        required: false,
        reads_current: false,
    }
}

fn flag_setting(
    setting: &Setting<Flag>,
    label: MessageCode,
    hint: MessageCode,
) -> QuickActionField {
    QuickActionField {
        hint: Some(hint.into()),
        reads_current: true,
        ..plain_field(setting.name(), label, QuickActionFieldKind::Toggle)
    }
}

fn verbatim(text: impl Into<String>) -> UserText {
    VerbatimText::new(text.into()).into()
}

fn fragment(text: impl Into<UserText>, tone: SetupFragmentTone) -> SetupFragment {
    SetupFragment {
        text: text.into(),
        tone,
    }
}

fn setup_guide() -> SetupGuide {
    use SetupFragmentTone::{Code, Control, DefaultValue, Path, Plain};

    let steps = [
        vec![
            fragment(SETUP_STEP_MENU_PREFIX, Plain),
            fragment(SETUP_STEP_MENU_PATH, Path),
        ],
        vec![
            fragment(SETUP_STEP_ENABLE_PREFIX, Plain),
            fragment(SETUP_STEP_ENABLE_OPTION, Control),
        ],
        vec![
            fragment(SETUP_STEP_PORT_PREFIX, Plain),
            fragment(SETUP_STEP_PORT_FIELD, Code),
            fragment(SETUP_STEP_PORT_DEFAULT_PREFIX, Plain),
            fragment(
                messages::setup_step_port_default_value(DEFAULT_OBS_PORT),
                DefaultValue,
            ),
        ],
        vec![
            fragment(SETUP_STEP_REVEAL_PREFIX, Plain),
            fragment(SETUP_STEP_REVEAL_BUTTON, Control),
            fragment(SETUP_STEP_REVEAL_SUFFIX, Plain),
        ],
    ];
    SetupGuide {
        intro: SETUP_GUIDE_INTRO.into(),
        steps: steps
            .into_iter()
            .map(|fragments| SetupGuideStep { fragments })
            .collect(),
    }
}

fn marked_setting(
    field: QuickActionField,
    glyph: SetupGlyph,
    tone: SetupMarkerTone,
) -> SetupLiveSetting {
    SetupLiveSetting {
        field,
        marker: Some(SetupMarker { glyph, tone }),
    }
}

fn endpoint_fields() -> Vec<SetupField> {
    let host = QuickActionField {
        default: Some(QuickActionFieldValue::Text(DEFAULT_HOST.to_owned())),
        placeholder: Some(verbatim(DEFAULT_HOST)),
        ..plain_field(HOST, SETUP_HOST_LABEL, QuickActionFieldKind::Text)
    };
    let port = QuickActionField {
        default: Some(QuickActionFieldValue::Int(i64::from(DEFAULT_OBS_PORT))),
        placeholder: Some(verbatim(DEFAULT_OBS_PORT.to_string())),
        ..plain_field(
            PORT,
            SETUP_PORT_LABEL,
            QuickActionFieldKind::Int {
                min: LOWEST_PORT,
                max: i64::from(u16::MAX),
            },
        )
    };
    let password = QuickActionField {
        hint: Some(SETUP_PASSWORD_HINT.into()),
        ..plain_field(PASSWORD, SETUP_PASSWORD_LABEL, QuickActionFieldKind::Text)
    };
    vec![
        SetupField {
            field: host,
            secret: None,
            link: None,
        },
        SetupField {
            field: port,
            secret: None,
            link: None,
        },
        SetupField {
            field: password,
            secret: Some(SetupSecret {
                reveal: SecretReveal::StoredValue,
                blank_keeps_stored: false,
            }),
            link: None,
        },
    ]
}

#[async_trait]
impl IntegrationSetup for ObsSetup {
    fn declaration(&self) -> SetupDeclaration {
        SetupDeclaration {
            guide: Some(setup_guide()),
            subtitle: Some(SETUP_SUBTITLE.into()),
            fields: endpoint_fields(),
            live_settings: vec![
                marked_setting(
                    flag_setting(
                        &OBS_AUTO_RECONNECT,
                        SETUP_AUTO_RECONNECT_LABEL,
                        SETUP_AUTO_RECONNECT_HINT,
                    ),
                    SetupGlyph::Reconnect,
                    SetupMarkerTone::Info,
                ),
                marked_setting(
                    flag_setting(
                        &OBS_CONNECT_ON_LAUNCH,
                        SETUP_CONNECT_ON_LAUNCH_LABEL,
                        SETUP_CONNECT_ON_LAUNCH_HINT,
                    ),
                    SetupGlyph::Launch,
                    SetupMarkerTone::Warning,
                ),
            ],
            target_choice: None,
            probes: true,
            forgets: true,
            forget_texts: Some(forget_texts()),
            ..SetupDeclaration::default()
        }
    }

    async fn stored(&self) -> SetupOutcome<StoredSetup> {
        let endpoint = credentials::load(&*self.credentials)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "obs stored credentials could not be read");
                None
            });
        let (host, port, password) = match endpoint {
            Some(endpoint) => (
                endpoint.host,
                endpoint.port,
                endpoint
                    .password
                    .map(|password| password.expose().to_owned()),
            ),
            None => (DEFAULT_HOST.to_owned(), DEFAULT_OBS_PORT, None),
        };
        let mut live_values = BTreeMap::new();
        for setting in [&OBS_AUTO_RECONNECT, &OBS_CONNECT_ON_LAUNCH] {
            live_values.insert(
                setting.name().to_owned(),
                QuickActionFieldValue::Toggle(
                    read_setting_or_default(&*self.settings, setting).await,
                ),
            );
        }
        Ok(StoredSetup {
            values: [
                (HOST.to_owned(), QuickActionFieldValue::Text(host)),
                (PORT.to_owned(), QuickActionFieldValue::Int(i64::from(port))),
                (
                    PASSWORD.to_owned(),
                    QuickActionFieldValue::Text(password.clone().unwrap_or_default()),
                ),
            ]
            .into(),
            stored_secrets: password.map(|_| PASSWORD.to_owned()).into_iter().collect(),
            target: None,
            live_values,
        })
    }

    fn probe(self: Arc<Self>, draft: SetupDraft) -> SetupProgress {
        SetupProgress::settling(async move { SetupStep::from(self.probe_draft(&draft).await) })
    }

    fn commit(self: Arc<Self>, draft: SetupDraft) -> SetupProgress {
        SetupProgress::settling(async move { SetupStep::from(self.commit_draft(&draft).await) })
    }

    async fn forget(&self) -> SetupOutcome<()> {
        self.forget_password()
            .await
            .map_err(|error| storage_failure(&error))?;
        self.clients.retire().await;
        Ok(())
    }

    async fn adjust(
        &self,
        key: &str,
        value: QuickActionFieldValue,
    ) -> SetupOutcome<QuickActionFieldValue> {
        match value {
            QuickActionFieldValue::Toggle(on) if key == OBS_AUTO_RECONNECT.name() => {
                if let Some(client) = self.clients.live() {
                    client.set_auto_reconnect(on);
                }
                self.store_flag(&OBS_AUTO_RECONNECT, on).await
            }
            QuickActionFieldValue::Toggle(on) if key == OBS_CONNECT_ON_LAUNCH.name() => {
                self.store_flag(&OBS_CONNECT_ON_LAUNCH, on).await
            }
            _ => Err(SetupFailure::new(SETUP_PROBLEM_LOCAL)),
        }
    }
}

#[cfg(test)]
mod tests;
