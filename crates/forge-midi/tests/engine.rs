use std::sync::Arc;
use std::time::Duration;

use forge_events::test_support::CapturingPublisher;
use forge_midi::MidiClient;
use forge_midi::testing::{MockMidiBackend, input_port};

const HANG_GUARD: Duration = Duration::from_secs(30);
const PIANO: &str = "Piano";

async fn wait_until(what: &str, done: impl Fn() -> bool) {
    let waited = tokio::time::timeout(HANG_GUARD, async {
        while !done() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(waited.is_ok(), "{what} never happened");
}

mod rescan {
    use super::*;

    #[tokio::test]
    async fn opens_port_plugged_in_after_start() {
        let backend = Arc::new(MockMidiBackend::new(vec![input_port(PIANO)], vec![]));
        let publisher = CapturingPublisher::shared();
        let client = MidiClient::start(Arc::clone(&publisher) as _, Arc::clone(&backend) as _);
        wait_until("the input port opening", || backend.open_input_count() == 1).await;

        backend.set_input_ports(vec![input_port(PIANO), input_port("Pad")]);
        client.rescan_ports().await.unwrap();
        wait_until("the new port opening", || backend.open_input_count() == 2).await;

        backend.inject_all(0, vec![0x90, 48, 90]).await;
        wait_until("both open ports reaching the bus", || {
            publisher.of_kind("midi.input.note_on").len() == 2
        })
        .await;
    }
}
