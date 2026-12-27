use forge_types::{IntegrationId, LiveSlot, MessageRef, PlatformId};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use forge_bus::EventBus;
use forge_events::{Delivery, EventPublisher, EventSubscription};
use forge_overlay_delivery::{ChatAvatars, ChatEmotes};
use forge_platform_core::{
    BanListSource, BuiltinCollections, BuiltinContent, BuiltinControl, BuiltinCurrentValues,
    BuiltinHealth, BuiltinOptionSource, BuiltinStatus, ChatPlatform, ConnectFailureSource,
    ControlOutcome, FollowLookup, IntegrationSetup, PlatformEndpoints, QuickActions,
};
use forge_registry::{SubActionRegistry, TriggerRegistry};
use forge_runtime::DonationIngest;
use forge_storage::{CredentialsRepo, DataProvider};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::donation_factories::{wire_donatello, wire_monobank};
use crate::donation_services::{DonationService, DonationServices};
use crate::integration_catalog::declarations;
use crate::integration_factories::{
    ChatImageBooks, wire_discord, wire_hotkey, wire_kick, wire_midi, wire_obs, wire_twitch,
    wire_vtube, wire_youtube,
};
use crate::integration_sign_out::{SignOutRoute, SignOutRoutes};
use crate::pending_revocation::PendingRevocations;
use crate::persisted_setup::PersistedSetup;
use crate::platform_credentials::PlatformCredentialManagers;
use crate::platform_identities::PlatformIdentities;
use crate::pre_connection::PreConnectionPorts;
use forge_hotkey::HotkeyReconciler;
use forge_integration_lifecycle::{IntegrationFactory, IntegrationObjects};

#[derive(Clone)]
pub struct BuiltinObject {
    pub status: Arc<dyn BuiltinStatus>,
    pub health: Arc<dyn BuiltinHealth>,
    pub content: Arc<dyn BuiltinContent>,
    pub quick: Arc<dyn QuickActions>,
    pub control: Option<Arc<dyn BuiltinControl>>,
    pub collections: Option<Arc<dyn BuiltinCollections>>,
    pub option_source: Option<Arc<dyn BuiltinOptionSource>>,
    pub current_values: Option<Arc<dyn BuiltinCurrentValues>>,
    pub follow: Option<Arc<dyn FollowLookup>>,
    pub ban_list: Option<Arc<dyn BanListSource>>,
}

impl BuiltinObject {
    pub(crate) fn of<T>(subject: Arc<T>) -> Self
    where
        T: BuiltinStatus + BuiltinHealth + BuiltinContent + QuickActions + 'static,
    {
        Self {
            status: subject.clone(),
            health: subject.clone(),
            content: subject.clone(),
            quick: subject,
            control: None,
            collections: None,
            option_source: None,
            current_values: None,
            follow: None,
            ban_list: None,
        }
    }

    pub(crate) fn with_control(mut self, control: Arc<dyn BuiltinControl>) -> Self {
        self.control = Some(control);
        self
    }

    pub(crate) fn with_collections(mut self, collections: Arc<dyn BuiltinCollections>) -> Self {
        self.collections = Some(collections);
        self
    }

    pub(crate) fn with_option_source(
        mut self,
        option_source: Arc<dyn BuiltinOptionSource>,
    ) -> Self {
        self.option_source = Some(option_source);
        self
    }

    pub(crate) fn with_current_values(
        mut self,
        current_values: Arc<dyn BuiltinCurrentValues>,
    ) -> Self {
        self.current_values = Some(current_values);
        self
    }

    pub(crate) fn with_follow(mut self, follow: Arc<dyn FollowLookup>) -> Self {
        self.follow = Some(follow);
        self
    }

    pub(crate) fn with_ban_list(mut self, ban_list: Arc<dyn BanListSource>) -> Self {
        self.ban_list = Some(ban_list);
        self
    }
}

type BuiltinEntries = HashMap<IntegrationId, BuiltinObject>;

#[derive(Clone)]
pub struct BuiltinRegistry {
    entries: Arc<watch::Sender<Arc<BuiltinEntries>>>,
}

#[derive(Clone)]
pub struct BuiltinRegistryChanges(watch::Receiver<Arc<BuiltinEntries>>);

impl BuiltinRegistryChanges {
    pub async fn changed(&mut self) -> bool {
        self.0.changed().await.is_ok()
    }
}

impl Default for BuiltinRegistry {
    fn default() -> Self {
        Self {
            entries: Arc::new(watch::Sender::new(Arc::new(BuiltinEntries::new()))),
        }
    }
}

impl BuiltinRegistry {
    fn current(&self) -> Arc<BuiltinEntries> {
        Arc::clone(&self.entries.borrow())
    }

    pub fn get(&self, id: &IntegrationId) -> Option<BuiltinObject> {
        self.current().get(id).cloned()
    }

    pub fn snapshot(&self) -> Vec<BuiltinObject> {
        self.current().values().cloned().collect()
    }

