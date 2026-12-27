#![expect(clippy::unwrap_used, reason = "test fixtures")]
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_overlay::{ChatAvatarSlot, RowAvatar};
use forge_overlay_delivery::{
    ChatAvatars, KNOWN_AVATARS_CAPACITY, KnownAvatar, WAITING_AVATARS_CAPACITY,
};
use forge_platform_core::{AvatarLookup, ViewerAvatarSource};
use forge_types::PlatformId;
use rstest::rstest;
use tokio::sync::Notify;

const IMAGE_BASE: &str = "https://static-cdn.jtvnw.net/jtv_user_pictures/";

#[derive(Clone, Copy)]
enum Answer {
    Images,
    Unavailable,
    Hangs,
}

struct FakeSource {
    limit: usize,
    answer: Answer,
    images: HashMap<String, String>,
    remembering: AtomicBool,
    asked: Mutex<Vec<Vec<String>>>,
    gate: Option<Arc<Notify>>,
    entered: Arc<Notify>,
}

impl FakeSource {
    fn new(limit: usize, answer: Answer) -> Self {
        Self {
            limit,
            answer,
            images: HashMap::new(),
            remembering: AtomicBool::new(false),
            asked: Mutex::new(Vec::new()),
            gate: None,
            entered: Arc::new(Notify::new()),
        }
    }

    fn with_image(mut self, user_id: &str, url: &str) -> Self {
        self.images.insert(user_id.to_owned(), url.to_owned());
        self
    }

    fn remembering(self) -> Self {
        self.remembering.store(true, Ordering::SeqCst);
        self
    }

    fn gated(mut self, gate: Arc<Notify>) -> Self {
        self.gate = Some(gate);
        self
    }

    fn asked(&self) -> Vec<Vec<String>> {
        self.asked.lock().unwrap().clone()
    }
}

#[async_trait]
impl ViewerAvatarSource for FakeSource {
    fn remembered(&self, viewer_id: &str) -> Option<String> {
        self.remembering
            .load(Ordering::SeqCst)
            .then(|| image_of(viewer_id))
    }

    fn forget_remembered(&self) {
        self.remembering.store(false, Ordering::SeqCst);
    }

    fn batch_limit(&self) -> usize {
        self.limit
    }

    async fn avatars(&self, viewer_ids: &[String]) -> AvatarLookup {
        self.asked.lock().unwrap().push(viewer_ids.to_vec());
        self.entered.notify_one();
        if let Some(gate) = &self.gate {
            gate.notified().await;
        }
        match self.answer {
            Answer::Images => AvatarLookup::Answered(
                viewer_ids
                    .iter()
                    .filter_map(|id| Some((id.clone(), self.images.get(id)?.clone())))
                    .collect(),
            ),
            Answer::Unavailable => AvatarLookup::Unavailable,
            Answer::Hangs => std::future::pending().await,
        }
    }
}

fn image_of(user_id: &str) -> String {
    format!("{IMAGE_BASE}{user_id}.png")
}

fn twitch(user_id: &str) -> ChatAvatarSlot {
    ChatAvatarSlot {
        platform: PlatformId::Twitch,
        user_id: user_id.to_owned(),
    }
}

fn kick(user_id: &str) -> ChatAvatarSlot {
    ChatAvatarSlot {
        platform: PlatformId::Kick,
        user_id: user_id.to_owned(),
    }
}

fn with_twitch(source: FakeSource) -> (ChatAvatars, Arc<FakeSource>) {
    let source = Arc::new(source);
    let avatars = ChatAvatars::default();
    avatars.register(
        PlatformId::Twitch,
        Arc::clone(&source) as Arc<dyn ViewerAvatarSource>,
    );
    (avatars, source)
}

async fn drain(avatars: &ChatAvatars, platform: PlatformId) -> Vec<Vec<RowAvatar>> {
    let mut batches = Vec::new();
    while let Some(fills) = avatars.resolve_batch(platform).await {
        batches.push(fills);
    }
    batches
}

fn remember_viewers(avatars: &ChatAvatars, count: usize) {
    for index in 0..count {
        assert!(matches!(
            avatars.known(&twitch(&index.to_string())),
            KnownAvatar::Image(_)
        ));
    }
}

fn with_twitch_and_kick(twitch_source: FakeSource, kick_source: FakeSource) -> ChatAvatars {
    let (avatars, _) = with_twitch(twitch_source);
    avatars.register(PlatformId::Kick, Arc::new(kick_source));
    avatars
}

fn answering(image: Option<&str>) -> FakeSource {
    let source = FakeSource::new(100, Answer::Images);
    match image {
        Some(url) => source.with_image("42", url),
        None => source,
    }
}

