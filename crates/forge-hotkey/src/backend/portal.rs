#![cfg(target_os = "linux")]

use forge_types::RecoverMutex;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use forge_net::{TaskOwner, TaskShutdown};
use tokio::sync::{mpsc, oneshot};
use tokio_stream::StreamExt;
use zbus::Connection;
use zbus::{ObjectPath, OwnedObjectPath, OwnedVariant, Variant};

use crate::backend::portal_request::{
    PORTAL_DESTINATION, PORTAL_OBJECT_PATH, PortalOutcome, call_with_response, make_token,
    object_path_result,
};
use crate::backend::portal_trigger::preferred_trigger;
use crate::backend::{
    BackendSessionEvent, HotkeyBackend, HotkeyFiredEvent, HotkeyId, wall_clock_us,
};
use crate::bindings::row::HotkeyEdge;
use crate::combo::HotkeyCombo;
use crate::error::HotkeyError;

const GLOBAL_SHORTCUTS_INTERFACE: &str = "org.freedesktop.portal.GlobalShortcuts";
const HOST_REGISTRY_INTERFACE: &str = "org.freedesktop.host.portal.Registry";
const SESSION_INTERFACE: &str = "org.freedesktop.portal.Session";
const ACTIVATED_SIGNAL: &str = "Activated";
const DEACTIVATED_SIGNAL: &str = "Deactivated";

const OPTION_HANDLE_TOKEN: &str = "handle_token";
const OPTION_SESSION_HANDLE_TOKEN: &str = "session_handle_token";
const RESULT_SESSION_HANDLE: &str = "session_handle";
const RESULT_SHORTCUTS: &str = "shortcuts";
const SHORTCUT_DESCRIPTION: &str = "description";
const SHORTCUT_PREFERRED_TRIGGER: &str = "preferred_trigger";
const SHORTCUT_TRIGGER_DESCRIPTION: &str = "trigger_description";
const NO_PARENT_WINDOW: &str = "";

const CREATE_SESSION_TIMEOUT: Duration = Duration::from_secs(10);
const BIND_RESPONSE_TIMEOUT: Duration = Duration::from_secs(120);
const SESSION_RECREATE_ATTEMPTS: u32 = 3;
const SESSION_RECREATE_FIRST_BACKOFF: Duration = Duration::from_secs(1);
const RESUBSCRIBE_DELAY: Duration = Duration::from_secs(5);

const COMMAND_QUEUE_CAPACITY: usize = 64;
const FIRED_QUEUE_CAPACITY: usize = 64;
const EDGE_QUEUE_CAPACITY: usize = 64;
const NOTICE_QUEUE_CAPACITY: usize = 4;

pub(crate) struct ShortcutEdge {
    pub(crate) session: String,
    pub(crate) shortcut_id: String,
    pub(crate) edge: HotkeyEdge,
}

#[async_trait::async_trait]
pub(crate) trait ShortcutsPortal: Send + Sync {
    async fn register_app_id(&self);

    async fn create_session(&self) -> Result<String, HotkeyError>;

    async fn bind_shortcuts(
        &self,
        session: &str,
        combos: &[HotkeyCombo],
    ) -> Result<HashMap<String, String>, HotkeyError>;

    async fn close_session(&self, session: &str);

    fn listen_until_portal_restart(
        &self,
        tasks: &TaskOwner,
        edges: mpsc::Sender<ShortcutEdge>,
        restarts: mpsc::Sender<()>,
    );
}

pub(crate) struct PortalBackend {
    cmd_tx: mpsc::Sender<PortalCmd>,
    tasks: TaskOwner,
    fired_rx_slot: Mutex<Option<mpsc::Receiver<HotkeyFiredEvent>>>,
    restart_rx_slot: Mutex<Option<mpsc::Receiver<()>>>,
    session_rx_slot: Mutex<Option<mpsc::Receiver<BackendSessionEvent>>>,
}

enum PortalCmd {
    Register(
        HotkeyId,
        HotkeyCombo,
        oneshot::Sender<Result<(), HotkeyError>>,
    ),
    Unregister(HotkeyId, oneshot::Sender<Result<(), HotkeyError>>),
}

struct PortalOutputs {
    fired_tx: mpsc::Sender<HotkeyFiredEvent>,
    restart_notice_tx: mpsc::Sender<()>,
    session_tx: mpsc::Sender<BackendSessionEvent>,
}

struct PortalSignals {
    edge_tx: mpsc::Sender<ShortcutEdge>,
    edge_rx: mpsc::Receiver<ShortcutEdge>,
    restart_tx: mpsc::Sender<()>,
    restart_rx: mpsc::Receiver<()>,
}

pub(crate) async fn session_portal(
    app_name: &str,
) -> Result<Arc<dyn ShortcutsPortal>, HotkeyError> {
    if std::env::var("WAYLAND_DISPLAY").is_err() {
        return Err(HotkeyError::PortalUnavailable {
            reason: "not a Wayland session".to_owned(),
        });
    }

    let conn = Connection::session()
        .await
        .map_err(|e| HotkeyError::PortalUnavailable {
            reason: format!("D-Bus session unavailable: {e}"),
        })?;

    Ok(Arc::new(DbusShortcutsPortal {
        conn,
        app_name: app_name.to_owned(),
    }))
}