    pub fn changes(&self) -> BuiltinRegistryChanges {
        BuiltinRegistryChanges(self.entries.subscribe())
    }

    pub fn install(&self, object: BuiltinObject) {
        let id = object.status.id().clone();
        self.entries.send_modify(|entries| {
            Arc::make_mut(entries).insert(id, object);
        });
    }

    pub fn remove(&self, id: &IntegrationId) {
        self.entries.send_modify(|entries| {
            Arc::make_mut(entries).remove(id);
        });
    }
}

impl IntegrationObjects<BuiltinObject> for BuiltinRegistry {
    fn install(&self, object: BuiltinObject) {
        BuiltinRegistry::install(self, object);
    }

    fn remove(&self, id: &IntegrationId) {
        BuiltinRegistry::remove(self, id);
    }

    fn get(&self, id: &IntegrationId) -> Option<BuiltinObject> {
        BuiltinRegistry::get(self, id)
    }
}

pub(crate) struct Integrations {
    pub(crate) builtins: BuiltinRegistry,
    pub(crate) factories: Vec<Arc<dyn IntegrationFactory<BuiltinObject>>>,
    pub(crate) obs_install_seed: ObsInstallSeed,
    pub(crate) vtube_install_seed: VTubeInstallSeed,
    pub(crate) discord_client: Option<Arc<forge_discord::DiscordClient>>,
    pub(crate) midi_sink: Arc<forge_midi::SwitchableMidiSink>,
    pub(crate) hotkey_client: Option<Arc<forge_hotkey::HotkeyClient>>,
    pub(crate) hotkey_reconciler: Arc<HotkeyReconciler>,
    pub(crate) donation_services: DonationServices,
    pub(crate) pre_connection: PreConnectionPorts,
    pub(crate) sign_out_routes: SignOutRoutes,
    pub(crate) pending_revocations: PendingRevocations,
}

pub trait SeededClient: BuiltinStatus + BuiltinControl + Send + Sync + Sized + 'static {
    type Sink: Send + Sync + 'static;

    fn integration_id() -> IntegrationId;
    fn new_sink() -> Arc<Self::Sink>;
    fn install_on(sink: &Self::Sink, client: Arc<Self>);
    fn forget_on(_sink: &Self::Sink) {}
    fn builtin_object(self: Arc<Self>) -> BuiltinObject;
}

#[async_trait::async_trait]
pub trait LiveConnection: Send + Sync {
    fn connect_failure(&self) -> Option<MessageRef>;
    async fn disconnect(&self) -> ControlOutcome;
}

#[async_trait::async_trait]
impl<C: SeededClient> LiveConnection for C {
    fn connect_failure(&self) -> Option<MessageRef> {
        BuiltinStatus::connect_failure(self)
    }

    async fn disconnect(&self) -> ControlOutcome {
        BuiltinControl::disconnect(self).await
    }
}

struct LiveClient<C> {
    client: Option<Arc<C>>,
    connection: Arc<dyn LiveConnection>,
}

pub struct InstallSeed<C: SeededClient> {
    sink: Arc<C::Sink>,
    live: LiveSlot<LiveClient<C>>,
    builtins: BuiltinRegistry,
}

pub type ObsInstallSeed = InstallSeed<forge_obs::ObsClient>;
pub type VTubeInstallSeed = InstallSeed<forge_vtube::VTubeClient>;

impl<C: SeededClient> Clone for InstallSeed<C> {
    fn clone(&self) -> Self {
        Self {
            sink: Arc::clone(&self.sink),
            live: self.live.clone(),
            builtins: self.builtins.clone(),
        }
    }
}

impl<C: SeededClient> InstallSeed<C> {
    pub fn new(builtins: BuiltinRegistry) -> Self {
        Self {
            sink: C::new_sink(),
            live: LiveSlot::new(),
            builtins,
        }
    }

    pub(crate) fn sink(&self) -> Arc<C::Sink> {
        Arc::clone(&self.sink)
    }

    fn forget_object(&self) {
        C::forget_on(&self.sink);
        self.builtins.remove(&C::integration_id());
    }

    pub fn install(&self, client: Arc<C>) {
        C::install_on(&self.sink, Arc::clone(&client));
        self.builtins.install(Arc::clone(&client).builtin_object());
        let connection: Arc<dyn LiveConnection> = client.clone();
        self.live.install(Arc::new(LiveClient {
            client: Some(client),
            connection,
        }));
    }

    #[cfg(feature = "test-support")]
    pub fn install_connection(&self, connection: Arc<dyn LiveConnection>) {
        self.live.install(Arc::new(LiveClient {
            client: None,
            connection,
        }));
    }

    pub fn clear(&self) {
        self.forget_object();
        self.live.take();
    }

    pub async fn disconnect_live(&self) {
        self.forget_object();
        if let Some(live) = self.live.take()
            && let Err(err) = live.connection.disconnect().await
        {
            tracing::warn!(error = %err, "disconnecting the live client failed");
        }
    }

    pub fn live(&self) -> Option<Arc<C>> {
        self.live.current().and_then(|live| live.client.clone())
    }

