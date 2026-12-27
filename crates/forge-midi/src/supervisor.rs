use forge_types::RecoverMutex;
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

pub(crate) const DEVICE_POLL_INTERVAL: Duration = Duration::from_secs(2);
const PORT_EVENT_CAPACITY: usize = 64;

use time::OffsetDateTime;
use tokio::sync::mpsc;

use forge_events::{Event, EventSource};
use forge_platform_core::HealthDelta;

use crate::backend::InputHandle;
use crate::client::MidiClient;
use crate::decode::decode_midi_bytes;
use crate::events::{MidiEvent, MidiPortInfo, PortDirection};
use crate::health::{
    EVENTS_PER_MINUTE_METRIC, INPUT_PORTS_METRIC, LAST_NOTE_ON_METRIC, MidiHealthSnapshot,
    OUTPUT_PORTS_METRIC, events_per_minute, events_per_minute_health_value,
    input_port_health_value, last_note_health_value, output_port_health_value,
};
use crate::monitor::{bus_payload, to_monitor_event};
use crate::vocabulary::event_kinds;
use crate::vocabulary::fields::port as port_fields;

pub(crate) type RawEvent = (u64, Vec<u8>, Arc<str>);

#[derive(Clone, Copy)]
enum EngineState {
    Enabled,
    Disabled,
}

#[derive(Clone, Copy)]
enum PortChange {
    Added,
    Removed,
}

#[derive(Default)]
struct PortState {
    inputs: Vec<MidiPortInfo>,
    outputs: Vec<MidiPortInfo>,
    handles: HashMap<String, Box<dyn InputHandle>>,
}

impl PortState {
    fn publish(&self, client: &MidiClient) {
        client
            .content_state()
            .lock_recover()
            .set_ports(self.inputs.clone(), self.outputs.clone());
    }
}

pub(crate) enum SupervisorCommand {
    Enable,
    Disable,
    Rescan,
    Shutdown,
}

pub(crate) async fn run_supervisor(
    client: Weak<MidiClient>,
    merged_tx: mpsc::Sender<RawEvent>,
    mut merged_rx: mpsc::Receiver<RawEvent>,
    mut control_rx: mpsc::Receiver<SupervisorCommand>,
) {
    let mut ports = PortState::default();

    let Some(first) = client.upgrade() else {
        return;
    };
    do_port_discovery(&first, &merged_tx, &mut ports).await;
    drop(first);

    let start = tokio::time::Instant::now() + DEVICE_POLL_INTERVAL;
    let mut poll = tokio::time::interval_at(start, DEVICE_POLL_INTERVAL);

    loop {
        tokio::select! {
            maybe_raw = merged_rx.recv() => {
                let Some((ts, data, port_name)) = maybe_raw else { break };
                let Some(client) = client.upgrade() else { break };
                handle_raw_event(&client, ts, &data, &port_name);
            }
            maybe_cmd = control_rx.recv() => {
                let Some(cmd) = maybe_cmd else { break };
                let Some(client) = client.upgrade() else { break };
                if handle_supervisor_command(&client, cmd, &merged_tx, &mut ports)
                    .await
                    .is_break()
                {
                    break;
                }
            }
            _ = poll.tick() => {
                let Some(client) = client.upgrade() else { break };
                do_port_discovery(&client, &merged_tx, &mut ports).await;
                decay_events_per_minute(&client);
            }
        }
    }
}

async fn handle_supervisor_command(
    client: &Arc<MidiClient>,
    cmd: SupervisorCommand,
    merged_tx: &mpsc::Sender<RawEvent>,
    ports: &mut PortState,
) -> ControlFlow<()> {
    match cmd {
        SupervisorCommand::Rescan => {
            do_port_discovery(client, merged_tx, ports).await;
        }
        SupervisorCommand::Shutdown => {
            ports.handles.clear();
            return ControlFlow::Break(());
        }
        SupervisorCommand::Disable => {
            ports.handles.clear();
            ports.publish(client);
            client.enabled().store(false, Ordering::Relaxed);
            emit_engine_state_change(client, EngineState::Disabled);
        }
        SupervisorCommand::Enable => {
            client.enabled().store(true, Ordering::Relaxed);
            for port in &ports.inputs {
                if !ports.handles.contains_key(&port.name) {
                    open_input_port(client, merged_tx, &mut ports.handles, port);
                }
            }
            ports.publish(client);
            emit_engine_state_change(client, EngineState::Enabled);
        }
    }
    ControlFlow::Continue(())
}