impl PortalBackend {
    pub(crate) async fn new(portal: Arc<dyn ShortcutsPortal>) -> Result<Self, HotkeyError> {
        portal.register_app_id().await;

        let session_path =
            portal
                .create_session()
                .await
                .map_err(|reason| HotkeyError::PortalUnavailable {
                    reason: format!("GlobalShortcuts portal not available: {reason}"),
                })?;

        let (cmd_tx, cmd_rx) = mpsc::channel::<PortalCmd>(COMMAND_QUEUE_CAPACITY);
        let (fired_tx, fired_rx) = mpsc::channel::<HotkeyFiredEvent>(FIRED_QUEUE_CAPACITY);
        let (restart_notice_tx, restart_notice_rx) = mpsc::channel::<()>(NOTICE_QUEUE_CAPACITY);
        let (session_tx, session_rx) = mpsc::channel::<BackendSessionEvent>(NOTICE_QUEUE_CAPACITY);
        let (edge_tx, edge_rx) = mpsc::channel::<ShortcutEdge>(EDGE_QUEUE_CAPACITY);
        let (restart_tx, restart_rx) = mpsc::channel::<()>(NOTICE_QUEUE_CAPACITY);

        let tasks = TaskOwner::new();
        let session = PortalSession {
            portal,
            tasks: tasks.clone(),
            session: Some(session_path),
            session_bound: false,
            registered: HashMap::new(),
            shortcut_ids: HashMap::new(),
            session_lost: false,
            restart_pending: false,
            signals: PortalSignals {
                edge_tx,
                edge_rx,
                restart_tx,
                restart_rx,
            },
            outputs: PortalOutputs {
                fired_tx,
                restart_notice_tx,
                session_tx,
            },
        };
        tasks.spawn_until_stopped(session.run(cmd_rx));

        Ok(Self {
            cmd_tx,
            tasks,
            fired_rx_slot: Mutex::new(Some(fired_rx)),
            restart_rx_slot: Mutex::new(Some(restart_notice_rx)),
            session_rx_slot: Mutex::new(Some(session_rx)),
        })
    }
}

#[async_trait::async_trait]
impl HotkeyBackend for PortalBackend {
    async fn register(&self, id: HotkeyId, combo: &HotkeyCombo) -> Result<(), HotkeyError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.cmd_tx
            .send(PortalCmd::Register(id, combo.clone(), reply_tx))
            .await
            .map_err(|_| HotkeyError::Backend("portal session task stopped".to_owned()))?;
        reply_rx
            .await
            .map_err(|_| HotkeyError::Backend("portal session task stopped".to_owned()))?
    }

    async fn unregister(&self, id: HotkeyId) -> Result<(), HotkeyError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.cmd_tx
            .send(PortalCmd::Unregister(id, reply_tx))
            .await
            .map_err(|_| HotkeyError::Backend("portal session task stopped".to_owned()))?;
        reply_rx
            .await
            .map_err(|_| HotkeyError::Backend("portal session task stopped".to_owned()))?
    }

    async fn shutdown(&self, grace: Duration) -> TaskShutdown {
        self.tasks.shutdown(grace).await
    }

    fn fired_rx(&self) -> Option<mpsc::Receiver<HotkeyFiredEvent>> {
        self.fired_rx_slot.lock_recover().take()
    }

    fn delivery_gate_only(&self) -> bool {
        true
    }

    fn restart_rx(&self) -> Option<mpsc::Receiver<()>> {
        self.restart_rx_slot.lock_recover().take()
    }

    fn session_events_rx(&self) -> Option<mpsc::Receiver<BackendSessionEvent>> {
        self.session_rx_slot.lock_recover().take()
    }
}

struct PortalSession {
    portal: Arc<dyn ShortcutsPortal>,
    tasks: TaskOwner,
    session: Option<String>,
    session_bound: bool,
    registered: HashMap<HotkeyId, HotkeyCombo>,
    shortcut_ids: HashMap<String, HotkeyId>,
    session_lost: bool,
    restart_pending: bool,
    signals: PortalSignals,
    outputs: PortalOutputs,
}

