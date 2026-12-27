use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use forge_events::EventPublisher;
use forge_platform_core::{
    IntegrationSetup, QuickActionField, QuickActionFieldKind, QuickActionFieldValue,
    SetupDeclaration, SetupDraft, SetupFailure, SetupField, SetupOutcome, SetupProgress, SetupStep,
    SetupSuccess, StoredSetup,
};
use forge_storage::{
    CredentialsRepo, Flag, Setting, SettingsRepo, StorageError, read_setting_or_default,
    write_setting,
};
use forge_types::{MessageCode, UserText, VerbatimText};
use futures_util::{StreamExt as _, future, stream};

use crate::connect_attempt::{VTubeAttemptPhase, VTubeConnectAttempt};
use crate::vocabulary::messages::{
    self, SETUP_AUTO_RECONNECT_HINT, SETUP_AUTO_RECONNECT_LABEL, SETUP_AWAITING_APPROVAL,
    SETUP_CONNECT_ON_LAUNCH_HINT, SETUP_CONNECT_ON_LAUNCH_LABEL, SETUP_HOST_LABEL,
    SETUP_INVALID_HOST, SETUP_INVALID_PORT, SETUP_PORT_LABEL, SETUP_PROBE_APPROVAL_NEEDED,
    SETUP_PROBE_AUTHORIZED, SETUP_PROBLEM_LOCAL, SETUP_PROBLEM_STORAGE,
};
use crate::vocabulary::setup_fields::{HOST, PORT};
use crate::vts::endpoint::{DEFAULT_VTS_PORT, endpoint_url};
use crate::{
    VTUBE_AUTO_RECONNECT, VTUBE_CONNECT_ON_LAUNCH, VTubeClient, VTubeConfig, VTubeError,
    credentials, probe_connection,
};

const DEFAULT_HOST: &str = "localhost";
const LOWEST_PORT: i64 = 1;

#[async_trait]
pub trait VTubeClientSlot: Send + Sync {
    fn live(&self) -> Option<Arc<VTubeClient>>;

    async fn retire(&self);

    fn install(&self, client: Arc<VTubeClient>);
}

pub struct VTubeSetup {
    credentials: Arc<dyn CredentialsRepo>,
    settings: Arc<dyn SettingsRepo>,
    bus: Arc<dyn EventPublisher>,
    clients: Arc<dyn VTubeClientSlot>,
}

struct Endpoint {
    host: String,
    port: u16,
}

impl Endpoint {
    fn config(&self) -> VTubeConfig {
        VTubeConfig {
            endpoint: endpoint_url(&self.host, self.port),
            ..VTubeConfig::default()
        }
    }
}

enum CommitStage {
    Starting(SetupDraft),
    Following(VTubeConnectAttempt),
    Settled,
}

impl VTubeSetup {
    pub fn new(
        credentials: Arc<dyn CredentialsRepo>,
        settings: Arc<dyn SettingsRepo>,
        bus: Arc<dyn EventPublisher>,
        clients: Arc<dyn VTubeClientSlot>,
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
        let report = probe_connection(&endpoint.config())
            .await
            .map_err(|error| probe_failure(&error))?;
        let authorization = if report.already_authenticated {
            SETUP_PROBE_AUTHORIZED
        } else {
            SETUP_PROBE_APPROVAL_NEEDED
        };
        Ok(SetupSuccess {
            lines: vec![
                messages::setup_probe_detail(&report.vtube_studio_version, report.round_trip_ms)
                    .into(),
                authorization.into(),
            ],
            saved_target: None,
        })
    }

    async fn advance(self: Arc<Self>, stage: CommitStage) -> Option<(SetupStep, CommitStage)> {
        let attempt = match stage {
            CommitStage::Settled => return None,
            CommitStage::Starting(draft) => match endpoint_of(&draft) {
                Ok(endpoint) => self.begin_attempt(&endpoint).await,
                Err(failure) => return Some((SetupStep::Failed(failure), CommitStage::Settled)),
            },
            CommitStage::Following(attempt) => attempt,
        };
        Some(self.follow(attempt).await)
    }

    async fn begin_attempt(&self, endpoint: &Endpoint) -> VTubeConnectAttempt {
        self.clients.retire().await;
        VTubeConnectAttempt::begin(
            endpoint.config(),
            Arc::clone(&self.bus),
            Arc::clone(&self.credentials),
        )
    }

    async fn follow(&self, mut attempt: VTubeConnectAttempt) -> (SetupStep, CommitStage) {
        loop {
            match attempt.next_phase().await {
                VTubeAttemptPhase::Connecting => {}
                VTubeAttemptPhase::AwaitingApproval => {
                    let awaiting = SetupStep::AwaitingOutside {
                        prompt: SETUP_AWAITING_APPROVAL.into(),
                    };
                    return (awaiting, CommitStage::Following(attempt));
                }
                VTubeAttemptPhase::Connected => {
                    self.adopt(attempt.into_client()).await;
                    let connected = SetupStep::Succeeded(SetupSuccess::default());
                    return (connected, CommitStage::Settled);
                }
                ended => {
                    tracing::warn!(phase = ?ended, "vtube connection attempt failed");
                    let message = ended
                        .failure_message()
                        .unwrap_or_else(messages::connect_failed);
                    let failed = SetupStep::Failed(SetupFailure::new(message));
                    return (failed, CommitStage::Settled);
                }
            }
        }
    }

