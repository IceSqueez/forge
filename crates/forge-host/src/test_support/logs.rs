use std::io;
use std::sync::{Arc, Mutex};

use forge_types::RecoverMutex;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt as _;

#[derive(Clone, Default)]
struct Console(Arc<Mutex<Vec<u8>>>);

impl io::Write for Console {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock_recover().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Console {
    type Writer = Console;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

pub fn console_line(emit: impl FnOnce()) -> String {
    let console = Console::default();
    let subscriber = tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .with_target(false)
            .with_ansi(false)
            .with_writer(console.clone()),
    );
    tracing::subscriber::with_default(subscriber, emit);
    let written = console.0.lock_recover().clone();
    String::from_utf8_lossy(&written).trim_end().to_owned()
}

pub fn signal_fields(line: &str) -> &str {
    line.find(" signal=").map_or("", |start| &line[start + 1..])
}