impl PortalSession {
    async fn run(mut self, mut cmd_rx: mpsc::Receiver<PortalCmd>) {
        self.listen();

        loop {
            tokio::select! {
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(PortalCmd::Register(id, combo, reply)) => {
                            let outcome = self.register(id, combo).await;
                            #[expect(
                                clippy::let_underscore_must_use,
                                reason = "the requester may stop waiting for the reply"
                            )]
                            let _ = reply.send(outcome);
                        }
                        Some(PortalCmd::Unregister(id, reply)) => {
                            let outcome = self.unregister(id).await;
                            #[expect(
                                clippy::let_underscore_must_use,
                                reason = "the requester may stop waiting for the reply"
                            )]
                            let _ = reply.send(outcome);
                        }
                        None => break,
                    }
                }
                Some(shortcut) = self.signals.edge_rx.recv() => {
                    self.forward_edge(shortcut).await;
                }
                Some(()) = self.signals.restart_rx.recv() => {
                    self.restart_pending = true;
                }
            }

            while std::mem::take(&mut self.restart_pending) {
                self.recover_from_restart().await;
            }
        }
    }

    fn listen(&self) {
        self.portal.listen_until_portal_restart(
            &self.tasks,
            self.signals.edge_tx.clone(),
            self.signals.restart_tx.clone(),
        );
    }

    async fn serve_signals_while<T>(&mut self, call: impl Future<Output = T>) -> T {
        let mut call = std::pin::pin!(call);
        loop {
            tokio::select! {
                out = &mut call => return out,
                Some(shortcut) = self.signals.edge_rx.recv() => {
                    self.forward_edge(shortcut).await;
                }
                Some(()) = self.signals.restart_rx.recv() => {
                    self.restart_pending = true;
                }
            }
        }
    }

    async fn recover_from_restart(&mut self) {
        tracing::info!("portal daemon restarted - recreating the shortcuts session");
        if self.outputs.restart_notice_tx.send(()).await.is_err() {
            tracing::debug!("hotkey supervisor stopped; portal restart notice dropped");
        }
        self.listen();
        let outcome = self.recreate().await;
        self.note_session_outcome(outcome).await;
    }

    async fn register(&mut self, id: HotkeyId, combo: HotkeyCombo) -> Result<(), HotkeyError> {
        let shortcut_id = combo.as_str().to_owned();
        self.shortcut_ids.insert(shortcut_id.clone(), id);
        self.registered.insert(id, combo);

        let rejection = match self.bind().await {
            Ok(bound) if bound.contains_key(&shortcut_id) => {
                self.note_session_outcome(Ok(())).await;
                return Ok(());
            }
            Ok(_) => {
                self.registered.remove(&id);
                self.shortcut_ids.remove(&shortcut_id);
                self.note_session_outcome(Ok(())).await;
                "the desktop left it out of the bound shortcuts".to_owned()
            }
            Err(reason) => {
                self.registered.remove(&id);
                self.shortcut_ids.remove(&shortcut_id);
                let restored = self.bind().await.map(|_| ());
                self.note_session_outcome(restored).await;
                reason.to_string()
            }
        };

        Err(HotkeyError::BindRejected {
            combo: shortcut_id,
            reason: rejection,
        })
    }

    async fn unregister(&mut self, id: HotkeyId) -> Result<(), HotkeyError> {
        let Some(combo) = self.registered.remove(&id) else {
            return Ok(());
        };
        self.shortcut_ids.remove(combo.as_str());
        let outcome = self.bind().await.map(|_| ());
        let reply = match &outcome {
            Ok(()) => Ok(()),
            Err(reason) => Err(HotkeyError::Backend(reason.to_string())),
        };
        self.note_session_outcome(outcome).await;
        reply
    }

    async fn note_session_outcome(&mut self, outcome: Result<(), HotkeyError>) {
        let event = match outcome {
            Ok(()) if self.session_lost => BackendSessionEvent::Restored,
            Ok(()) => return,
            Err(reason) => {
                tracing::warn!(%reason, "global shortcuts session is not bound");
                BackendSessionEvent::Lost(reason.to_string())
            }
        };
        self.session_lost = matches!(event, BackendSessionEvent::Lost(_));
        if self.outputs.session_tx.send(event).await.is_err() {
            tracing::debug!("hotkey supervisor stopped; session event dropped");
        }
    }

    async fn forward_edge(&self, shortcut: ShortcutEdge) {
        if self.session.as_deref() != Some(shortcut.session.as_str()) {
            return;
        }
        let Some(&id) = self.shortcut_ids.get(&shortcut.shortcut_id) else {
            return;
        };
        let Some(combo) = self.registered.get(&id) else {
            return;
        };
        if self
            .outputs
            .fired_tx
            .send(HotkeyFiredEvent {
                id,
                combo: combo.clone(),
                timestamp_us: wall_clock_us(),
                edge: shortcut.edge,
            })
            .await
            .is_err()
        {
            tracing::debug!("hotkey supervisor stopped; portal edge dropped");
        }
    }

    async fn create_session(&mut self) -> Result<String, HotkeyError> {
        let portal = Arc::clone(&self.portal);
        self.serve_signals_while(async move { portal.create_session().await })
            .await
    }

    async fn recreate(&mut self) -> Result<(), HotkeyError> {
        self.portal.register_app_id().await;
        self.session = None;
        self.session_bound = false;

        let mut backoff = SESSION_RECREATE_FIRST_BACKOFF;
        let mut attempt = 1;
        let session_path = loop {
            match self.create_session().await {
                Ok(path) => break path,
                Err(reason) if attempt >= SESSION_RECREATE_ATTEMPTS => {
                    return Err(HotkeyError::PortalSessionNotRecreated(Box::new(reason)));
                }
                Err(reason) => {
                    tracing::debug!(attempt, %reason, "CreateSession after portal restart failed; retrying");
                    self.serve_signals_while(tokio::time::sleep(backoff)).await;
                    backoff = backoff.saturating_mul(2);
                    attempt += 1;
                }
            }
        };
        self.session = Some(session_path);

        if self.registered.is_empty() {
            return Ok(());
        }
        let bound = self.bind().await?;
        for combo in self.registered.values() {
            if !bound.contains_key(combo.as_str()) {
                tracing::warn!(combo = %combo, "the desktop did not rebind this shortcut after the portal restart");
            }
        }
        Ok(())
    }

    async fn unbound_session(&mut self) -> Result<String, HotkeyError> {
        if !self.session_bound
            && let Some(path) = &self.session
        {
            return Ok(path.clone());
        }
        if let Some(stale) = self.session.take() {
            self.portal.close_session(&stale).await;
        }
        self.session_bound = false;
        let path = self.create_session().await?;
        self.session = Some(path.clone());
        Ok(path)
    }

    async fn bind(&mut self) -> Result<HashMap<String, String>, HotkeyError> {
        let session = self.unbound_session().await?;
        self.session_bound = true;

        let combos: Vec<HotkeyCombo> = self.registered.values().cloned().collect();
        let portal = Arc::clone(&self.portal);
        let bound = self
            .serve_signals_while(async move { portal.bind_shortcuts(&session, &combos).await })
            .await?;

        for (shortcut_id, trigger) in &bound {
            if trigger.is_empty() {
                tracing::warn!(
                    shortcut = %shortcut_id,
                    "global shortcut bound without a key; assign one in the desktop shortcut settings"
                );
            } else {
                tracing::info!(shortcut = %shortcut_id, %trigger, "global shortcut bound");
            }
        }
        Ok(bound)
    }
}

struct DbusShortcutsPortal {
    conn: Connection,
    app_name: String,
}

#[async_trait::async_trait]
impl ShortcutsPortal for DbusShortcutsPortal {
    async fn register_app_id(&self) {
        register_host_app_id(&self.conn, &self.app_name).await;
    }

    async fn create_session(&self) -> Result<String, HotkeyError> {
        create_portal_session(&self.conn, &self.app_name)
            .await
            .map(|path| path.as_str().to_owned())
    }