    pub fn connect_failure(&self) -> Option<MessageRef> {
        self.live.current()?.connection.connect_failure()
    }
}

impl<C: SeededClient> ConnectFailureSource for InstallSeed<C> {
    fn last_connect_failure(&self) -> Option<MessageRef> {
        self.connect_failure()
    }
}

impl ObsInstallSeed {
    pub(crate) fn stream_output(&self) -> forge_obs::StreamOutputActive {
        self.sink.stream_output()
    }

    pub fn stream_stats(&self) -> forge_obs::ObsStatsWatch {
        self.sink.stream_stats()
    }
}

#[async_trait::async_trait]
impl forge_obs::ObsClientSlot for ObsInstallSeed {
    fn live(&self) -> Option<Arc<forge_obs::ObsClient>> {
        InstallSeed::live(self)
    }

    async fn retire(&self) {
        self.disconnect_live().await;
    }

    fn install(&self, client: Arc<forge_obs::ObsClient>) {
        InstallSeed::install(self, client);
    }
}

#[async_trait::async_trait]
impl forge_vtube::VTubeClientSlot for VTubeInstallSeed {
    fn live(&self) -> Option<Arc<forge_vtube::VTubeClient>> {
        InstallSeed::live(self)
    }

    async fn retire(&self) {
        self.disconnect_live().await;
    }

    fn install(&self, client: Arc<forge_vtube::VTubeClient>) {
        InstallSeed::install(self, client);
    }
}

impl SeededClient for forge_obs::ObsClient {
    type Sink = forge_obs::SwitchableObsSink;

    fn integration_id() -> IntegrationId {
        forge_obs::OBS_INTEGRATION.id
    }

    fn new_sink() -> Arc<Self::Sink> {
        forge_obs::SwitchableObsSink::new()
    }

    fn install_on(sink: &Self::Sink, client: Arc<Self>) {
        sink.install(client);
    }

    fn builtin_object(self: Arc<Self>) -> BuiltinObject {
        BuiltinObject::of(self.clone())
            .with_control(self.clone())
            .with_option_source(self)
    }
}

impl SeededClient for forge_vtube::VTubeClient {
    type Sink = forge_vtube::SwitchableVTubeSink;

    fn integration_id() -> IntegrationId {
        forge_vtube::VTUBE_INTEGRATION.id
    }

    fn new_sink() -> Arc<Self::Sink> {
        forge_vtube::SwitchableVTubeSink::new()
    }

    fn install_on(sink: &Self::Sink, client: Arc<Self>) {
        sink.install(client);
    }

    fn forget_on(sink: &Self::Sink) {
        sink.clear();
    }

    fn builtin_object(self: Arc<Self>) -> BuiltinObject {
        BuiltinObject::of(self.clone())
            .with_control(self.clone())
            .with_option_source(self)
    }
}

pub(crate) fn twitch_builtin_object(
    bundle: Arc<forge_platform_twitch::TwitchIntegrationBundle>,
) -> BuiltinObject {
    BuiltinObject::of(bundle.clone())
        .with_control(bundle.clone())
        .with_collections(bundle.clone())
        .with_option_source(bundle.clone())
        .with_current_values(bundle.clone())
        .with_follow(bundle.clone())
        .with_ban_list(bundle)
}

pub(crate) fn youtube_builtin_object(
    bundle: Arc<forge_platform_youtube::YouTubeIntegrationBundle>,
) -> BuiltinObject {
    BuiltinObject::of(bundle.clone())
        .with_control(bundle.clone())
        .with_current_values(bundle.clone())
        .with_follow(bundle.clone())
        .with_ban_list(bundle)
}

pub(crate) fn kick_builtin_object(
    bundle: Arc<forge_platform_kick::KickIntegrationBundle>,
) -> BuiltinObject {
    BuiltinObject::of(bundle.clone())
        .with_control(bundle.clone())
        .with_ban_list(bundle)
}

pub(crate) struct IntegrationInputs {
    pub(crate) endpoints: PlatformEndpoints,
    pub(crate) hotkey_main_thread: forge_hotkey::MainThreadLink,
    pub(crate) platform_identities: PlatformIdentities,
    pub(crate) chat_avatars: ChatAvatars,
    pub(crate) chat_emotes: ChatEmotes,
    pub(crate) files_root: std::path::PathBuf,
}