    async fn adopt(&self, client: Arc<VTubeClient>) {
        client.set_auto_reconnect(
            read_setting_or_default(&*self.settings, &VTUBE_AUTO_RECONNECT).await,
        );
        self.clients.install(client);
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

fn probe_failure(error: &VTubeError) -> SetupFailure {
    tracing::warn!(%error, "vtube connection test failed");
    SetupFailure::new(error.user_message())
}

fn storage_failure(error: &StorageError) -> SetupFailure {
    tracing::warn!(%error, "vtube connection settings could not be stored");
    SetupFailure::new(SETUP_PROBLEM_STORAGE)
}

fn host_is_valid(host: &str) -> bool {
    let bracketed_ipv6 = host.starts_with('[') && host.ends_with(']');
    !host
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | '?' | '#' | '@'))
        && (bracketed_ipv6 || !host.contains(':'))
}

fn port_of(value: Option<&QuickActionFieldValue>) -> Option<u16> {
    let port = match value {
        None => return Some(DEFAULT_VTS_PORT),
        Some(QuickActionFieldValue::Text(text)) if text.trim().is_empty() => {
            return Some(DEFAULT_VTS_PORT);
        }
        Some(QuickActionFieldValue::Text(text)) => text.trim().parse::<u16>().ok(),
        Some(QuickActionFieldValue::Int(number)) => u16::try_from(*number).ok(),
        Some(QuickActionFieldValue::Toggle(_)) => None,
    };
    port.filter(|port| *port != 0)
}

fn endpoint_of(draft: &SetupDraft) -> SetupOutcome<Endpoint> {
    let host = match draft.text(HOST) {
        "" => DEFAULT_HOST,
        host => host,
    };
    if !host_is_valid(host) {
        return Err(SetupFailure {
            message: SETUP_INVALID_HOST.into(),
            field: Some(HOST.to_owned()),
        });
    }
    let port = port_of(draft.values.get(PORT)).ok_or_else(|| SetupFailure {
        message: SETUP_INVALID_PORT.into(),
        field: Some(PORT.to_owned()),
    })?;
    Ok(Endpoint {
        host: host.to_owned(),
        port,
    })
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

fn endpoint_fields() -> Vec<SetupField> {
    let host = QuickActionField {
        default: Some(QuickActionFieldValue::Text(DEFAULT_HOST.to_owned())),
        placeholder: Some(verbatim(DEFAULT_HOST)),
        ..plain_field(HOST, SETUP_HOST_LABEL, QuickActionFieldKind::Text)
    };
    let port = QuickActionField {
        default: Some(QuickActionFieldValue::Int(i64::from(DEFAULT_VTS_PORT))),
        placeholder: Some(verbatim(DEFAULT_VTS_PORT.to_string())),
        ..plain_field(
            PORT,
            SETUP_PORT_LABEL,
            QuickActionFieldKind::Int {
                min: LOWEST_PORT,
                max: i64::from(u16::MAX),
            },
        )
    };
    [host, port]
        .into_iter()
        .map(|field| SetupField {
            field,
            secret: None,
            link: None,
        })
        .collect()
}

#[async_trait]
impl IntegrationSetup for VTubeSetup {
    fn declaration(&self) -> SetupDeclaration {
        SetupDeclaration {
            fields: endpoint_fields(),
            live_settings: vec![
                flag_setting(
                    &VTUBE_AUTO_RECONNECT,
                    SETUP_AUTO_RECONNECT_LABEL,
                    SETUP_AUTO_RECONNECT_HINT,
                )
                .into(),
                flag_setting(
                    &VTUBE_CONNECT_ON_LAUNCH,
                    SETUP_CONNECT_ON_LAUNCH_LABEL,
                    SETUP_CONNECT_ON_LAUNCH_HINT,
                )
                .into(),
            ],
            target_choice: None,
            probes: true,
            forgets: false,
            ..SetupDeclaration::default()
        }
    }

    async fn stored(&self) -> SetupOutcome<StoredSetup> {
        let stored = credentials::load(&*self.credentials)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(%error, "vtube stored credentials could not be read");
                None
            });
        let (host, port) = match stored {
            Some(stored) => (stored.host, stored.port),
            None => (DEFAULT_HOST.to_owned(), DEFAULT_VTS_PORT),
        };
        let mut live_values = BTreeMap::new();
        for setting in [&VTUBE_AUTO_RECONNECT, &VTUBE_CONNECT_ON_LAUNCH] {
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
            ]
            .into(),
            stored_secrets: Default::default(),
            target: None,
            live_values,
        })
    }

    fn probe(self: Arc<Self>, draft: SetupDraft) -> SetupProgress {
        SetupProgress::settling(async move { SetupStep::from(self.probe_draft(&draft).await) })
    }

    fn commit(self: Arc<Self>, draft: SetupDraft) -> SetupProgress {
        let stages = stream::unfold(CommitStage::Starting(draft), move |stage| {
            Arc::clone(&self).advance(stage)
        });
        SetupProgress::new(stream::once(future::ready(SetupStep::Busy)).chain(stages))
    }

    async fn forget(&self) -> SetupOutcome<()> {
        Err(SetupFailure::new(SETUP_PROBLEM_LOCAL))
    }

    async fn adjust(
        &self,
        key: &str,
        value: QuickActionFieldValue,
    ) -> SetupOutcome<QuickActionFieldValue> {
        match value {
            QuickActionFieldValue::Toggle(on) if key == VTUBE_AUTO_RECONNECT.name() => {
                if let Some(client) = self.clients.live() {
                    client.set_auto_reconnect(on);
                }
                self.store_flag(&VTUBE_AUTO_RECONNECT, on).await
            }
            QuickActionFieldValue::Toggle(on) if key == VTUBE_CONNECT_ON_LAUNCH.name() => {
                self.store_flag(&VTUBE_CONNECT_ON_LAUNCH, on).await
            }
            _ => Err(SetupFailure::new(SETUP_PROBLEM_LOCAL)),
        }
    }
}

#[cfg(test)]
mod tests;