    async fn bind_shortcuts(
        &self,
        session: &str,
        combos: &[HotkeyCombo],
    ) -> Result<HashMap<String, String>, HotkeyError> {
        let proxy = global_shortcuts_proxy(&self.conn)
            .await
            .map_err(portal_call_failed)?;
        let session = ObjectPath::try_from(session).map_err(portal_call_failed)?;

        let shortcuts: Vec<(&str, HashMap<&str, Variant<'_>>)> = combos
            .iter()
            .map(|combo| (combo.as_str(), shortcut_properties(combo)))
            .collect();

        let handle_token = make_token(&self.app_name, "bind");
        let options: HashMap<&str, Variant<'_>> =
            HashMap::from([(OPTION_HANDLE_TOKEN, Variant::from(handle_token.as_str()))]);

        let results = call_with_response(
            &self.conn,
            &proxy,
            "BindShortcuts",
            &(session, shortcuts, NO_PARENT_WINDOW, options),
            &handle_token,
            BIND_RESPONSE_TIMEOUT,
        )
        .await
        .map_err(portal_call_failed)?
        .into_results("BindShortcuts")?;

        Ok(bound_triggers(&results))
    }

    async fn close_session(&self, session: &str) {
        close_session(&self.conn, session).await;
    }

    fn listen_until_portal_restart(
        &self,
        tasks: &TaskOwner,
        edges: mpsc::Sender<ShortcutEdge>,
        restarts: mpsc::Sender<()>,
    ) {
        tasks.spawn_until_stopped(signal_listener_task(self.conn.clone(), edges, restarts));
    }
}

fn shortcut_properties(combo: &HotkeyCombo) -> HashMap<&'static str, Variant<'_>> {
    HashMap::from([
        (SHORTCUT_DESCRIPTION, Variant::from(combo.as_str())),
        (
            SHORTCUT_PREFERRED_TRIGGER,
            Variant::from(preferred_trigger(combo)),
        ),
    ])
}

fn bound_triggers(results: &HashMap<String, OwnedVariant>) -> HashMap<String, String> {
    let Some(Variant::Array(entries)) = results.get(RESULT_SHORTCUTS).map(|v| &**v) else {
        return HashMap::new();
    };
    entries
        .inner()
        .iter()
        .filter_map(|entry| {
            let Variant::Structure(shortcut) = entry else {
                return None;
            };
            let [Variant::Str(id), Variant::Dict(props)] = shortcut.fields() else {
                return None;
            };
            let trigger = props
                .iter()
                .find_map(|(key, value)| match (key, unwrap_variant(value)) {
                    (Variant::Str(k), Variant::Str(trigger))
                        if k.as_str() == SHORTCUT_TRIGGER_DESCRIPTION =>
                    {
                        Some(trigger.as_str().to_owned())
                    }
                    _ => None,
                })
                .unwrap_or_default();
            Some((id.as_str().to_owned(), trigger))
        })
        .collect()
}

fn unwrap_variant<'a>(value: &'a Variant<'a>) -> &'a Variant<'a> {
    match value {
        Variant::Variant(inner) => inner,
        other => other,
    }
}

async fn global_shortcuts_proxy(conn: &Connection) -> zbus::Result<zbus::Proxy<'static>> {
    zbus::Proxy::new(
        conn,
        PORTAL_DESTINATION,
        PORTAL_OBJECT_PATH,
        GLOBAL_SHORTCUTS_INTERFACE,
    )
    .await
}

async fn register_host_app_id(conn: &Connection, app_id: &str) {
    let proxy = match zbus::Proxy::new(
        conn,
        PORTAL_DESTINATION,
        PORTAL_OBJECT_PATH,
        HOST_REGISTRY_INTERFACE,
    )
    .await
    {
        Ok(p) => p,
        Err(e) => {
            tracing::debug!(error = %e, "host registry portal absent; continuing without app id");
            return;
        }
    };

    let options: HashMap<&str, Variant<'_>> = HashMap::new();
    if let Err(e) = proxy.call::<_, _, ()>("Register", &(app_id, options)).await {
        tracing::debug!(error = %e, "host app id registration skipped");
    }
}

async fn create_portal_session(
    conn: &Connection,
    app_name: &str,
) -> Result<OwnedObjectPath, HotkeyError> {
    let proxy = global_shortcuts_proxy(conn)
        .await
        .map_err(portal_call_failed)?;

    let handle_token = make_token(app_name, "session");
    let session_token = make_token(app_name, "sess");
    let options: HashMap<&str, Variant<'_>> = HashMap::from([
        (OPTION_HANDLE_TOKEN, Variant::from(handle_token.as_str())),
        (
            OPTION_SESSION_HANDLE_TOKEN,
            Variant::from(session_token.as_str()),
        ),
    ]);

    let outcome: PortalOutcome = call_with_response(
        conn,
        &proxy,
        "CreateSession",
        &(options,),
        &handle_token,
        CREATE_SESSION_TIMEOUT,
    )
    .await
    .map_err(portal_call_failed)?;
    let results = outcome.into_results("CreateSession")?;

    object_path_result(&results, RESULT_SESSION_HANDLE).ok_or(HotkeyError::PortalSessionMissing)
}

fn portal_call_failed(cause: impl std::fmt::Display) -> HotkeyError {
    HotkeyError::PortalCall(cause.to_string())
}

async fn close_session(conn: &Connection, session_path: &str) {
    let proxy =
        match zbus::Proxy::new(conn, PORTAL_DESTINATION, session_path, SESSION_INTERFACE).await {
            Ok(p) => p,
            Err(e) => {
                tracing::debug!(error = %e, "portal session proxy unavailable; skipping Close");
                return;
            }
        };
    if let Err(e) = proxy.call::<_, _, ()>("Close", &()).await {
        tracing::debug!(error = %e, "portal session Close failed");
    }
}

async fn signal_listener_task(
    conn: Connection,
    edge_tx: mpsc::Sender<ShortcutEdge>,
    owner_restart_tx: mpsc::Sender<()>,
) {
    let exit = listen_for_signals(&conn, &edge_tx, &owner_restart_tx).await;
    resubscribe_after(exit, &owner_restart_tx).await;
}