async fn paused_twitch() -> (ChatAvatars, Arc<FakeSource>) {
    let (avatars, source) = with_twitch(FakeSource::new(100, Answer::Unavailable));
    avatars.ask(twitch("42"));
    drain(&avatars, PlatformId::Twitch).await;
    (avatars, source)
}

mod ask {
    use super::*;

    #[tokio::test]
    async fn only_first_ask_while_nothing_drains_starts_drain() {
        let (avatars, _) = with_twitch(FakeSource::new(100, Answer::Images));

        let first = avatars.ask(twitch("1"));
        let second = avatars.ask(twitch("2"));
        drain(&avatars, PlatformId::Twitch).await;
        let after_drain = avatars.ask(twitch("3"));

        assert_eq!((first, second, after_drain), (true, false, true));
    }

    #[tokio::test]
    async fn same_waiting_viewer_is_looked_up_once() {
        let (avatars, source) = with_twitch(FakeSource::new(100, Answer::Images));

        avatars.ask(twitch("42"));
        avatars.ask(twitch("42"));
        drain(&avatars, PlatformId::Twitch).await;

        assert_eq!(source.asked(), vec![vec!["42".to_owned()]]);
    }

    #[tokio::test]
    async fn viewer_with_lookup_in_flight_is_not_queued_again() {
        let gate = Arc::new(Notify::new());
        let (avatars, source) =
            with_twitch(FakeSource::new(100, Answer::Images).gated(Arc::clone(&gate)));
        avatars.ask(twitch("42"));
        let in_flight = {
            let avatars = avatars.clone();
            tokio::spawn(async move { avatars.resolve_batch(PlatformId::Twitch).await })
        };
        source.entered.notified().await;

        avatars.ask(twitch("42"));
        gate.notify_one();
        in_flight.await.unwrap();

        assert_eq!(avatars.resolve_batch(PlatformId::Twitch).await, None);
        assert_eq!(source.asked().len(), 1);
    }

    #[tokio::test]
    async fn drops_viewer_past_queue_capacity() {
        let (avatars, source) = with_twitch(FakeSource::new(usize::MAX, Answer::Images));
        let past_cap = format!("{WAITING_AVATARS_CAPACITY:05}");

        for index in 0..WAITING_AVATARS_CAPACITY {
            avatars.ask(twitch(&format!("{index:05}")));
        }
        avatars.ask(twitch(&past_cap));
        drain(&avatars, PlatformId::Twitch).await;

        let asked = source.asked().concat();
        assert_eq!(asked.len(), WAITING_AVATARS_CAPACITY);
        assert!(!asked.contains(&past_cap));
    }

    #[tokio::test]
    async fn full_queue_on_one_platform_accepts_another_platform() {
        let (avatars, _) = with_twitch(FakeSource::new(usize::MAX, Answer::Images));
        for index in 0..=WAITING_AVATARS_CAPACITY {
            avatars.ask(twitch(&index.to_string()));
        }

        assert!(
            avatars.ask(kick("7")),
            "a full Twitch queue refused a Kick viewer"
        );
    }
}

mod resolve_batch {
    use super::*;

    #[tokio::test]
    async fn fills_answered_image() {
        let url = image_of("42");
        let (avatars, _) = with_twitch(answering(Some(&url)));
        avatars.ask(twitch("42"));

        let fills = avatars.resolve_batch(PlatformId::Twitch).await;

        assert_eq!(
            fills,
            Some(vec![RowAvatar {
                slot: twitch("42"),
                url,
            }])
        );
    }

    #[tokio::test]
    async fn remembers_answered_image() {
        let url = image_of("42");
        let (avatars, _) = with_twitch(answering(Some(&url)));
        avatars.ask(twitch("42"));

        avatars.resolve_batch(PlatformId::Twitch).await;

        assert_eq!(avatars.known(&twitch("42")), KnownAvatar::Image(url));
    }

    #[tokio::test]
    async fn asks_no_more_viewers_than_source_batch_limit() {
        let (avatars, source) = with_twitch(FakeSource::new(2, Answer::Images));
        for user_id in ["1", "2", "3", "4", "5"] {
            avatars.ask(twitch(user_id));
        }

        drain(&avatars, PlatformId::Twitch).await;

        let sizes: Vec<usize> = source.asked().iter().map(Vec::len).collect();
        assert_eq!(sizes, vec![2, 2, 1]);
    }

    #[rstest]
    #[case::no_image(None)]
    #[case::off_host_image(Some("http://evil.example/x.png"))]
    #[tokio::test]
    async fn fills_nothing_for_unusable_image(#[case] image: Option<&str>) {
        let (avatars, _) = with_twitch(answering(image));
        avatars.ask(twitch("42"));

        let fills = avatars.resolve_batch(PlatformId::Twitch).await;

        assert_eq!(fills, Some(Vec::new()));
    }