fn emit_engine_state_change(client: &Arc<MidiClient>, state: EngineState) {
    let (kind, enabled) = match state {
        EngineState::Enabled => (event_kinds::ENGINE_ENABLED, true),
        EngineState::Disabled => (event_kinds::ENGINE_DISABLED, false),
    };
    client
        .publisher()
        .publish(Event::new(EventSource::Midi, kind, serde_json::json!({})));

    let input_count = {
        let snap = client.health_state().lock_recover();
        snap.input_count
    };
    let delta = HealthDelta {
        metric: INPUT_PORTS_METRIC,
        new_value: input_port_health_value(enabled, input_count),
    };
    #[expect(
        clippy::let_underscore_must_use,
        reason = "having no subscribers is a normal state"
    )]
    let _ = client.health_tx().send(delta);
}

fn decay_events_per_minute(client: &Arc<MidiClient>) {
    let delta = {
        let mut snap = client.health_state().lock_recover();
        let before = snap.event_timestamps.len();
        let epm = events_per_minute(&mut snap.event_timestamps);
        (snap.event_timestamps.len() != before).then(|| HealthDelta {
            metric: EVENTS_PER_MINUTE_METRIC,
            new_value: events_per_minute_health_value(epm),
        })
    };
    if let Some(delta) = delta {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "having no subscribers is a normal state"
        )]
        let _ = client.health_tx().send(delta);
    }
}

async fn list_ports(client: &Arc<MidiClient>) -> (Vec<MidiPortInfo>, Vec<MidiPortInfo>) {
    let backend = Arc::clone(client.backend());
    tokio::task::spawn_blocking(move || (backend.list_input_ports(), backend.list_output_ports()))
        .await
        .unwrap_or_default()
}

async fn do_port_discovery(
    client: &Arc<MidiClient>,
    merged_tx: &mpsc::Sender<RawEvent>,
    ports: &mut PortState,
) {
    let (new_inputs, new_outputs) = list_ports(client).await;

    diff_input_ports(
        client,
        merged_tx,
        &ports.inputs,
        &mut ports.handles,
        &new_inputs,
    );
    diff_output_ports(client, &ports.outputs, &new_outputs);

    ports.inputs = new_inputs;
    ports.outputs = new_outputs;
    ports.publish(client);

    let input_count = ports.inputs.len();
    let output_count = ports.outputs.len();

    let deltas = {
        let mut snap = client.health_state().lock_recover();
        build_port_count_deltas(client, &mut snap, input_count, output_count)
    };
    for d in deltas {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "having no subscribers is a normal state"
        )]
        let _ = client.health_tx().send(d);
    }
}

fn diff_input_ports(
    client: &Arc<MidiClient>,
    merged_tx: &mpsc::Sender<RawEvent>,
    old: &[MidiPortInfo],
    handles: &mut HashMap<String, Box<dyn InputHandle>>,
    new: &[MidiPortInfo],
) {
    let old_names: std::collections::HashSet<&str> = old.iter().map(|p| p.name.as_str()).collect();
    let new_names: std::collections::HashSet<&str> = new.iter().map(|p| p.name.as_str()).collect();

    for port in new {
        if client.enabled().load(Ordering::Relaxed) && !handles.contains_key(&port.name) {
            open_input_port(client, merged_tx, handles, port);
        }
        if !old_names.contains(port.name.as_str()) {
            emit_port_event(client, &port.name, PortDirection::Input, PortChange::Added);
        }
    }

    for port in old {
        if !new_names.contains(port.name.as_str()) {
            handles.remove(&port.name);
            emit_port_event(
                client,
                &port.name,
                PortDirection::Input,
                PortChange::Removed,
            );
        }
    }
}

fn diff_output_ports(client: &Arc<MidiClient>, old: &[MidiPortInfo], new: &[MidiPortInfo]) {
    let old_names: std::collections::HashSet<&str> = old.iter().map(|p| p.name.as_str()).collect();
    let new_names: std::collections::HashSet<&str> = new.iter().map(|p| p.name.as_str()).collect();

    for port in new {
        if !old_names.contains(port.name.as_str()) {
            emit_port_event(client, &port.name, PortDirection::Output, PortChange::Added);
        }
    }

    for port in old {
        if !new_names.contains(port.name.as_str()) {
            client.backend().release_output(&port.name);
            emit_port_event(
                client,
                &port.name,
                PortDirection::Output,
                PortChange::Removed,
            );
        }
    }
}