async fn resubscribe_after(exit: ListenerExit, owner_restart_tx: &mpsc::Sender<()>) {
    if exit == ListenerExit::SignalsLost {
        tokio::time::sleep(RESUBSCRIBE_DELAY).await;
        if owner_restart_tx.send(()).await.is_err() {
            tracing::debug!("portal backend stopped; resubscribe request dropped");
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ListenerExit {
    OwnerRestarted,
    SignalsLost,
}

async fn listen_for_signals(
    conn: &Connection,
    edge_tx: &mpsc::Sender<ShortcutEdge>,
    owner_restart_tx: &mpsc::Sender<()>,
) -> ListenerExit {
    let shortcuts_proxy = match global_shortcuts_proxy(conn).await {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(error = %e, "failed to create portal proxy for signals");
            return ListenerExit::SignalsLost;
        }
    };

    let dbus_proxy = match zbus::fdo::DBusProxy::new(conn).await {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(error = %e, "failed to create DBus proxy");
            return ListenerExit::SignalsLost;
        }
    };

    let activated_stream = match shortcuts_proxy.receive_signal(ACTIVATED_SIGNAL).await {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(error = %e, "failed to subscribe to Activated signal");
            return ListenerExit::SignalsLost;
        }
    };

    let deactivated_stream = match shortcuts_proxy.receive_signal(DEACTIVATED_SIGNAL).await {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(error = %e, "failed to subscribe to Deactivated signal");
            return ListenerExit::SignalsLost;
        }
    };

    let name_owner_stream = match dbus_proxy.receive_name_owner_changed().await {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(error = %e, "failed to subscribe to NameOwnerChanged");
            return ListenerExit::SignalsLost;
        }
    };

    let mut activated_stream = std::pin::pin!(activated_stream);
    let mut deactivated_stream = std::pin::pin!(deactivated_stream);
    let mut name_owner_stream = std::pin::pin!(name_owner_stream);

    loop {
        tokio::select! {
            maybe_msg = activated_stream.next() => {
                let Some(msg) = maybe_msg else { return ListenerExit::SignalsLost };
                if let Some(shortcut) = parse_shortcut_signal(&msg, HotkeyEdge::Press)
                    && edge_tx.send(shortcut).await.is_err()
                {
                    tracing::debug!("portal backend stopped; press edge dropped");
                }
            }
            maybe_msg = deactivated_stream.next() => {
                let Some(msg) = maybe_msg else { return ListenerExit::SignalsLost };
                if let Some(shortcut) = parse_shortcut_signal(&msg, HotkeyEdge::Release)
                    && edge_tx.send(shortcut).await.is_err()
                {
                    tracing::debug!("portal backend stopped; release edge dropped");
                }
            }
            maybe_change = name_owner_stream.next() => {
                let Some(change) = maybe_change else { return ListenerExit::SignalsLost };
                if let Ok(args) = change.args()
                    && args.name() == PORTAL_DESTINATION
                    && !args.new_owner().as_deref().unwrap_or("").is_empty()
                {
                    if owner_restart_tx.send(()).await.is_err() {
                        tracing::debug!("portal backend stopped; owner restart dropped");
                    }
                    return ListenerExit::OwnerRestarted;
                }
            }
        }
    }
}