    #[rstest]
    #[case::no_image(None)]
    #[case::off_host_image(Some("http://evil.example/x.png"))]
    #[tokio::test]
    async fn remembers_no_image_for_unusable_image(#[case] image: Option<&str>) {
        let (avatars, _) = with_twitch(answering(image));
        avatars.ask(twitch("42"));

        avatars.resolve_batch(PlatformId::Twitch).await;

        assert_eq!(avatars.known(&twitch("42")), KnownAvatar::NoImage);
    }

    #[tokio::test]
    async fn unavailable_answer_is_not_remembered() {
        let (avatars, _) = with_twitch(FakeSource::new(100, Answer::Unavailable));
        avatars.ask(twitch("42"));

        avatars.resolve_batch(PlatformId::Twitch).await;

        assert_eq!(avatars.known(&twitch("42")), KnownAvatar::Unknown);
    }

    #[tokio::test]
    async fn ends_when_platform_has_no_source() {
        let avatars = ChatAvatars::default();
        avatars.ask(twitch("42"));

        assert_eq!(avatars.resolve_batch(PlatformId::Twitch).await, None);
    }

    #[tokio::test]
    async fn forgets_queue_when_platform_has_no_source() {
        let avatars = ChatAvatars::default();
        avatars.ask(twitch("42"));

        avatars.resolve_batch(PlatformId::Twitch).await;

        assert!(avatars.ask(twitch("42")));
    }
}

mod pause {
    use super::*;

    #[tokio::test]
    async fn unavailable_answer_refuses_new_ask() {
        let (avatars, _) = paused_twitch().await;

        assert!(!avatars.ask(twitch("43")));
    }

    #[tokio::test]
    async fn unavailable_answer_queues_no_new_viewer() {
        let (avatars, source) = paused_twitch().await;
        avatars.ask(twitch("43"));

        let later = avatars.resolve_batch(PlatformId::Twitch).await;

        assert_eq!(later, None, "a paused platform still queued a viewer");
        assert_eq!(source.asked().len(), 1);
    }

    #[tokio::test]
    async fn unavailable_platform_leaves_another_platform_unpaused() {
        let (avatars, _) = paused_twitch().await;

        assert!(avatars.ask(kick("7")));
    }