pub(crate) async fn build_integrations(
    sub_actions: &mut SubActionRegistry,
    triggers: &mut TriggerRegistry,
    backend: &Arc<dyn DataProvider>,
    bus: &Arc<EventBus>,
    donations: &Arc<DonationIngest>,
    inputs: IntegrationInputs,
) -> Integrations {
    let IntegrationInputs {
        endpoints,
        hotkey_main_thread,
        platform_identities,
        chat_avatars,
        chat_emotes,
        files_root,
    } = inputs;
    let endpoints = &endpoints;
    register_platform_triggers(triggers);
    let midi_kinds = kinds_owned_by(triggers, &forge_midi::MIDI_INTEGRATION.id);

    let mut factories: Vec<Arc<dyn IntegrationFactory<BuiltinObject>>> = Vec::new();
    let mut pre_connection = PreConnectionPorts::default();
    let mut platform_credentials = PlatformCredentialManagers::default();
    let mut parked_revokers = HashMap::new();
    if let Some(twitch) = platform_identities.twitch_client_id.and_then(|client_id| {
        wire_twitch(
            sub_actions,
            backend,
            bus,
            endpoints,
            client_id,
            ChatImageBooks {
                avatars: &chat_avatars,
                emotes: &chat_emotes,
            },
        )
    }) {
        pre_connection.register_device_code_sign_in(
            forge_platform_twitch::TWITCH_INTEGRATION.id,
            twitch.device_code_sign_in(),
        );
        pre_connection.register_account_roles(
            forge_platform_twitch::TWITCH_INTEGRATION.id,
            twitch.account_roles(),
        );
        platform_credentials.twitch = Some(twitch.credentials_manager());
        parked_revokers.extend(
            twitch
                .parked_revoker()
                .map(|revoker| (PlatformId::Twitch, revoker)),
        );
        factories.push(Arc::new(twitch));
    }
    let builtins = BuiltinRegistry::default();
    let obs = wire_obs(sub_actions, backend, bus, builtins.clone());
    let obs_install_seed = obs.seed();
    pre_connection.register_connect_failures(
        forge_obs::OBS_INTEGRATION.id,
        Arc::new(obs_install_seed.clone()),
    );
    let mut sign_out_routes = SignOutRoutes::default();
    sign_out_routes.register(forge_obs::OBS_INTEGRATION.id, obs.sign_out_route());
    pre_connection.register_setup(forge_obs::OBS_INTEGRATION.id, Arc::new(obs.setup()));
    factories.push(Arc::new(obs));
    let vtube = wire_vtube(sub_actions, backend, bus, builtins.clone());
    let vtube_install_seed = vtube.seed();
    pre_connection.register_connect_failures(
        forge_vtube::VTUBE_INTEGRATION.id,
        Arc::new(vtube_install_seed.clone()),
    );
    sign_out_routes.register(forge_vtube::VTUBE_INTEGRATION.id, vtube.sign_out_route());
    pre_connection.register_setup(forge_vtube::VTUBE_INTEGRATION.id, Arc::new(vtube.setup()));
    factories.push(Arc::new(vtube));
    let mut discord_client = None;
    if let Some(discord) = wire_discord(sub_actions, backend, bus, endpoints, files_root) {
        discord_client = Some(discord.client());
        factories.push(Arc::new(discord));
    }
    let midi = wire_midi(sub_actions, backend, bus, midi_kinds);
    let midi_sink = midi.sink();
    factories.push(Arc::new(midi));
    let (hotkey, hotkey_reconciler) = wire_hotkey(backend, bus, hotkey_main_thread).await;
    let hotkey_client = hotkey.client();
    factories.push(Arc::new(hotkey));
    if let Some(youtube) = platform_identities.youtube.and_then(|identity| {
        wire_youtube(
            sub_actions,
            backend,
            bus,
            endpoints,
            identity,
            &chat_avatars,
        )
    }) {
        pre_connection.register_loopback_sign_in(
            forge_platform_youtube::YOUTUBE_INTEGRATION.id,
            Arc::new(youtube.sign_in()),
        );
        platform_credentials.youtube = Some(youtube.credentials_manager());
        parked_revokers.extend(
            youtube
                .parked_revoker()
                .map(|revoker| (PlatformId::YouTube, revoker)),
        );
        factories.push(Arc::new(youtube));
    }
    if let Some(kick) = platform_identities.kick.and_then(|identity| {
        wire_kick(
            sub_actions,
            backend,
            bus,
            endpoints,
            identity,
            &chat_avatars,
        )
    }) {
        pre_connection.register_loopback_sign_in(
            forge_platform_kick::KICK_INTEGRATION.id,
            Arc::new(kick.sign_in()),
        );
        platform_credentials.kick = Some(kick.credentials_manager());
        parked_revokers.extend(
            kick.parked_revoker()
                .map(|revoker| (PlatformId::Kick, revoker)),
        );
        factories.push(Arc::new(kick));
    }
    for declaration in declarations() {
        if let Some(platform) = declaration.chat_platform() {
            sign_out_routes.register(
                declaration.id,
                SignOutRoute::platform(platform, platform_credentials.clone(), creds_of(backend)),
            );
        }
    }
    let mut donation_services = DonationServices::default();
    if let Some(donatello) = wire_donatello(backend, endpoints, donations, bus) {
        let provider = donatello.provider();
        let setup = PersistedSetup::new(
            Arc::clone(&provider) as Arc<dyn IntegrationSetup>,
            vec![&forge_donatello::DONATELLO_POLL_INTERVAL_SECS],
            backend.settings_repo(),
        );
        setup.restore().await;
        pre_connection.register_setup(forge_donatello::DONATELLO_INTEGRATION.id, Arc::new(setup));
        donation_services.register(DonationService::of(provider));
        factories.push(Arc::new(donatello));
    }
    if let Some(monobank) = wire_monobank(backend, endpoints, donations, bus) {
        let provider = monobank.provider();
        pre_connection.register_setup(
            forge_monobank::MONOBANK_INTEGRATION.id,
            Arc::clone(&provider) as Arc<dyn IntegrationSetup>,
        );
        donation_services.register(DonationService::of(provider));
        factories.push(Arc::new(monobank));
    }

    Integrations {
        builtins,
        factories,
        obs_install_seed,
        vtube_install_seed,
        discord_client,
        midi_sink,
        hotkey_client: Some(hotkey_client),
        hotkey_reconciler,
        donation_services,
        pre_connection,
        sign_out_routes,
        pending_revocations: PendingRevocations::new(creds_of(backend), parked_revokers),
    }
}

