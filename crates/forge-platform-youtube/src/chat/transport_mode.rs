use tokio::sync::watch;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChatTransportMode {
    Streaming,
    Polling,
}

#[derive(Clone)]
pub(crate) struct TransportModeSink(watch::Sender<ChatTransportMode>);

impl TransportModeSink {
    pub(crate) fn new(sender: watch::Sender<ChatTransportMode>) -> Self {
        Self(sender)
    }

    pub(crate) fn publish(&self, mode: ChatTransportMode) {
        self.0.send_if_modified(|current| {
            let changed = *current != mode;
            *current = mode;
            if changed {
                match mode {
                    ChatTransportMode::Streaming => {
                        tracing::info!("youtube chat transport: streamed");
                    }
                    ChatTransportMode::Polling => {
                        tracing::info!("youtube chat transport: polling fallback");
                    }
                }
            }
            changed
        });
    }
}

#[cfg(test)]
mod tests {

    use rstest::rstest;

    use super::*;
    use ChatTransportMode::{Polling, Streaming};

    mod publish {
        use super::*;

        #[rstest]
        #[case::streaming_same(Streaming, Streaming, false)]
        #[case::polling_same(Polling, Polling, false)]
        #[case::streaming_to_polling(Streaming, Polling, true)]
        #[case::polling_to_streaming(Polling, Streaming, true)]
        fn wakes_receivers_only_on_change(
            #[case] current: ChatTransportMode,
            #[case] published: ChatTransportMode,
            #[case] wakes: bool,
        ) {
            let (tx, rx) = watch::channel(current);
            let sink = TransportModeSink::new(tx);

            sink.publish(published);

            assert_eq!(
                (rx.has_changed().unwrap(), *rx.borrow()),
                (wakes, published)
            );
        }
        fn logged_messages(
            current: ChatTransportMode,
            published: ChatTransportMode,
        ) -> Vec<String> {
            let (tx, _rx) = watch::channel(current);
            let sink = TransportModeSink::new(tx);

            let ((), lines) =
                forge_test_support::log_capture::capture(tracing::Level::INFO, || {
                    sink.publish(published);
                });

            forge_test_support::log_capture::forge_lines(&lines)
                .into_iter()
                .map(|line| line.message().to_owned())
                .collect()
        }

        #[rstest]
        #[case::to_streamed(Polling, Streaming, "youtube chat transport: streamed")]
        #[case::to_polling(Streaming, Polling, "youtube chat transport: polling fallback")]
        fn logs_new_transport_on_change(
            #[case] current: ChatTransportMode,
            #[case] published: ChatTransportMode,
            #[case] expected: &str,
        ) {
            assert_eq!(
                logged_messages(current, published),
                vec![expected.to_owned()]
            );
        }

        #[rstest]
        #[case::streaming(Streaming)]
        #[case::polling(Polling)]
        fn logs_nothing_on_repeat(#[case] mode: ChatTransportMode) {
            assert!(logged_messages(mode, mode).is_empty());
        }
    }
}