fn open_input_port(
    client: &Arc<MidiClient>,
    merged_tx: &mpsc::Sender<RawEvent>,
    handles: &mut HashMap<String, Box<dyn InputHandle>>,
    port: &MidiPortInfo,
) {
    let (port_tx, mut port_rx) = mpsc::channel::<(u64, Vec<u8>)>(PORT_EVENT_CAPACITY);
    match client.backend().open_input(&port.name, port_tx) {
        Ok(handle) => {
            handles.insert(port.name.clone(), handle);
            let merged = merged_tx.clone();
            let port_name: Arc<str> = Arc::from(port.name.as_str());
            tokio::spawn(async move {
                while let Some((ts, data)) = port_rx.recv().await {
                    if merged
                        .send((ts, data, Arc::clone(&port_name)))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            });
        }
        Err(e) => {
            tracing::warn!(port = %port.name, error = %e, "failed to open MIDI input");
        }
    }
}

fn emit_port_event(
    client: &Arc<MidiClient>,
    name: &str,
    direction: PortDirection,
    change: PortChange,
) {
    let kind = match change {
        PortChange::Added => event_kinds::PORT_ADDED,
        PortChange::Removed => event_kinds::PORT_REMOVED,
    };
    let event = Event::new(
        EventSource::Midi,
        kind,
        serde_json::json!({ (port_fields::PORT_NAME): name, (port_fields::DIRECTION): direction.as_str() }),
    );
    client.publisher().publish(event);
}

fn handle_raw_event(client: &Arc<MidiClient>, _ts: u64, data: &[u8], port_name: &str) {
    match decode_midi_bytes(data) {
        Ok(Some(event)) => emit_midi_event(client, port_name, event),
        Ok(None) => {}
        Err(e) => {
            tracing::debug!(port = %port_name, error = %e, "ignoring malformed MIDI bytes");
        }
    }
}

fn emit_midi_event(client: &Arc<MidiClient>, port_name: &str, event: MidiEvent) {
    let signal = to_monitor_event(&event, port_name);
    client.publisher().publish(Event::new(
        EventSource::Midi,
        signal.kind.event_kind(),
        bus_payload(&signal),
    ));

    #[expect(
        clippy::let_underscore_must_use,
        reason = "having no subscribers is a normal state"
    )]
    let _ = client.monitor_tx().send(signal);

    let now = Instant::now();
    let is_note_on = matches!(event, MidiEvent::NoteOn { .. });

    let deltas: Vec<HealthDelta> = {
        let mut snap = client.health_state().lock_recover();
        snap.event_timestamps.push_back(now);
        if is_note_on {
            snap.last_note_on_at = Some(OffsetDateTime::now_utc());
        }
        build_event_deltas(&mut snap, is_note_on)
    };
    for d in deltas {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "having no subscribers is a normal state"
        )]
        let _ = client.health_tx().send(d);
    }
}

fn build_port_count_deltas(
    client: &Arc<MidiClient>,
    snap: &mut MidiHealthSnapshot,
    input_count: usize,
    output_count: usize,
) -> Vec<HealthDelta> {
    let mut deltas = Vec::new();
    if snap.input_count != input_count {
        snap.input_count = input_count;
        let enabled = client.enabled().load(Ordering::Relaxed);
        deltas.push(HealthDelta {
            metric: INPUT_PORTS_METRIC,
            new_value: input_port_health_value(enabled, input_count),
        });
    }
    if snap.output_count != output_count {
        snap.output_count = output_count;
        deltas.push(HealthDelta {
            metric: OUTPUT_PORTS_METRIC,
            new_value: output_port_health_value(output_count),
        });
    }
    deltas
}

fn build_event_deltas(snap: &mut MidiHealthSnapshot, is_note_on: bool) -> Vec<HealthDelta> {
    let mut deltas = Vec::new();

    if is_note_on && snap.last_note_on_at.is_some() {
        deltas.push(HealthDelta {
            metric: LAST_NOTE_ON_METRIC,
            new_value: last_note_health_value(snap.last_note_on_at),
        });
    }

    let epm = events_per_minute(&mut snap.event_timestamps);
    deltas.push(HealthDelta {
        metric: EVENTS_PER_MINUTE_METRIC,
        new_value: events_per_minute_health_value(epm),
    });

    deltas
}

