use forge_net::DedupSet;

const WINDOW: usize = 512;

pub(super) struct MessageIdWindow(DedupSet);

impl Default for MessageIdWindow {
    fn default() -> Self {
        Self(DedupSet::bounded(WINDOW))
    }
}

impl MessageIdWindow {
    pub(super) fn is_duplicate(&mut self, message_id: &str) -> bool {
        !message_id.is_empty() && !self.0.try_insert(message_id)
    }
}

#[cfg(test)]
mod tests {
    mod is_duplicate {
        use super::super::{MessageIdWindow, WINDOW};

        fn window_filled_to_capacity() -> MessageIdWindow {
            let mut window = MessageIdWindow::default();
            for n in 0..WINDOW {
                window.is_duplicate(&format!("msg-{n}"));
            }
            window
        }

        #[test]
        fn returns_false_on_first_sighting() {
            let mut window = MessageIdWindow::default();

            assert!(!window.is_duplicate("msg-1"));
        }

        #[test]
        fn returns_true_on_resend_of_seen_id() {
            let mut window = MessageIdWindow::default();
            window.is_duplicate("msg-1");

            assert!(window.is_duplicate("msg-1"));
        }

        #[test]
        fn returns_false_for_repeated_empty_id() {
            let mut window = MessageIdWindow::default();
            window.is_duplicate("");

            assert!(!window.is_duplicate(""));
        }

        #[test]
        fn remembers_oldest_id_when_filled_to_capacity() {
            let mut window = window_filled_to_capacity();

            assert!(window.is_duplicate("msg-0"));
        }

        #[test]
        fn forgets_oldest_id_one_past_capacity() {
            let mut window = window_filled_to_capacity();
            window.is_duplicate(&format!("msg-{WINDOW}"));

            assert!(!window.is_duplicate("msg-0"));
        }
    }
}