fn kinds_owned_by(triggers: &TriggerRegistry, owner: &IntegrationId) -> Vec<String> {
    triggers
        .all()
        .map(|descriptor| descriptor.id())
        .filter(|kind| triggers.owning_integration(kind) == Some(owner))
        .map(ToOwned::to_owned)
        .collect()
}

pub(crate) fn register_platform_triggers(triggers: &mut TriggerRegistry) {
    if let Err(e) = forge_platform_twitch::register_twitch_triggers(triggers) {
        tracing::error!(error = %e, "twitch trigger registration failed");
    }
    if let Err(e) = forge_obs::register_obs_triggers(triggers) {
        tracing::error!(error = %e, "obs trigger registration failed");
    }
    if let Err(e) = forge_vtube::register_vtube_triggers(triggers) {
        tracing::error!(error = %e, "vtube trigger registration failed");
    }
    if let Err(e) = forge_midi::register_midi_triggers(triggers) {
        tracing::error!(error = %e, "midi trigger registration failed");
    }
    if let Err(e) = forge_hotkey::register_hotkey_triggers(triggers) {
        tracing::error!(error = %e, "hotkey trigger registration failed");
    }
    if let Err(e) = forge_platform_youtube::register_youtube_triggers(triggers) {
        tracing::error!(error = %e, "youtube trigger registration failed");
    }
    if let Err(e) = forge_platform_kick::register_kick_triggers(triggers) {
        tracing::error!(error = %e, "kick trigger registration failed");
    }
    if let Err(e) = forge_monobank::register_monobank_triggers(triggers) {
        tracing::error!(error = %e, "monobank trigger registration failed");
    }
}

pub(crate) fn publisher(bus: &Arc<EventBus>) -> Arc<dyn EventPublisher> {
    Arc::clone(bus) as Arc<dyn EventPublisher>
}

pub(crate) fn creds_of(backend: &Arc<dyn DataProvider>) -> Arc<dyn CredentialsRepo> {
    backend.credentials_repo()
}

pub(crate) struct EventRelay {
    task: JoinHandle<()>,
    retired: CancellationToken,
}

impl EventRelay {
    pub(crate) fn spawn(
        bus: Arc<dyn EventPublisher>,
        events: EventSubscription,
        label: &'static str,
    ) -> Self {
        let retired = CancellationToken::new();
        Self {
            task: tokio::spawn(relay_events(bus, events, label, retired.clone())),
            retired,
        }
    }

    pub(crate) async fn drain(mut self, bound: Duration) {
        self.retired.cancel();
        if tokio::time::timeout(bound, &mut self.task).await.is_err() {
            tracing::warn!(?bound, "event relay did not drain in time; aborting it");
        }
    }

    #[cfg(test)]
    pub(crate) fn stalled(held: Arc<()>) -> Self {
        Self {
            task: tokio::spawn(async move {
                let _held = held;
                std::future::pending::<()>().await;
            }),
            retired: CancellationToken::new(),
        }
    }
}

impl Drop for EventRelay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn relay_events(
    bus: Arc<dyn EventPublisher>,
    mut events: EventSubscription,
    label: &'static str,
    retired: CancellationToken,
) {
    loop {
        let delivery = tokio::select! {
            biased;
            delivery = events.next() => delivery,
            () = retired.cancelled() => break,
        };
        match delivery {
            Delivery::Event(event) => bus.publish(Arc::unwrap_or_clone(event)),
            Delivery::Closed => break,
            Delivery::Skipped(skipped) => {
                tracing::warn!(bridge = label, skipped, "event bridge dropped events");
            }
        }
    }
}