    #[tokio::test]
    async fn unavailable_answer_drops_viewers_still_waiting() {
        let (avatars, source) = with_twitch(FakeSource::new(1, Answer::Unavailable));
        for user_id in ["1", "2", "3"] {
            avatars.ask(twitch(user_id));
        }

        let batches = drain(&avatars, PlatformId::Twitch).await;

        assert_eq!(batches.len(), 1, "lookups went on after the source refused");
        assert_eq!(source.asked().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn lookups_resume_once_pause_ends() {
        let (avatars, _) = paused_twitch().await;

        tokio::time::advance(std::time::Duration::from_secs(29)).await;
        let during = avatars.ask(twitch("43"));
        tokio::time::advance(std::time::Duration::from_secs(2)).await;
        let after = avatars.ask(twitch("43"));

        assert_eq!((during, after), (false, true));
    }

    mod hung_source {
        use super::*;

        async fn hung_batch() -> (ChatAvatars, Option<Vec<RowAvatar>>) {
            let (avatars, _) = with_twitch(FakeSource::new(100, Answer::Hangs));
            avatars.ask(twitch("42"));
            let fills = avatars.resolve_batch(PlatformId::Twitch).await;
            (avatars, fills)
        }

        #[tokio::test(start_paused = true)]
        async fn ends_batch_with_no_fills() {
            let (_, fills) = hung_batch().await;

            assert_eq!(fills, Some(Vec::new()));
        }

        #[tokio::test(start_paused = true)]
        async fn remembers_nothing() {
            let (avatars, _) = hung_batch().await;

            assert_eq!(avatars.known(&twitch("42")), KnownAvatar::Unknown);
        }

        #[tokio::test(start_paused = true)]
        async fn pauses_platform() {
            let (avatars, _) = hung_batch().await;

            assert!(!avatars.ask(twitch("43")));
        }
    }
}

mod known {
    use super::*;

    #[tokio::test]
    async fn keeps_oldest_viewer_at_capacity() {
        let (avatars, source) = with_twitch(FakeSource::new(100, Answer::Images).remembering());
        remember_viewers(&avatars, KNOWN_AVATARS_CAPACITY);
        source.remembering.store(false, Ordering::SeqCst);

        assert_eq!(
            avatars.known(&twitch("0")),
            KnownAvatar::Image(image_of("0"))
        );
    }

    #[tokio::test]
    async fn one_past_capacity_evicts_only_oldest() {
        let (avatars, source) = with_twitch(FakeSource::new(100, Answer::Images).remembering());
        remember_viewers(&avatars, KNOWN_AVATARS_CAPACITY + 1);
        source.remembering.store(false, Ordering::SeqCst);

        assert_eq!(avatars.known(&twitch("0")), KnownAvatar::Unknown);
        assert_eq!(
            avatars.known(&twitch("1")),
            KnownAvatar::Image(image_of("1"))
        );
    }

    #[tokio::test]
    async fn source_memory_fills_without_lookup() {
        let (avatars, source) = with_twitch(FakeSource::new(100, Answer::Images).remembering());

        let known = avatars.known(&twitch("42"));

        assert_eq!(known, KnownAvatar::Image(image_of("42")));
        assert!(source.asked().is_empty());
    }

    #[tokio::test]
    async fn ignores_off_host_source_memory() {
        struct OffHost;

        #[async_trait]
        impl ViewerAvatarSource for OffHost {
            fn remembered(&self, _viewer_id: &str) -> Option<String> {
                Some("https://evil.example/x.png".to_owned())
            }

            fn batch_limit(&self) -> usize {
                1
            }

            async fn avatars(&self, _viewer_ids: &[String]) -> AvatarLookup {
                AvatarLookup::Unavailable
            }
        }
        let avatars = ChatAvatars::default();
        avatars.register(PlatformId::Twitch, Arc::new(OffHost));

        assert_eq!(avatars.known(&twitch("42")), KnownAvatar::Unknown);
    }
}

mod forget_platform {
    use super::*;

    async fn both_platforms_resolved_then_twitch_forgotten() -> ChatAvatars {
        let avatars = with_twitch_and_kick(
            FakeSource::new(100, Answer::Images).with_image("42", &image_of("42")),
            FakeSource::new(100, Answer::Images).with_image("7", &image_of("7")),
        );
        avatars.ask(twitch("42"));
        avatars.ask(kick("7"));
        drain(&avatars, PlatformId::Twitch).await;
        drain(&avatars, PlatformId::Kick).await;

        avatars.forget_platform(PlatformId::Twitch);
        avatars
    }

    fn both_platforms_remembering() -> ChatAvatars {
        with_twitch_and_kick(
            FakeSource::new(100, Answer::Images).remembering(),
            FakeSource::new(100, Answer::Images).remembering(),
        )
    }

    #[tokio::test]
    async fn drops_own_remembered_avatars() {
        let avatars = both_platforms_resolved_then_twitch_forgotten().await;

        assert_eq!(avatars.known(&twitch("42")), KnownAvatar::Unknown);
    }

    #[tokio::test]
    async fn keeps_other_platform_remembered_avatars() {
        let avatars = both_platforms_resolved_then_twitch_forgotten().await;

        assert_eq!(avatars.known(&kick("7")), KnownAvatar::NoImage);
    }

    #[tokio::test]
    async fn clears_own_source_memory() {
        let avatars = both_platforms_remembering();

        avatars.forget_platform(PlatformId::Twitch);

        assert_eq!(avatars.known(&twitch("42")), KnownAvatar::Unknown);
    }

    #[tokio::test]
    async fn keeps_other_platform_source_memory() {
        let avatars = both_platforms_remembering();

        avatars.forget_platform(PlatformId::Kick);

        assert_eq!(
            avatars.known(&twitch("42")),
            KnownAvatar::Image(image_of("42"))
        );
    }

    #[tokio::test]
    async fn clears_queue_so_viewers_can_be_asked_again() {
        let (avatars, source) = with_twitch(FakeSource::new(100, Answer::Images));
        avatars.ask(twitch("1"));
        avatars.ask(twitch("2"));

        avatars.forget_platform(PlatformId::Twitch);
        let restarted = avatars.ask(twitch("1"));
        drain(&avatars, PlatformId::Twitch).await;

        assert!(restarted);
        assert_eq!(source.asked(), vec![vec!["1".to_owned()]]);
    }

    #[tokio::test]
    async fn keeps_other_platform_queue() {
        let kick_source = Arc::new(FakeSource::new(100, Answer::Images));
        let avatars = ChatAvatars::default();
        avatars.register(
            PlatformId::Kick,
            Arc::clone(&kick_source) as Arc<dyn ViewerAvatarSource>,
        );
        avatars.ask(kick("7"));

        avatars.forget_platform(PlatformId::Twitch);
        drain(&avatars, PlatformId::Kick).await;

        assert_eq!(kick_source.asked(), vec![vec!["7".to_owned()]]);
    }

    #[tokio::test]
    async fn keeps_pause_after_unavailable_answer() {
        let (avatars, _) = paused_twitch().await;

        avatars.forget_platform(PlatformId::Twitch);

        assert!(!avatars.ask(twitch("43")));
    }
}