fn parse_shortcut_signal(msg: &zbus::Message, edge: HotkeyEdge) -> Option<ShortcutEdge> {
    let (session, shortcut_id, _timestamp, _options): (
        OwnedObjectPath,
        String,
        u64,
        HashMap<String, OwnedVariant>,
    ) = msg.body().deserialize().ok()?;
    Some(ShortcutEdge {
        session: session.as_str().to_owned(),
        shortcut_id,
        edge,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SESSION: &str = "/org/freedesktop/portal/desktop/session/1_42/forge_sess_0";

    fn message<B>(interface: &str, member: &str, body: &B) -> zbus::Message
    where
        B: serde::Serialize + zbus::DynamicType,
    {
        zbus::Message::signal(PORTAL_OBJECT_PATH, interface, member)
            .build(body)
            .unwrap()
    }

    fn bind_response(
        shortcuts: Vec<(&str, HashMap<&str, Variant<'_>>)>,
    ) -> HashMap<String, OwnedVariant> {
        let mut results: HashMap<&str, Variant<'_>> = HashMap::new();
        results.insert(RESULT_SHORTCUTS, Variant::from(shortcuts));
        let msg = message(
            "org.freedesktop.portal.Request",
            "Response",
            &(0_u32, results),
        );
        let (_code, decoded): (u32, HashMap<String, OwnedVariant>) =
            msg.body().deserialize().unwrap();
        decoded
    }

    const CTRL_F1: &str = "Ctrl+F1";
    const ALT_F2: &str = "Alt+F2";
    const SHIFT_F3: &str = "Shift+F3";
    const CTRL_F4: &str = "Ctrl+F4";
    const FIRST: HotkeyId = HotkeyId(1);
    const SECOND: HotkeyId = HotkeyId(2);
    const THIRD: HotkeyId = HotkeyId(3);
    const FOURTH: HotkeyId = HotkeyId(4);
    const CREATE_FAILURE: &str = "portal is not ready";
    const DEAD_SESSION: &str = "Invalid session";
    const ABANDONED_BIND: &str = "bind abandoned";
    const WAIT: Duration = Duration::from_secs(5);

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum PortalCall {
        RegisterAppId,
        Create(String),
        CreateFailed,
        Bind(String, Vec<String>),
        Close(String),
    }

    enum BindReply {
        Reject(&'static str),
        Only(&'static str),
        Hold(oneshot::Receiver<()>),
    }

    #[derive(Default)]
    struct FakeState {
        calls: Vec<(tokio::time::Instant, PortalCall)>,
        failing_creates: u32,
        replies: std::collections::VecDeque<BindReply>,
        live: std::collections::HashSet<String>,
        sessions_created: u32,
        listeners: Vec<(mpsc::Sender<ShortcutEdge>, mpsc::Sender<()>)>,
    }

    struct FakePortal {
        state: Mutex<FakeState>,
        call_count: tokio::sync::watch::Sender<usize>,
    }

    impl FakePortal {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                state: Mutex::new(FakeState::default()),
                call_count: tokio::sync::watch::channel(0).0,
            })
        }

        fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
            self.state.lock().unwrap()
        }

        fn record(&self, call: PortalCall) {
            let count = {
                let mut state = self.state();
                state.calls.push((tokio::time::Instant::now(), call));
                state.calls.len()
            };
            self.call_count.send_replace(count);
        }

        fn mark(&self) -> usize {
            self.state().calls.len()
        }

        fn calls_since(&self, mark: usize) -> Vec<PortalCall> {
            self.state().calls[mark..]
                .iter()
                .map(|(_, call)| call.clone())
                .collect()
        }

        fn create_times_since(&self, mark: usize) -> Vec<tokio::time::Instant> {
            self.state().calls[mark..]
                .iter()
                .filter(|(_, call)| {
                    matches!(call, PortalCall::Create(_) | PortalCall::CreateFailed)
                })
                .map(|(at, _)| *at)
                .collect()
        }

        async fn wait_for_calls(&self, count: usize) {
            let mut seen = self.call_count.subscribe();
            tokio::time::timeout(WAIT, seen.wait_for(|calls| *calls >= count))
                .await
                .unwrap()
                .unwrap();
        }

        fn fail_next_creates(&self, attempts: u32) {
            self.state().failing_creates = attempts;
        }

        fn reply_to_next_bind(&self, reply: BindReply) {
            self.state().replies.push_back(reply);
        }

        fn hold_next_bind(&self) -> oneshot::Sender<()> {
            let (release, held) = oneshot::channel();
            self.reply_to_next_bind(BindReply::Hold(held));
            release
        }

        fn listener_count(&self) -> usize {
            self.state().listeners.len()
        }

        fn restart_daemon(&self) {
            let restarts = {
                let mut state = self.state();
                state.live.clear();
                state.listeners.last().unwrap().1.clone()
            };
            restarts.try_send(()).unwrap();
        }

        async fn emit(&self, session: &str, shortcut: &str, edge: HotkeyEdge) {
            let edges = self.state().listeners.last().unwrap().0.clone();
            edges
                .send(ShortcutEdge {
                    session: session.to_owned(),
                    shortcut_id: shortcut.to_owned(),
                    edge,
                })
                .await
                .unwrap();
        }
    }

    #[async_trait::async_trait]
    impl ShortcutsPortal for FakePortal {
        async fn register_app_id(&self) {
            self.record(PortalCall::RegisterAppId);
        }

        async fn create_session(&self) -> Result<String, HotkeyError> {
            let created = {
                let mut state = self.state();
                if state.failing_creates > 0 {
                    state.failing_creates -= 1;
                    None
                } else {
                    state.sessions_created += 1;
                    let path = session_path(state.sessions_created);
                    state.live.insert(path.clone());
                    Some(path)
                }
            };
            match created {
                Some(path) => {
                    self.record(PortalCall::Create(path.clone()));
                    Ok(path)
                }
                None => {
                    self.record(PortalCall::CreateFailed);
                    Err(HotkeyError::PortalCall(CREATE_FAILURE.to_owned()))
                }
            }
        }

        async fn bind_shortcuts(
            &self,
            session: &str,
            combos: &[HotkeyCombo],
        ) -> Result<HashMap<String, String>, HotkeyError> {
            let mut ids: Vec<String> = combos.iter().map(|c| c.as_str().to_owned()).collect();
            ids.sort();
            let reply = {
                let mut state = self.state();
                if state.live.contains(session) {
                    Ok(state.replies.pop_front())
                } else {
                    Err(HotkeyError::PortalCall(DEAD_SESSION.to_owned()))
                }
            };
            self.record(PortalCall::Bind(session.to_owned(), ids.clone()));
            match reply? {
                Some(BindReply::Reject(reason)) => {
                    return Err(HotkeyError::PortalCall(reason.to_owned()));
                }
                Some(BindReply::Only(kept)) => ids.retain(|id| id == kept),
                Some(BindReply::Hold(released)) => {
                    if released.await.is_err() {
                        return Err(HotkeyError::PortalCall(ABANDONED_BIND.to_owned()));
                    }
                }
                None => {}
            }
            Ok(ids.into_iter().map(|id| (id.clone(), id)).collect())
        }

        async fn close_session(&self, session: &str) {
            self.state().live.remove(session);
            self.record(PortalCall::Close(session.to_owned()));
        }

        fn listen_until_portal_restart(
            &self,
            _tasks: &TaskOwner,
            edges: mpsc::Sender<ShortcutEdge>,
            restarts: mpsc::Sender<()>,
        ) {
            self.state().listeners.push((edges, restarts));
        }
    }

    fn session_path(n: u32) -> String {
        format!("/org/freedesktop/portal/desktop/session/1_42/fake_{n}")
    }

    fn create(n: u32) -> PortalCall {
        PortalCall::Create(session_path(n))
    }

    fn close(n: u32) -> PortalCall {
        PortalCall::Close(session_path(n))
    }

    fn bind(n: u32, ids: &[&str]) -> PortalCall {
        let mut ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
        ids.sort();
        PortalCall::Bind(session_path(n), ids)
    }

    struct Harness {
        portal: Arc<FakePortal>,
        backend: Arc<PortalBackend>,
        fired: mpsc::Receiver<HotkeyFiredEvent>,
        restart_notices: mpsc::Receiver<()>,
        session_events: mpsc::Receiver<BackendSessionEvent>,
    }

    impl Harness {
        async fn start() -> Self {
            let portal = FakePortal::new();
            let backend = PortalBackend::new(portal.clone()).await.unwrap();
            let fired = backend.fired_rx().unwrap();
            let restart_notices = backend.restart_rx().unwrap();
            let session_events = backend.session_events_rx().unwrap();
            Self {
                portal,
                backend: Arc::new(backend),
                fired,
                restart_notices,
                session_events,
            }
        }

        async fn register(&self, id: HotkeyId, combo: &str) -> Result<(), HotkeyError> {
            self.backend
                .register(id, &HotkeyCombo::parse(combo).unwrap())
                .await
        }

        fn register_in_background(
            &self,
            id: HotkeyId,
            combo: &'static str,
        ) -> tokio::task::JoinHandle<Result<(), HotkeyError>> {
            let backend = Arc::clone(&self.backend);
            tokio::spawn(async move {
                backend
                    .register(id, &HotkeyCombo::parse(combo).unwrap())
                    .await
            })
        }

        async fn next_fired(&mut self) -> HotkeyFiredEvent {
            tokio::time::timeout(WAIT, self.fired.recv())
                .await
                .unwrap()
                .unwrap()
        }

        async fn next_restart_notice(&mut self) {
            tokio::time::timeout(WAIT, self.restart_notices.recv())
                .await
                .unwrap()
                .unwrap();
        }

        async fn next_session_event(&mut self) -> BackendSessionEvent {
            tokio::time::timeout(WAIT, self.session_events.recv())
                .await
                .unwrap()
                .unwrap()
        }

        async fn lose_session_after_a_restart(&mut self) -> String {
            self.portal.fail_next_creates(SESSION_RECREATE_ATTEMPTS);
            self.portal.restart_daemon();
            match self.next_session_event().await {
                BackendSessionEvent::Lost(reason) => reason,
                BackendSessionEvent::Restored => panic!("expected the session to be lost"),
            }
        }
    }

    mod resubscribe {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn waits_for_delay_when_signals_lost() {
            let (restart_tx, mut restart_rx) = mpsc::channel(1);

            let waited = tokio::time::timeout(
                RESUBSCRIBE_DELAY - Duration::from_millis(1),
                resubscribe_after(ListenerExit::SignalsLost, &restart_tx),
            )
            .await;
            assert!(waited.is_err());
            assert!(restart_rx.try_recv().is_err());

            resubscribe_after(ListenerExit::SignalsLost, &restart_tx).await;
            assert_eq!(restart_rx.try_recv(), Ok(()));
        }

        #[tokio::test(start_paused = true)]
        async fn skipped_when_owner_restarted() {
            let (restart_tx, mut restart_rx) = mpsc::channel(1);

            resubscribe_after(ListenerExit::OwnerRestarted, &restart_tx).await;

            assert!(restart_rx.try_recv().is_err());
        }
    }

    mod bound_triggers {
        use rstest::rstest;

        use super::*;

        #[test]
        fn reads_trigger_description_per_shortcut() {
            let results = bind_response(vec![
                (
                    "Ctrl+F1",
                    HashMap::from([
                        (SHORTCUT_DESCRIPTION, Variant::from("Ctrl+F1")),
                        (SHORTCUT_TRIGGER_DESCRIPTION, Variant::from("Ctrl + F1")),
                    ]),
                ),
                (
                    "Alt+X",
                    HashMap::from([(SHORTCUT_DESCRIPTION, Variant::from("Alt+X"))]),
                ),
            ]);

            let bound = bound_triggers(&results);

            assert_eq!(
                bound,
                HashMap::from([
                    ("Ctrl+F1".to_owned(), "Ctrl + F1".to_owned()),
                    ("Alt+X".to_owned(), String::new()),
                ])
            );
        }

        #[rstest]
        #[case::empty_subset(bind_response(Vec::new()))]
        #[case::missing_key(HashMap::new())]
        fn is_empty(#[case] results: HashMap<String, OwnedVariant>) {
            assert!(bound_triggers(&results).is_empty());
        }
    }

    mod shortcut_properties {
        use super::*;

        #[test]
        fn carry_preferred_trigger() {
            let combo = HotkeyCombo::parse("Ctrl+F1").unwrap();

            let props = shortcut_properties(&combo);

            assert_eq!(
                props.get(SHORTCUT_PREFERRED_TRIGGER),
                Some(&Variant::from("CTRL+F1"))
            );
        }
    }

    mod shortcut_signal {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::activated_press(ACTIVATED_SIGNAL, HotkeyEdge::Press)]
        #[case::deactivated_release(DEACTIVATED_SIGNAL, HotkeyEdge::Release)]
        fn maps_to_edge(#[case] member: &str, #[case] edge: HotkeyEdge) {
            let session = ObjectPath::try_from(SESSION).unwrap();
            let options: HashMap<&str, Variant<'_>> = HashMap::new();
            let msg = message(
                GLOBAL_SHORTCUTS_INTERFACE,
                member,
                &(session, "Ctrl+F1", 123_456_u64, options),
            );

            let parsed = parse_shortcut_signal(&msg, edge).unwrap();

            assert_eq!(
                (parsed.shortcut_id.as_str(), parsed.edge),
                ("Ctrl+F1", edge)
            );
        }

        #[test]
        fn ignores_unexpected_body() {
            let msg = message(GLOBAL_SHORTCUTS_INTERFACE, ACTIVATED_SIGNAL, &("Ctrl+F1",));

            assert!(parse_shortcut_signal(&msg, HotkeyEdge::Press).is_none());
        }
    }

    mod bind {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn rebinds_full_set_on_fresh_session_per_change() {
            let h = Harness::start().await;
            let mark = h.portal.mark();

            h.register(FIRST, CTRL_F1).await.unwrap();
            h.register(SECOND, ALT_F2).await.unwrap();
            h.backend.unregister(FIRST).await.unwrap();
            h.portal.wait_for_calls(mark + 7).await;

            assert_eq!(
                h.portal.calls_since(mark),
                vec![
                    bind(1, &[CTRL_F1]),
                    close(1),
                    create(2),
                    bind(2, &[CTRL_F1, ALT_F2]),
                    close(2),
                    create(3),
                    bind(3, &[ALT_F2]),
                ]
            );
        }

        #[tokio::test(start_paused = true)]
        async fn rejects_combo_left_out_by_desktop() {
            let h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            h.portal.reply_to_next_bind(BindReply::Only(CTRL_F1));

            let left_out = h.register(SECOND, ALT_F2).await;
            h.register(THIRD, SHIFT_F3).await.unwrap();

            assert!(matches!(
                left_out,
                Err(HotkeyError::BindRejected { ref combo, .. }) if combo == ALT_F2
            ));
            assert_eq!(
                h.portal.calls_since(0).last(),
                Some(&bind(3, &[CTRL_F1, SHIFT_F3]))
            );
        }
    }

    mod rejected_bind {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn returns_bind_rejected() {
            let h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            h.portal
                .reply_to_next_bind(BindReply::Reject("dismissed by the user"));

            let outcome = h.register(SECOND, ALT_F2).await;

            assert!(matches!(
                outcome,
                Err(HotkeyError::BindRejected { ref combo, ref reason })
                    if combo == ALT_F2 && reason == "dismissed by the user"
            ));
        }

        #[tokio::test(start_paused = true)]
        async fn rebinds_previous_set() {
            let h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            h.portal
                .reply_to_next_bind(BindReply::Reject("dismissed by the user"));

            h.register(SECOND, ALT_F2).await.unwrap_err();

            assert_eq!(h.portal.calls_since(0).last(), Some(&bind(3, &[CTRL_F1])));
        }
    }

    mod unregister {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn fails_when_rebind_rejected() {
            let h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            h.portal
                .reply_to_next_bind(BindReply::Reject("dismissed by the user"));

            let outcome = h.backend.unregister(FIRST).await;

            assert!(
                matches!(outcome, Err(HotkeyError::Backend(_))),
                "{outcome:?}"
            );
        }

        #[tokio::test(start_paused = true)]
        async fn touches_no_session_when_id_unknown() {
            let h = Harness::start().await;
            let mark = h.portal.mark();

            h.backend.unregister(FIRST).await.unwrap();

            assert_eq!(h.portal.calls_since(mark), Vec::new());
        }
    }

    mod portal_restart {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn recreates_session_rebinding_all() {
            let mut h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            h.register(SECOND, ALT_F2).await.unwrap();
            let mark = h.portal.mark();

            h.portal.restart_daemon();
            h.next_restart_notice().await;
            h.portal.wait_for_calls(mark + 3).await;

            assert_eq!(
                (h.portal.calls_since(mark), h.portal.listener_count()),
                (
                    vec![
                        PortalCall::RegisterAppId,
                        create(3),
                        bind(3, &[CTRL_F1, ALT_F2])
                    ],
                    2
                )
            );
        }

        #[tokio::test(start_paused = true)]
        async fn retries_create_session_with_doubling_backoff() {
            let h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            let mark = h.portal.mark();
            h.portal.fail_next_creates(SESSION_RECREATE_ATTEMPTS - 1);

            h.portal.restart_daemon();
            h.portal.wait_for_calls(mark + 5).await;

            let attempts = h.portal.create_times_since(mark);
            let gaps: Vec<Duration> = attempts.windows(2).map(|w| w[1] - w[0]).collect();
            assert_eq!(
                gaps,
                vec![
                    SESSION_RECREATE_FIRST_BACKOFF,
                    SESSION_RECREATE_FIRST_BACKOFF * 2
                ]
            );
        }

        #[tokio::test(start_paused = true)]
        async fn reports_session_lost_when_attempts_run_out() {
            let mut h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            let mark = h.portal.mark();

            let reason = h.lose_session_after_a_restart().await;

            assert_eq!(
                (
                    reason.contains(CREATE_FAILURE),
                    h.portal.create_times_since(mark).len()
                ),
                (true, SESSION_RECREATE_ATTEMPTS as usize)
            );
        }
    }

    mod lost_session {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn bind_creates_new_session() {
            let mut h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            h.lose_session_after_a_restart().await;
            let mark = h.portal.mark();

            let outcome = h.register(THIRD, SHIFT_F3).await;

            assert!(outcome.is_ok());
            assert_eq!(
                h.portal.calls_since(mark),
                vec![create(2), bind(2, &[CTRL_F1, SHIFT_F3])]
            );
        }

        #[tokio::test(start_paused = true)]
        async fn first_bind_reports_restored_once() {
            let mut h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            h.lose_session_after_a_restart().await;

            h.register(THIRD, SHIFT_F3).await.unwrap();
            let after_first_bind = h.next_session_event().await;
            h.register(FOURTH, CTRL_F4).await.unwrap();

            assert!(matches!(after_first_bind, BackendSessionEvent::Restored));
            assert!(matches!(
                h.session_events.try_recv(),
                Err(mpsc::error::TryRecvError::Empty)
            ));
        }
    }

    mod open_bind_dialog {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn delivers_edge() {
            let mut h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            let mark = h.portal.mark();
            let release = h.portal.hold_next_bind();
            let pending = h.register_in_background(SECOND, ALT_F2);
            h.portal.wait_for_calls(mark + 3).await;

            h.portal
                .emit(&session_path(2), CTRL_F1, HotkeyEdge::Press)
                .await;
            let fired = h.next_fired().await;
            release.send(()).unwrap();
            pending.await.unwrap().unwrap();

            assert_eq!((fired.id, fired.edge), (FIRST, HotkeyEdge::Press));
        }

        #[tokio::test(start_paused = true)]
        async fn defers_restart_until_bind_completes() {
            let mut h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            let mark = h.portal.mark();
            let release = h.portal.hold_next_bind();
            let pending = h.register_in_background(SECOND, ALT_F2);
            h.portal.wait_for_calls(mark + 3).await;

            h.portal.restart_daemon();
            tokio::time::sleep(Duration::from_millis(10)).await;
            let calls_while_open = h.portal.calls_since(mark).len();
            release.send(()).unwrap();
            pending.await.unwrap().unwrap();
            h.next_restart_notice().await;
            h.portal.wait_for_calls(mark + 6).await;

            assert_eq!(
                (calls_while_open, h.portal.calls_since(mark)),
                (
                    3,
                    vec![
                        close(1),
                        create(2),
                        bind(2, &[CTRL_F1, ALT_F2]),
                        PortalCall::RegisterAppId,
                        create(3),
                        bind(3, &[CTRL_F1, ALT_F2]),
                    ]
                )
            );
        }
    }

    mod edge {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn dropped_when_session_is_stale() {
            let mut h = Harness::start().await;
            h.register(FIRST, CTRL_F1).await.unwrap();
            h.register(SECOND, ALT_F2).await.unwrap();

            h.portal
                .emit(&session_path(1), CTRL_F1, HotkeyEdge::Press)
                .await;
            h.portal
                .emit(&session_path(2), ALT_F2, HotkeyEdge::Press)
                .await;
            let first_delivered = h.next_fired().await;

            assert_eq!(first_delivered.id, SECOND);
        }
    }

    mod start {
        use super::*;

        #[tokio::test(start_paused = true)]
        async fn fails_unavailable_when_first_session_fails() {
            let portal = FakePortal::new();
            portal.fail_next_creates(1);

            let failure = PortalBackend::new(portal).await.err();

            assert!(matches!(
                failure,
                Some(HotkeyError::PortalUnavailable { ref reason }) if reason.contains(CREATE_FAILURE)
            ));
        }
    }
}
