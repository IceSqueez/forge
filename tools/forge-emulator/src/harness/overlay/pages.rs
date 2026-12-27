use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::endpoint::PageEndpoint;
use super::page::OverlayPage;
use crate::EmulatorError;
use crate::fixture::SeedReport;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OverlayIndex {
    by_display_name: HashMap<String, String>,
}

impl OverlayIndex {
    pub fn from_seed(seed: &SeedReport) -> Self {
        Self {
            by_display_name: seed
                .overlays
                .iter()
                .map(|overlay| (overlay.display_name.clone(), overlay.id.clone()))
                .collect(),
        }
    }

    pub fn resolve(&self, display_name: &str) -> Option<&str> {
        self.by_display_name.get(display_name).map(String::as_str)
    }
}

pub struct OverlayPages {
    endpoint: PageEndpoint,
    index: OverlayIndex,
    open: Mutex<HashMap<String, Arc<OverlayPage>>>,
}

#[derive(Debug, Clone, Default)]
pub struct OverlayMarks(HashMap<String, usize>);

impl OverlayMarks {
    pub fn of(&self, display_name: &str) -> usize {
        self.0.get(display_name).copied().unwrap_or(0)
    }

    pub fn reopened(&mut self, display_name: &str) {
        self.0.remove(display_name);
    }
}

impl OverlayPages {
    pub fn for_seed(seed: &SeedReport) -> Result<Self, EmulatorError> {
        Ok(Self {
            endpoint: PageEndpoint::loopback(seed.server.port, &seed.server.overlay_token)?,
            index: OverlayIndex::from_seed(seed),
            open: Mutex::new(HashMap::new()),
        })
    }

    pub async fn open_page(
        &self,
        display_name: &str,
        timeout: Duration,
    ) -> Result<String, EmulatorError> {
        let identity = self
            .index
            .resolve(display_name)
            .ok_or_else(|| EmulatorError::OverlayNotSeeded {
                overlay: display_name.to_owned(),
            })?
            .to_owned();
        let page = OverlayPage::open(&self.endpoint, &identity, timeout).await?;
        self.lock().insert(display_name.to_owned(), Arc::new(page));
        Ok(identity)
    }

    pub fn page(&self, display_name: &str) -> Option<Arc<OverlayPage>> {
        self.lock().get(display_name).map(Arc::clone)
    }

    pub fn marks(&self) -> OverlayMarks {
        OverlayMarks(
            self.lock()
                .iter()
                .map(|(name, page)| (name.clone(), page.len()))
                .collect(),
        )
    }

    pub fn close(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Arc<OverlayPage>>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::{SeedReport, SeededOverlay, SeededServer};
    use forge_overlay::kinds::alert;
    use rstest::rstest;

    fn seed(overlays: Vec<SeededOverlay>) -> SeedReport {
        SeedReport {
            data_dir: std::path::PathBuf::from("/nonexistent"),
            server: SeededServer {
                port: 41234,
                bearer_token: "bearer".to_owned(),
                overlay_token: "fgo_overlay".to_owned(),
            },
            twitch: None,
            overlays,
            chat_commands: Vec::new(),
            event_triggers: Vec::new(),
        }
    }

    fn overlay(display_name: &str, id: &str) -> SeededOverlay {
        SeededOverlay {
            id: id.to_owned(),
            display_name: display_name.to_owned(),
            kind_id: alert::KIND_ID.to_owned(),
            credential: "credential".to_owned(),
        }
    }

    fn index() -> OverlayIndex {
        OverlayIndex::from_seed(&seed(vec![
            overlay("Alert Box", "alert-box"),
            overlay("Sub Goal", "sub-goal-2"),
        ]))
    }

    mod resolve {
        use super::*;

        #[test]
        fn returns_minted_identity_for_display_name() {
            assert_eq!(index().resolve("Sub Goal"), Some("sub-goal-2"));
        }

        #[rstest]
        #[case::minted_identity("sub-goal-2")]
        #[case::unseeded_name("Missing")]
        fn returns_none_for(#[case] name: &str) {
            assert_eq!(index().resolve(name), None);
        }
    }

    mod open {
        use super::*;

        #[tokio::test]
        async fn refuses_overlay_absent_from_seed() {
            let pages = OverlayPages::for_seed(&seed(Vec::new())).expect("a non-zero server port");

            let refusal = pages.open_page("Alert Box", Duration::from_millis(1)).await;

            assert!(
                matches!(&refusal, Err(EmulatorError::OverlayNotSeeded { overlay }) if overlay == "Alert Box"),
                "got {refusal:?}"
            );
        }
    }

    mod mark {
        use super::*;

        fn unopened_pages() -> OverlayPages {
            OverlayPages::for_seed(&seed(vec![overlay("Alert Box", "alert-box")]))
                .expect("a non-zero server port")
        }

        #[test]
        fn is_zero_without_open_page() {
            assert_eq!(unopened_pages().marks().of("Alert Box"), 0);
        }

        #[test]
        fn has_no_page_before_open() {
            assert!(unopened_pages().page("Alert Box").is_none());
        }

        #[test]
        fn restarts_at_first_frame_after_reopen() {
            let mut marks = OverlayMarks(HashMap::from([
                ("Last Donation".to_owned(), 3),
                ("Alert Box".to_owned(), 5),
            ]));

            marks.reopened("Last Donation");

            assert_eq!((marks.of("Last Donation"), marks.of("Alert Box")), (0, 5));
        }
    }
}