pub(crate) fn spawn_connect(
    platform: Arc<dyn ChatPlatform>,
    label: &'static str,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        if let Err(e) = platform.connect().await {
            tracing::error!(platform = label, error = %e, "chat platform connect failed");
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integration_catalog::event_relay_consumer;
    use crate::test_support::{every_registry_entry, yield_until};
    use forge_events::{ConnectionState, Event, EventChannel, EventSource};
    use forge_types::MessageCode;

    use forge_bus::NullEventLogRepo;

    fn test_bus() -> Arc<EventBus> {
        EventBus::new(
            Arc::new(NullEventLogRepo),
            forge_bus::EventBusConfig::default(),
        )
    }

    async fn listening_but_silent_port() -> (tokio::net::TcpListener, u16) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        (listener, port)
    }

    async fn silent_client(port: u16) -> Arc<forge_obs::ObsClient> {
        let client = forge_obs::ObsClient::connect(
            forge_obs::ObsConnectConfig {
                endpoint: forge_obs::ObsEndpoint::parse(&format!("127.0.0.1:{port}"), "").unwrap(),
                timing: forge_obs::ObsTiming::default(),
            },
            Arc::new(forge_events::test_support::NullPublisher),
        )
        .await
        .unwrap();
        Arc::new(client)
    }

    async fn installable_object(port: u16) -> BuiltinObject {
        silent_client(port).await.builtin_object()
    }

    fn wakes_now(changes: &mut BuiltinRegistryChanges) -> Option<bool> {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        match std::pin::pin!(changes.changed()).poll(&mut context) {
            std::task::Poll::Ready(open) => Some(open),
            std::task::Poll::Pending => None,
        }
    }

    #[derive(Default)]
    struct RecordedConnection {
        disconnects: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl LiveConnection for RecordedConnection {
        fn connect_failure(&self) -> Option<MessageRef> {
            Some(MessageRef::new(MessageCode::from_static("obs", "refused")))
        }

        async fn disconnect(&self) -> ControlOutcome {
            self.disconnects
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    const NEVER_LISTENING_PORT: u16 = 1;

    fn declared_integrations() -> Vec<IntegrationId> {
        vec![
            forge_platform_twitch::TWITCH_INTEGRATION.id,
            forge_platform_youtube::YOUTUBE_INTEGRATION.id,
            forge_platform_kick::KICK_INTEGRATION.id,
            forge_obs::OBS_INTEGRATION.id,
            forge_vtube::VTUBE_INTEGRATION.id,
            forge_discord::DISCORD_INTEGRATION.id,
            forge_midi::MIDI_INTEGRATION.id,
            forge_hotkey::HOTKEY_INTEGRATION.id,
            forge_monobank::MONOBANK_INTEGRATION.id,
        ]
    }

    const TARGET_ROUTED_CORE_RUNNERS: &[&str] = &["twitch.chat.send_message"];

    fn ownership_violations<'a>(
        kinds: impl Iterator<Item = &'a str>,
        owner_of: impl Fn(&str) -> Option<IntegrationId>,
    ) -> Vec<String> {
        let declared = declared_integrations();
        kinds
            .filter(|kind| !TARGET_ROUTED_CORE_RUNNERS.contains(kind))
            .filter_map(|kind| {
                let namespace = kind.split('.').next().unwrap_or(kind);
                let expected = declared
                    .iter()
                    .find(|integration| integration.as_str() == namespace)
                    .cloned();
                let actual = owner_of(kind);
                (actual != expected)
                    .then(|| format!("{kind}: owned by {actual:?}, expected {expected:?}"))
            })
            .collect()
    }

    fn serves_options(registry: &BuiltinRegistry) -> bool {
        registry
            .get(&forge_obs::OBS_INTEGRATION.id)
            .is_some_and(|object| object.option_source.is_some())
    }

    async fn refused_obs_client() -> Arc<forge_obs::ObsClient> {
        let client = Arc::new(
            forge_obs::ObsClient::connect(
                forge_obs::ObsConnectConfig {
                    endpoint: forge_obs::ObsEndpoint::parse(
                        &format!("127.0.0.1:{NEVER_LISTENING_PORT}"),
                        "",
                    )
                    .unwrap(),
                    timing: forge_obs::ObsTiming::default(),
                },
                Arc::new(forge_events::test_support::NullPublisher),
            )
            .await
            .unwrap(),
        );
        client.set_auto_reconnect(false);
        client
    }

    fn refused_vtube_client() -> Arc<forge_vtube::VTubeClient> {
        let (backend, _writes) = crate::test_support::test_backend();
        let client = Arc::new(forge_vtube::VTubeClient::connect(
            forge_vtube::VTubeConfig {
                endpoint: format!("ws://127.0.0.1:{NEVER_LISTENING_PORT}/"),
                ..forge_vtube::VTubeConfig::default()
            },
            Arc::new(forge_events::test_support::NullPublisher),
            backend.credentials_repo(),
        ));
        client.set_auto_reconnect(false);
        client
    }

    fn connection_event(payload: serde_json::Value) -> Event {
        Event::new(EventSource::Core, "platform.connection.changed", payload)
    }

    async fn run_to_close(bus: &Arc<EventBus>, events: EventSubscription) {
        tokio::time::timeout(
            Duration::from_secs(30),
            tokio::spawn(relay_events(
                publisher(bus),
                events,
                "twitch",
                CancellationToken::new(),
            )),
        )
        .await
        .expect("the bridge must exit once every platform sender is gone")
        .unwrap();
    }

    mod registry_changes {
        use super::*;

        #[test]
        fn stays_pending_without_change() {
            let registry = BuiltinRegistry::default();
            let mut changes = registry.changes();

            assert_eq!(wakes_now(&mut changes), None);
        }

        #[tokio::test]
        async fn coalesces_install_burst_into_one_wake() {
            let (_listener, port) = listening_but_silent_port().await;
            let object = installable_object(port).await;
            let registry = BuiltinRegistry::default();
            let mut changes = registry.changes();

            registry.install(object.clone());
            registry.install(object);

            assert_eq!(
                (wakes_now(&mut changes), wakes_now(&mut changes)),
                (Some(true), None)
            );
        }

        #[tokio::test]
        async fn wakes_on_removal() {
            let (_listener, port) = listening_but_silent_port().await;
            let object = installable_object(port).await;
            let id = object.status.id().clone();
            let registry = BuiltinRegistry::default();
            let mut changes = registry.changes();
            registry.install(object);
            wakes_now(&mut changes).expect("install wakes the follower");

            registry.remove(&id);

            assert_eq!(wakes_now(&mut changes), Some(true));
        }

        #[test]
        fn reports_closed_when_registry_dropped() {
            let registry = BuiltinRegistry::default();
            let mut changes = registry.changes();

            drop(registry);

            assert_eq!(wakes_now(&mut changes), Some(false));
        }
    }

    mod obs_seed {
        use super::*;

        #[tokio::test]
        async fn install_registers_option_source() {
            let (_listener, port) = listening_but_silent_port().await;
            let registry = BuiltinRegistry::default();
            let seed = ObsInstallSeed::new(registry.clone());

            seed.install(silent_client(port).await);

            assert!(serves_options(&registry));
        }

        #[tokio::test]
        async fn clear_unregisters_live_client() {
            let (_listener, port) = listening_but_silent_port().await;
            let registry = BuiltinRegistry::default();
            let seed = ObsInstallSeed::new(registry.clone());
            seed.install(silent_client(port).await);

            seed.clear();

            assert!(!serves_options(&registry));
        }

        #[tokio::test]
        async fn disconnect_live_unregisters_live_client() {
            let (_listener, port) = listening_but_silent_port().await;
            let registry = BuiltinRegistry::default();
            let seed = ObsInstallSeed::new(registry.clone());
            seed.install(silent_client(port).await);

            seed.disconnect_live().await;

            assert!(!serves_options(&registry));
        }

        #[tokio::test]
        async fn disconnect_live_disconnects_connection_once() {
            let seed = ObsInstallSeed::new(BuiltinRegistry::default());
            let connection = Arc::new(RecordedConnection::default());
            seed.install_connection(connection.clone());

            seed.disconnect_live().await;
            seed.disconnect_live().await;

            assert_eq!(
                connection
                    .disconnects
                    .load(std::sync::atomic::Ordering::SeqCst),
                1
            );
        }

        #[tokio::test]
        async fn disconnect_live_forgets_connect_failure() {
            let seed = ObsInstallSeed::new(BuiltinRegistry::default());
            seed.install_connection(Arc::new(RecordedConnection::default()));
            assert!(seed.connect_failure().is_some());

            seed.disconnect_live().await;

            assert!(seed.connect_failure().is_none());
        }

        #[tokio::test]
        async fn disconnect_live_empties_slot() {
            let (_listener, port) = listening_but_silent_port().await;
            let seed = ObsInstallSeed::new(BuiltinRegistry::default());
            seed.install(silent_client(port).await);

            seed.disconnect_live().await;

            assert!(seed.live().is_none());
        }

        #[tokio::test]
        async fn disconnect_live_leaves_client_disconnected() {
            let (_listener, port) = listening_but_silent_port().await;
            let seed = ObsInstallSeed::new(BuiltinRegistry::default());
            let client = silent_client(port).await;
            seed.install(Arc::clone(&client));

            seed.disconnect_live().await;

            assert_eq!(client.connection_state(), ConnectionState::Disconnected);
        }

        #[tokio::test]
        async fn reports_live_client_connect_failure() {
            let seed = ObsInstallSeed::new(BuiltinRegistry::default());
            assert!(seed.connect_failure().is_none());

            seed.install(refused_obs_client().await);

            yield_until(|| seed.connect_failure().is_some()).await;
        }

        #[tokio::test]
        async fn clear_forgets_connect_failure() {
            let seed = ObsInstallSeed::new(BuiltinRegistry::default());
            seed.install(refused_obs_client().await);
            yield_until(|| seed.connect_failure().is_some()).await;

            seed.clear();

            assert!(seed.connect_failure().is_none());
        }
    }

    mod vtube_seed {
        use super::*;

        #[tokio::test]
        async fn reports_live_client_connect_failure() {
            let seed = VTubeInstallSeed::new(BuiltinRegistry::default());
            assert!(seed.connect_failure().is_none());

            seed.install(refused_vtube_client());

            yield_until(|| seed.connect_failure().is_some()).await;
        }

        #[tokio::test]
        async fn clear_forgets_connect_failure() {
            let seed = VTubeInstallSeed::new(BuiltinRegistry::default());
            seed.install(refused_vtube_client());
            yield_until(|| seed.connect_failure().is_some()).await;

            seed.clear();

            assert!(seed.connect_failure().is_none());
        }
    }

    mod trigger_ownership {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn matches_namespace_or_core() {
            let (triggers, _) = every_registry_entry().await;

            let violations = ownership_violations(triggers.all().map(|d| d.id()), |kind| {
                triggers.owning_integration(kind).cloned()
            });

            assert!(violations.is_empty(), "{violations:#?}");
        }

        #[rstest]
        #[case::twitch(forge_platform_twitch::TWITCH_INTEGRATION.id)]
        #[case::midi(forge_midi::MIDI_INTEGRATION.id)]
        #[case::hotkey(forge_hotkey::HOTKEY_INTEGRATION.id)]
        #[tokio::test]
        async fn integration_owns_trigger(#[case] integration: IntegrationId) {
            let (triggers, _) = every_registry_entry().await;

            assert!(
                triggers
                    .all()
                    .any(|d| triggers.owning_integration(d.id()) == Some(&integration))
            );
        }
    }

    mod sub_action_ownership {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn matches_namespace_or_core() {
            let (_, sub_actions) = every_registry_entry().await;

            let violations = ownership_violations(sub_actions.all().map(|r| r.id()), |kind| {
                sub_actions.owning_integration(kind).cloned()
            });

            assert!(violations.is_empty(), "{violations:#?}");
        }

        #[rstest]
        #[case::twitch(forge_platform_twitch::TWITCH_INTEGRATION.id)]
        #[case::youtube(forge_platform_youtube::YOUTUBE_INTEGRATION.id)]
        #[case::kick(forge_platform_kick::KICK_INTEGRATION.id)]
        #[case::obs(forge_obs::OBS_INTEGRATION.id)]
        #[case::vtube(forge_vtube::VTUBE_INTEGRATION.id)]
        #[case::discord(forge_discord::DISCORD_INTEGRATION.id)]
        #[case::midi(forge_midi::MIDI_INTEGRATION.id)]
        #[tokio::test]
        async fn integration_owns_sub_action(#[case] integration: IntegrationId) {
            let (_, sub_actions) = every_registry_entry().await;

            assert!(
                sub_actions
                    .all()
                    .any(|r| sub_actions.owning_integration(r.id()) == Some(&integration))
            );
        }
    }

    mod relay_events {
        use super::*;

        #[tokio::test]
        async fn forwards_final_events() {
            let bus = test_bus();
            let mut observer = bus.subscribe();
            let platform = EventChannel::new(16);
            let events = platform.subscribe();
            for state in ["connected", "disconnected"] {
                platform.publish(connection_event(serde_json::json!({ "state": state })));
            }
            drop(platform);

            run_to_close(&bus, events).await;

            let mut forwarded = Vec::new();
            for _ in 0..2 {
                forwarded.push(observer.recv().await.unwrap().payload["state"].clone());
            }
            assert_eq!(forwarded, ["connected", "disconnected"]);
        }

        #[tokio::test]
        async fn exits_when_channel_closes() {
            let bus = test_bus();
            let platform = EventChannel::new(16);
            let bridge = tokio::spawn(relay_events(
                publisher(&bus),
                platform.subscribe(),
                "twitch",
                CancellationToken::new(),
            ));

            drop(platform);

            assert!(
                tokio::time::timeout(Duration::from_secs(30), bridge)
                    .await
                    .is_ok()
            );
        }

        const CAPACITY: usize = 4;
        const SENT: usize = 10;

        fn lagged_events(bus: &Arc<EventBus>) -> EventSubscription {
            let platform = EventChannel::new(CAPACITY);
            let events = platform
                .subscribe()
                .recording_lag(bus.relay_lag(event_relay_consumer(PlatformId::Twitch)));
            for index in 0..SENT {
                platform.publish(connection_event(serde_json::json!({ "index": index })));
            }
            events
        }

        #[tokio::test]
        async fn records_skipped_events_on_lag() {
            let bus = test_bus();
            let events = lagged_events(&bus);

            run_to_close(&bus, events).await;

            let skipped = bus
                .loss_report()
                .into_iter()
                .find(|entry| entry.consumer == event_relay_consumer(PlatformId::Twitch))
                .map(|entry| entry.loss.skipped);
            assert_eq!(skipped, Some((SENT - CAPACITY) as u64));
        }

        #[tokio::test]
        async fn keeps_forwarding_after_lag() {
            let bus = test_bus();
            let mut observer = bus.subscribe();
            let events = lagged_events(&bus);

            run_to_close(&bus, events).await;

            let mut forwarded = Vec::new();
            for _ in (SENT - CAPACITY)..SENT {
                forwarded.push(observer.recv().await.unwrap().payload["index"].clone());
            }
            assert_eq!(forwarded, ((SENT - CAPACITY)..SENT).collect::<Vec<_>>());
        }
    }
}