#[cfg(test)]
mod tests {
    use forge_events::test_support::CapturingPublisher;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use tokio::sync::mpsc;
    use tokio_stream::StreamExt;

    use forge_events::EventPublisher;

    use super::run_supervisor;
    use crate::backend::MidiBackend;
    use crate::client::MidiClient;
    use crate::testing::{MockMidiBackend, input_port, output_port, stopped_client};

    const HANG_GUARD: Duration = Duration::from_secs(30);

    async fn wait_until(what: &str, done: impl Fn() -> bool) {
        let waited = tokio::time::timeout(HANG_GUARD, async {
            while !done() {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(waited.is_ok(), "{what} never happened");
    }

    fn open_ports(backend: &MockMidiBackend) -> usize {
        backend.open_input_count()
    }

    fn launch_client(
        backend: &Arc<MockMidiBackend>,
        publisher: &Arc<CapturingPublisher>,
    ) -> Arc<MidiClient> {
        MidiClient::start(
            Arc::clone(publisher) as Arc<dyn EventPublisher>,
            Arc::clone(backend) as Arc<dyn MidiBackend>,
        )
    }

    async fn start_client(
        backend: Arc<MockMidiBackend>,
        publisher: Arc<CapturingPublisher>,
    ) -> Arc<MidiClient> {
        let client = launch_client(&backend, &publisher);
        let expected = backend.state.lock().unwrap().input_ports.len();
        wait_until("the first discovery", || open_ports(&backend) == expected).await;
        client
    }

    async fn wait_for_port_event(publisher: &CapturingPublisher, kind: &str, port: &str) {
        wait_until(kind, || {
            publisher
                .of_kind(kind)
                .iter()
                .any(|e| e.payload["port_name"] == port)
        })
        .await;
    }

    fn note_on_ports(publisher: &CapturingPublisher) -> Vec<String> {
        publisher
            .of_kind("midi.input.note_on")
            .iter()
            .filter_map(|e| {
                e.payload
                    .get("port_name")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            })
            .collect()
    }

    fn seed_note_timestamp(client: &MidiClient, at: Instant) {
        client
            .health_state()
            .lock()
            .unwrap()
            .event_timestamps
            .push_back(at);
    }

    async fn started(
        inputs: Vec<&str>,
    ) -> (
        Arc<MockMidiBackend>,
        Arc<CapturingPublisher>,
        Arc<MidiClient>,
    ) {
        let backend = Arc::new(MockMidiBackend::new(
            inputs.into_iter().map(input_port).collect(),
            vec![],
        ));
        let publisher = CapturingPublisher::shared();
        let client = start_client(Arc::clone(&backend), Arc::clone(&publisher)).await;
        (backend, publisher, client)
    }

    async fn disable(client: &MidiClient) {
        client.disable_input().await.unwrap();
        wait_until("the disable", || !client.is_enabled()).await;
    }

    mod port_added {
        use super::*;

        #[tokio::test]
        async fn published_with_input_direction_on_poll_tick() {
            let (backend, publisher, _client) = started(vec!["A"]).await;

            backend.set_input_ports(vec![input_port("A"), input_port("B")]);
            wait_for_port_event(&publisher, "midi.port.added", "B").await;

            let added = publisher.of_kind("midi.port.added");
            let b_ev = added
                .iter()
                .find(|e| e.payload["port_name"] == "B")
                .unwrap();
            assert_eq!(b_ev.payload["direction"], "input");
        }

        #[tokio::test]
        async fn published_with_output_direction_on_rescan() {
            let (backend, publisher, client) = started(vec![]).await;

            backend.set_output_ports(vec![output_port("Synth")]);
            client.rescan_ports().await.unwrap();
            wait_for_port_event(&publisher, "midi.port.added", "Synth").await;

            let added = publisher.of_kind("midi.port.added");
            let synth = added
                .iter()
                .find(|e| e.payload["port_name"] == "Synth")
                .unwrap();
            assert_eq!(synth.payload["direction"], "output");
        }

        #[tokio::test]
        async fn published_on_rescan_before_poll_tick() {
            let (backend, publisher, client) = started(vec![]).await;

            backend.set_input_ports(vec![input_port("Late")]);
            client.rescan_ports().await.unwrap();

            wait_for_port_event(&publisher, "midi.port.added", "Late").await;
        }
    }

    mod port_removed {
        use super::*;

        #[tokio::test]
        async fn published_when_port_unplugged() {
            let (backend, publisher, client) = started(vec!["A", "B"]).await;

            backend.set_input_ports(vec![input_port("A")]);
            client.rescan_ports().await.unwrap();

            wait_for_port_event(&publisher, "midi.port.removed", "B").await;
        }
    }

    mod input {
        use super::*;
        use rstest::rstest;
        use serde_json::json;

        fn input_kinds(publisher: &CapturingPublisher) -> Vec<String> {
            publisher
                .kinds()
                .into_iter()
                .filter(|kind| kind.starts_with("midi.input."))
                .collect()
        }

        #[rstest]
        #[case::note_on(
            vec![0x90, 60, 127],
            "midi.input.note_on",
            json!({ "note": 60, "velocity": 127, "channel": 0, "port_name": "Piano" }),
        )]
        #[case::note_off(
            vec![0x80, 48, 64],
            "midi.input.note_off",
            json!({ "note": 48, "velocity": 64, "channel": 0, "port_name": "Piano" }),
        )]
        #[case::control_change(
            vec![0xB1, 7, 100],
            "midi.input.control_change",
            json!({ "controller": 7, "value": 100, "channel": 1, "port_name": "Piano" }),
        )]
        #[tokio::test]
        async fn publishes_decoded_event(
            #[case] bytes: Vec<u8>,
            #[case] kind: &str,
            #[case] payload: serde_json::Value,
        ) {
            let (backend, publisher, _client) = started(vec!["Piano"]).await;

            backend.inject_all(0, bytes).await;
            wait_until(kind, || publisher.has_kind(kind)).await;

            assert_eq!(publisher.find_kind(kind).unwrap().payload, payload);
        }

        #[tokio::test]
        async fn publishes_nothing_for_undecoded_message() {
            const CHANNEL_PRESSURE: [u8; 2] = [0xD0, 64];
            const POLY_AFTERTOUCH: [u8; 3] = [0xA0, 60, 64];
            const TIMING_CLOCK: [u8; 1] = [0xF8];
            const NOTE_ON_MARKER: [u8; 3] = [0x90, 60, 100];
            let (backend, publisher, _client) = started(vec!["Piano"]).await;

            backend.inject_all(0, CHANNEL_PRESSURE.to_vec()).await;
            backend.inject_all(0, POLY_AFTERTOUCH.to_vec()).await;
            backend.inject_all(0, TIMING_CLOCK.to_vec()).await;
            backend.inject_all(0, NOTE_ON_MARKER.to_vec()).await;
            wait_until("the marker note", || {
                publisher.has_kind("midi.input.note_on")
            })
            .await;

            assert_eq!(input_kinds(&publisher), ["midi.input.note_on"]);
        }

        #[tokio::test]
        async fn publishes_note_off_when_note_on_velocity_is_zero() {
            let (backend, publisher, _client) = started(vec!["Piano"]).await;

            backend.inject_all(0, vec![0x90, 60, 0]).await;
            wait_until("note off published", || {
                publisher.has_kind("midi.input.note_off")
            })
            .await;

            assert_eq!(input_kinds(&publisher), ["midi.input.note_off"]);
        }
    }

    mod disabled {
        use super::*;

        #[tokio::test]
        async fn leaves_discovered_port_unsubscribed() {
            let (backend, publisher, client) = started(vec!["A"]).await;
            disable(&client).await;

            backend.set_input_ports(vec![input_port("A"), input_port("B")]);
            client.rescan_ports().await.unwrap();
            wait_for_port_event(&publisher, "midi.port.added", "B").await;

            assert_eq!(open_ports(&backend), 0);
        }
    }

    mod enable {
        use super::*;

        #[tokio::test]
        async fn subscribes_ports_discovered_while_disabled() {
            let (backend, publisher, client) = started(vec!["A"]).await;
            disable(&client).await;
            backend.set_input_ports(vec![input_port("A"), input_port("B")]);
            client.rescan_ports().await.unwrap();
            wait_for_port_event(&publisher, "midi.port.added", "B").await;

            client.enable_input().await.unwrap();
            wait_until("both ports opening", || open_ports(&backend) == 2).await;
            backend.inject_all(0, vec![0x90, 60, 100]).await;

            wait_until("a note from the new port", || {
                note_on_ports(&publisher).contains(&"B".to_owned())
            })
            .await;
        }

        #[tokio::test]
        async fn reopens_nothing_when_already_enabled() {
            let (backend, _publisher, client) = started(vec!["A"]).await;

            client.enable_input().await.unwrap();
            client.disable_input().await.unwrap();
            wait_until("the disable after the enable is handled", || {
                open_ports(&backend) == 0
            })
            .await;

            assert_eq!(backend.state.lock().unwrap().next_token, 1);
        }
    }

    mod disable {
        use super::*;

        #[tokio::test]
        async fn closes_established_subscription() {
            let (backend, publisher, client) = started(vec!["A"]).await;
            backend.inject_all(0, vec![0x90, 60, 100]).await;
            wait_until("port A delivers", || note_on_ports(&publisher).len() == 1).await;

            client.disable_input().await.unwrap();

            wait_until("disable closes the subscription opened before it", || {
                open_ports(&backend) == 0
            })
            .await;
        }

        #[tokio::test]
        async fn pushes_disabled_input_port_delta() {
            use forge_platform_core::{BuiltinHealth, HealthValue};

            let (_backend, _publisher, client) = started(vec!["A"]).await;
            let health: &dyn BuiltinHealth = &*client;
            let mut stream = health.stream();

            client.disable_input().await.unwrap();

            let delta = stream.next().await.unwrap();
            assert!(
                delta.metric == crate::health::INPUT_PORTS_METRIC
                    && matches!(
                        &delta.new_value,
                        HealthValue::Text { secondary, .. }
                            if *secondary == Some(crate::vocabulary::messages::health_disabled().into())
                    ),
                "{delta:?}"
            );
        }
    }

    mod engine_switch {
        use super::*;

        #[tokio::test]
        async fn disable_publishes_only_engine_disabled() {
            let (_backend, publisher, client) = started(vec!["A"]).await;

            client.disable_input().await.unwrap();
            wait_until("the disable is published", || {
                publisher.has_kind("midi.engine.disabled")
            })
            .await;

            assert!(!publisher.has_kind("midi.engine.enabled"));
        }

        #[tokio::test]
        async fn enable_publishes_engine_enabled() {
            let (_backend, publisher, client) = started(vec!["A"]).await;
            disable(&client).await;

            client.enable_input().await.unwrap();

            wait_until("the enable is published", || {
                publisher.has_kind("midi.engine.enabled")
            })
            .await;
        }
    }

    mod open_failure {
        use super::*;

        #[tokio::test]
        async fn retries_on_next_discovery() {
            let backend = Arc::new(MockMidiBackend::new(vec![input_port("A")], vec![]));
            backend
                .state
                .lock()
                .unwrap()
                .refused_opens
                .insert("A".to_owned());
            let publisher = CapturingPublisher::shared();
            let client = launch_client(&backend, &publisher);
            wait_for_port_event(&publisher, "midi.port.added", "A").await;
            assert_eq!(open_ports(&backend), 0);

            backend.state.lock().unwrap().refused_opens.clear();
            client.rescan_ports().await.unwrap();

            wait_until("the retried open", || open_ports(&backend) == 1).await;
        }
    }

    mod events_per_minute {
        use super::*;
        use forge_platform_core::{BuiltinHealth, HealthDelta, HealthText, HealthValue};

        #[tokio::test]
        async fn pushes_lower_count_when_note_ages_out() {
            let client = stopped_client().await;
            let Some(stale) = Instant::now().checked_sub(Duration::from_secs(120)) else {
                return;
            };
            seed_note_timestamp(&client, stale);
            seed_note_timestamp(&client, Instant::now());
            let health: &dyn BuiltinHealth = &*client;
            let mut stream = health.stream();

            super::super::decay_events_per_minute(&client);

            let delta = stream.next().await.unwrap();
            assert!(
                delta.metric == crate::health::EVENTS_PER_MINUTE_METRIC
                    && matches!(
                        delta.new_value,
                        HealthValue::Text {
                            primary: HealthText::Count(1),
                            ..
                        }
                    ),
                "{delta:?}"
            );
        }

        #[tokio::test]
        async fn pushes_nothing_when_no_note_ages_out() {
            let client = stopped_client().await;
            seed_note_timestamp(&client, Instant::now());
            let health: &dyn BuiltinHealth = &*client;
            let mut stream = health.stream();

            super::super::decay_events_per_minute(&client);
            client
                .health_tx()
                .send(HealthDelta {
                    metric: crate::health::INPUT_PORTS_METRIC,
                    new_value: crate::health::input_port_health_value(true, 0),
                })
                .unwrap();

            let first = stream.next().await.unwrap();
            assert_eq!(first.metric, crate::health::INPUT_PORTS_METRIC);
        }
    }

    mod health_deltas {
        use super::*;
        use forge_platform_core::BuiltinHealth;

        #[tokio::test]
        async fn target_declared_metrics() {
            let client = stopped_client().await;
            let declared: Vec<_> = client
                .metrics()
                .into_iter()
                .map(|metric| metric.id)
                .collect();
            let mut snap = crate::health::MidiHealthSnapshot {
                last_note_on_at: Some(time::OffsetDateTime::UNIX_EPOCH),
                ..Default::default()
            };

            let mut deltas = super::super::build_port_count_deltas(&client, &mut snap, 2, 1);
            deltas.extend(super::super::build_event_deltas(&mut snap, true));

            let undeclared: Vec<_> = deltas
                .iter()
                .map(|delta| delta.metric.clone())
                .filter(|metric| !declared.contains(metric))
                .collect();
            assert!(undeclared.is_empty(), "{undeclared:?}");
        }
    }

    mod monitor_stream {
        use super::*;

        #[tokio::test]
        async fn receives_decoded_input() {
            let (backend, _publisher, client) = started(vec!["Pad"]).await;
            let mut monitor = client.monitor_stream();

            backend.inject_all(0, vec![0xB2, 7, 100]).await;

            let event = monitor.next().await.unwrap();
            assert_eq!(
                (event.kind, event.port_name.as_str()),
                (crate::MidiSignalKind::ControlChange, "Pad")
            );
        }
    }

    mod output_removed {
        use super::*;

        #[tokio::test]
        async fn releases_only_its_connection() {
            let backend = Arc::new(MockMidiBackend::new(
                vec![],
                vec![output_port("Synth"), output_port("Drums")],
            ));
            let publisher = CapturingPublisher::shared();
            let client = start_client(Arc::clone(&backend), Arc::clone(&publisher)).await;
            wait_for_port_event(&publisher, "midi.port.added", "Synth").await;

            backend.set_output_ports(vec![output_port("Drums")]);
            client.rescan_ports().await.unwrap();
            wait_for_port_event(&publisher, "midi.port.removed", "Synth").await;

            assert_eq!(backend.released_outputs(), ["Synth"]);
        }
    }

    mod teardown {
        use super::*;

        #[tokio::test]
        async fn client_drop_closes_open_ports() {
            let (backend, _publisher, client) = started(vec!["A"]).await;
            assert_eq!(open_ports(&backend), 1);

            drop(client);

            wait_until("the supervisor releasing its ports", || {
                open_ports(&backend) == 0
            })
            .await;
        }

        #[tokio::test]
        async fn shutdown_releases_every_port_with_engine_task() {
            let (backend, _publisher, client) = started(vec!["A", "B"]).await;
            let open_ports = || open_ports(&backend);
            assert_eq!(open_ports(), 2);

            client.shutdown().await.unwrap();

            let stopped = tokio::time::timeout(HANG_GUARD, async {
                while open_ports() > 0 || Arc::strong_count(&client) > 1 {
                    tokio::task::yield_now().await;
                }
            })
            .await;
            assert!(
                stopped.is_ok(),
                "{} port(s) open, {} extra client holder(s) after shutdown",
                open_ports(),
                Arc::strong_count(&client) - 1
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn closed_control_channel_ends_supervisor() {
            let client = stopped_client().await;
            let (merged_tx, merged_rx) = mpsc::channel(8);
            let (control_tx, control_rx) = mpsc::channel(8);
            let task = tokio::spawn(run_supervisor(
                Arc::downgrade(&client),
                merged_tx,
                merged_rx,
                control_rx,
            ));

            drop(control_tx);

            assert!(tokio::time::timeout(HANG_GUARD, task).await.is_ok());
        }
    }
}
