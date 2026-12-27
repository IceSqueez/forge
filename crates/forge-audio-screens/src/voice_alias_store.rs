use forge_speak_queue::{AliasKey, SpeakCommand, SpeakQueueHandle};
use forge_speech_types::{AliasId, VoiceAlias};
use forge_speech_types::{AliasState, EngineId, VoiceId};
use forge_storage::{StorageError, ViewerRepo, VoiceAliasRepo};
use forge_types::PlatformId;

pub(crate) struct ListedAlias {
    pub(crate) alias: VoiceAlias,
    pub(crate) known_viewer: bool,
}

pub(crate) async fn list_aliases(
    repo: &dyn VoiceAliasRepo,
    viewers: &dyn ViewerRepo,
) -> Result<Vec<ListedAlias>, StorageError> {
    let aliases = repo.list().await?;
    let mut listed = Vec::with_capacity(aliases.len());
    for alias in aliases {
        let key = AliasKey::parse(&alias.alias_key);
        let known_viewer = match key.platform {
            Some(platform) => viewers.get(platform, &key.handle).await?.is_some(),
            None => false,
        };
        listed.push(ListedAlias {
            alias,
            known_viewer,
        });
    }
    Ok(listed)
}

pub(crate) async fn viewer_id_key(
    viewers: &dyn ViewerRepo,
    typed_key: String,
) -> Result<String, StorageError> {
    let typed = AliasKey::parse(&typed_key);
    let wanted = typed.handle.to_lowercase();
    let known = viewers.list().await?;
    let mut named = known.into_iter().filter(|viewer| {
        typed
            .platform
            .is_none_or(|platform| platform == viewer.platform)
            && viewer.username.to_lowercase() == wanted
    });
    Ok(match (named.next(), named.next()) {
        (Some(viewer), None) => AliasKey::new(Some(viewer.platform), &viewer.viewer_id).to_stored(),
        _ => typed_key,
    })
}

pub(crate) async fn names_unknown_youtube_viewer(
    viewers: &dyn ViewerRepo,
    key: &str,
) -> Result<bool, StorageError> {
    let parsed = AliasKey::parse(key);
    match parsed.platform {
        Some(PlatformId::YouTube) => Ok(viewers
            .get(PlatformId::YouTube, &parsed.handle)
            .await?
            .is_none()),
        _ => Ok(false),
    }
}

pub async fn save_alias(
    repo: &dyn VoiceAliasRepo,
    speak: Option<&SpeakQueueHandle>,
    alias: &VoiceAlias,
    replaces_existing: bool,
) -> Result<VoiceAlias, StorageError> {
    let upserted = repo.upsert(alias).await?;
    let stored = match repo.find_by_alias_key(&upserted.alias_key).await {
        Ok(Some(stored)) => stored,
        Ok(None) => upserted,
        Err(error) => {
            tracing::warn!(%error, "saved voice alias could not be read back for its viewer name");
            upserted
        }
    };
    if let Some(handle) = speak {
        if replaces_existing
            && let Err(e) = handle
                .send(SpeakCommand::RemoveAlias(stored.id.clone()))
                .await
        {
            tracing::warn!(error = %e, "voice alias hot-reload (replace) failed");
        }
        if let Err(e) = handle.send(SpeakCommand::SetAlias(stored.clone())).await {
            tracing::warn!(error = %e, "voice alias hot-reload failed");
        }
    }
    Ok(stored)
}

pub async fn block_viewer(
    repo: &dyn VoiceAliasRepo,
    speak: Option<&SpeakQueueHandle>,
    key: String,
    viewer_name: String,
) -> Result<VoiceAlias, StorageError> {
    let alias = match repo.find_by_alias_key(&key).await? {
        Some(existing) => VoiceAlias {
            viewer_name,
            state: AliasState::Blocked,
            ..existing
        },
        None => VoiceAlias {
            id: AliasId::generate(),
            alias_key: key,
            viewer_name,
            engine_id: EngineId(String::new()),
            voice_id: VoiceId(String::new()),
            pitch_semitones: None,
            rate_multiplier: None,
            state: AliasState::Blocked,
        },
    };
    save_alias(repo, speak, &alias, false).await
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use forge_speak_queue::SpeakCommand;
    use forge_speech_types::VoiceAlias;
    use forge_speech_types::{AliasId, AliasState, EngineId, VoiceId};
    use forge_storage::{MockViewerRepo, MockVoiceAliasRepo};
    use forge_storage::{StorageError, ViewerRepo};
    use forge_types::PlatformId;

    use super::{
        block_viewer, list_aliases, names_unknown_youtube_viewer, save_alias, viewer_id_key,
    };
    use crate::test_support::{
        AliasShape, LiveAliases, alias_shape, live_alias, sandboxed_provider, spawn_speak_queue,
        yield_until,
    };

    fn alias(id: &str, viewer_id: &str, viewer_name: &str) -> VoiceAlias {
        VoiceAlias {
            id: AliasId::from_string(id.to_owned()),
            alias_key: viewer_id.to_owned(),
            viewer_name: viewer_name.to_owned(),
            engine_id: EngineId("piper".to_owned()),
            voice_id: VoiceId("amy".to_owned()),
            pitch_semitones: Some(2.0),
            rate_multiplier: Some(0.8),
            state: AliasState::Active,
        }
    }

    fn shapes(aliases: Vec<VoiceAlias>) -> Vec<AliasShape> {
        aliases.iter().map(alias_shape).collect()
    }

    async fn seen(viewers: &dyn ViewerRepo, seen: &[(PlatformId, &str, &str)]) {
        for (platform, viewer_id, username) in seen {
            viewers
                .record_messages(&[forge_storage::ViewerMessage {
                    platform: *platform,
                    viewer_id: (*viewer_id).to_owned(),
                    username: (*username).to_owned(),
                }])
                .await
                .expect("seed viewer");
        }
    }

    fn connection_lost() -> StorageError {
        StorageError::Connection {
            reason: "closed".to_owned(),
        }
    }

    async fn applied(resolver: &LiveAliases, done: impl Fn(&LiveAliases) -> bool) {
        yield_until(|| done(resolver)).await;
    }

    mod block_viewer {
        use super::*;

        async fn block_unaliased_viewer() -> (VoiceAlias, Vec<VoiceAlias>, LiveAliases) {
            let backend = sandboxed_provider().await;
            let repo = backend.voice_alias_repo();
            seen(
                backend.viewer_repo().as_ref(),
                &[(PlatformId::Twitch, "111", "alice")],
            )
            .await;
            let (speak, _events, resolver) = spawn_speak_queue(Vec::new());

            let stored = block_viewer(
                repo.as_ref(),
                Some(&speak),
                "twitch:111".to_owned(),
                "stale display name".to_owned(),
            )
            .await
            .expect("block");
            applied(&resolver, |r| live_alias(r, "twitch:111").is_some()).await;
            let listed = repo.list().await.expect("list");
            (stored, listed, resolver)
        }

        #[tokio::test]
        async fn creates_blocked_alias_named_from_viewer_row_when_viewer_has_none() {
            let (stored, _, _) = block_unaliased_viewer().await;

            let stored = alias_shape(&stored);
            assert_eq!(
                (
                    stored.viewer_id.as_str(),
                    stored.viewer_name.as_str(),
                    stored.state
                ),
                ("twitch:111", "alice", AliasState::Blocked)
            );
        }

        #[tokio::test]
        async fn stores_only_created_alias_when_viewer_has_none() {
            let (stored, listed, _) = block_unaliased_viewer().await;

            assert_eq!(shapes(listed), vec![alias_shape(&stored)]);
        }

        #[tokio::test]
        async fn hot_reloads_created_alias_when_viewer_has_none() {
            let (stored, _, resolver) = block_unaliased_viewer().await;

            assert_eq!(
                live_alias(&resolver, "twitch:111").map(|live| alias_shape(&live)),
                Some(alias_shape(&stored))
            );
        }

        #[rstest]
        #[case::once(1)]
        #[case::twice(2)]
        #[tokio::test]
        async fn keeps_existing_alias_id_and_voice_with_viewer_row_name(#[case] blocks: usize) {
            let backend = sandboxed_provider().await;
            let repo = backend.voice_alias_repo();
            seen(
                backend.viewer_repo().as_ref(),
                &[(PlatformId::Twitch, "111", "alice")],
            )
            .await;
            let existing = alias("a1", "twitch:111", "old_name");
            repo.upsert(&existing).await.expect("seed");

            for _ in 0..blocks {
                block_viewer(
                    repo.as_ref(),
                    None,
                    "twitch:111".to_owned(),
                    "stale display name".to_owned(),
                )
                .await
                .expect("block");
            }

            assert_eq!(
                shapes(repo.list().await.expect("list")),
                vec![alias_shape(&VoiceAlias {
                    viewer_name: "alice".to_owned(),
                    state: AliasState::Blocked,
                    ..existing
                })]
            );
        }

        #[tokio::test]
        async fn writes_nothing_when_lookup_fails() {
            let mut repo = MockVoiceAliasRepo::new();
            repo.expect_find_by_alias_key()
                .returning(|_| Err(connection_lost()));
            repo.expect_upsert().never();

            let outcome =
                block_viewer(&repo, None, "twitch:111".to_owned(), "alice".to_owned()).await;

            assert!(matches!(outcome, Err(StorageError::Connection { .. })));
        }
    }

    mod save_alias {
        use super::*;

        #[rstest]
        #[case::replacing_edited_alias(true, false)]
        #[case::adding_new_alias(false, true)]
        #[tokio::test]
        async fn drops_previous_live_entry_only_when_replacing(
            #[case] replaces_existing: bool,
            #[case] old_entry_still_live: bool,
        ) {
            let backend = sandboxed_provider().await;
            let repo = backend.voice_alias_repo();
            let existing = alias("a1", "twitch:alice", "alice");
            repo.upsert(&existing).await.expect("seed");
            let (speak, _events, resolver) = spawn_speak_queue(vec![existing]);

            save_alias(
                repo.as_ref(),
                Some(&speak),
                &alias("a1", "twitch:bob", "bob"),
                replaces_existing,
            )
            .await
            .expect("save");
            applied(&resolver, |r| live_alias(r, "twitch:bob").is_some()).await;

            assert_eq!(
                live_alias(&resolver, "twitch:alice").is_some(),
                old_entry_still_live
            );
        }

        fn rejecting_repo() -> MockVoiceAliasRepo {
            let mut repo = MockVoiceAliasRepo::new();
            repo.expect_upsert()
                .returning(|_| Err(StorageError::AliasViewerTaken));
            repo
        }

        #[tokio::test]
        async fn returns_storage_error_when_store_rejects() {
            let (speak, _events, _resolver) = spawn_speak_queue(Vec::new());

            let outcome = save_alias(
                &rejecting_repo(),
                Some(&speak),
                &alias("a1", "twitch:bob", "bob"),
                true,
            )
            .await;

            assert!(matches!(outcome, Err(StorageError::AliasViewerTaken)));
        }

        #[tokio::test]
        async fn reloads_nothing_when_store_rejects() {
            let (speak, _events, resolver) = spawn_speak_queue(Vec::new());

            let _rejected = save_alias(
                &rejecting_repo(),
                Some(&speak),
                &alias("a1", "twitch:bob", "bob"),
                true,
            )
            .await;
            speak
                .send(SpeakCommand::SetAlias(alias(
                    "barrier", "barrier", "barrier",
                )))
                .await
                .expect("queue alive");
            applied(&resolver, |r| live_alias(r, "barrier").is_some()).await;

            assert!(live_alias(&resolver, "twitch:bob").is_none());
        }

        async fn save_with_read_back(
            read_back: Result<Option<VoiceAlias>, StorageError>,
        ) -> (VoiceAlias, LiveAliases) {
            let returned = alias("stored-id", "twitch:111", "");
            let mut repo = MockVoiceAliasRepo::new();
            repo.expect_upsert()
                .returning(move |_| Ok(returned.clone()));
            let mut read_back = Some(read_back);
            repo.expect_find_by_alias_key()
                .returning(move |_| read_back.take().expect("one read-back"));
            let (speak, _events, resolver) = spawn_speak_queue(Vec::new());

            let saved = save_alias(
                &repo,
                Some(&speak),
                &alias("fresh-id", "twitch:111", ""),
                false,
            )
            .await
            .expect("save");
            applied(&resolver, |r| live_alias(r, "twitch:111").is_some()).await;
            (saved, resolver)
        }

        #[rstest]
        #[case::read_back_fails(Err(connection_lost()))]
        #[case::read_back_empty(Ok(None))]
        #[tokio::test]
        async fn returns_upserted_row_when_read_back_misses(
            #[case] read_back: Result<Option<VoiceAlias>, StorageError>,
        ) {
            let (saved, _resolver) = save_with_read_back(read_back).await;

            assert_eq!(
                alias_shape(&saved),
                alias_shape(&alias("stored-id", "twitch:111", ""))
            );
        }

        #[rstest]
        #[case::read_back_fails(Err(connection_lost()))]
        #[case::read_back_empty(Ok(None))]
        #[tokio::test]
        async fn hot_reloads_upserted_row_when_read_back_misses(
            #[case] read_back: Result<Option<VoiceAlias>, StorageError>,
        ) {
            let (_saved, resolver) = save_with_read_back(read_back).await;

            assert_eq!(
                live_alias(&resolver, "twitch:111").map(|live| alias_shape(&live)),
                Some(alias_shape(&alias("stored-id", "twitch:111", "")))
            );
        }
    }

    mod list_aliases {
        use super::*;

        #[tokio::test]
        async fn marks_alias_known_only_when_key_names_stored_viewer_row() {
            let backend = sandboxed_provider().await;
            let repo = backend.voice_alias_repo();
            let viewers = backend.viewer_repo();
            seen(
                viewers.as_ref(),
                &[
                    (PlatformId::Twitch, "141981764", "alice"),
                    (PlatformId::Kick, "bob", "bob"),
                ],
            )
            .await;
            for (id, key) in [
                ("a", "twitch:141981764"),
                ("b", "twitch:bob"),
                ("c", "bob"),
                ("d", "kick:bob"),
            ] {
                repo.upsert(&alias(id, key, "")).await.expect("seed alias");
            }

            let mut listed = list_aliases(repo.as_ref(), viewers.as_ref())
                .await
                .expect("list")
                .into_iter()
                .map(|listed| (listed.alias.alias_key, listed.known_viewer))
                .collect::<Vec<_>>();
            listed.sort();

            assert_eq!(
                listed,
                [
                    ("bob".to_owned(), false),
                    ("kick:bob".to_owned(), true),
                    ("twitch:141981764".to_owned(), true),
                    ("twitch:bob".to_owned(), false),
                ]
            );
        }

        #[tokio::test]
        async fn fails_when_viewer_lookup_fails() {
            let mut repo = MockVoiceAliasRepo::new();
            repo.expect_list()
                .returning(|| Ok(vec![alias("a", "twitch:111", "")]));
            let mut viewers = MockViewerRepo::new();
            viewers
                .expect_get()
                .returning(|_, _| Err(connection_lost()));

            let outcome = list_aliases(&repo, &viewers).await;

            assert!(matches!(outcome, Err(StorageError::Connection { .. })));
        }
    }

    mod viewer_id_key {
        use super::*;

        #[rstest]
        #[case::scoped_unique_name("twitch:alice", "twitch:1")]
        #[case::bare_unique_name("alice", "twitch:1")]
        #[case::cyrillic_name_folds_case("youtube:зірка", "youtube:UCz")]
        #[case::scoped_name_unique_on_its_platform("twitch:bob", "twitch:2")]
        #[case::bare_name_on_two_platforms("bob", "bob")]
        #[case::name_shared_by_two_viewers("twitch:carol", "twitch:carol")]
        #[case::name_known_on_other_platform("kick:alice", "kick:alice")]
        #[case::unknown_name("dave", "dave")]
        #[tokio::test]
        async fn takes_id_key_only_when_exactly_one_viewer_matches(
            #[case] typed: &str,
            #[case] expected: &str,
        ) {
            let backend = sandboxed_provider().await;
            let viewers = backend.viewer_repo();
            seen(
                viewers.as_ref(),
                &[
                    (PlatformId::Twitch, "1", "Alice"),
                    (PlatformId::Twitch, "2", "bob"),
                    (PlatformId::Kick, "3", "bob"),
                    (PlatformId::Twitch, "5", "Carol"),
                    (PlatformId::Twitch, "6", "carol"),
                    (PlatformId::YouTube, "UCz", "Зірка"),
                ],
            )
            .await;

            let key = viewer_id_key(viewers.as_ref(), typed.to_owned())
                .await
                .expect("resolve");

            assert_eq!(key, expected);
        }

        #[tokio::test]
        async fn fails_when_viewer_list_fails() {
            let mut viewers = MockViewerRepo::new();
            viewers.expect_list().returning(|| Err(connection_lost()));

            let outcome = viewer_id_key(&viewers, "twitch:alice".to_owned()).await;

            assert!(matches!(outcome, Err(StorageError::Connection { .. })));
        }
    }

    mod names_unknown_youtube_viewer {
        use super::*;

        #[rstest]
        #[case::known_channel_id("youtube:UCz", false)]
        #[case::missing_channel_id("youtube:UCmissing", true)]
        #[case::display_name_not_id("youtube:Zirka", true)]
        #[case::twitch_key("twitch:nobody", false)]
        #[case::kick_key("kick:nobody", false)]
        #[case::bare_name("nobody", false)]
        #[tokio::test]
        async fn flags_only_youtube_key_naming_nobody_known(
            #[case] key: &str,
            #[case] expected: bool,
        ) {
            let backend = sandboxed_provider().await;
            let viewers = backend.viewer_repo();
            seen(
                viewers.as_ref(),
                &[
                    (PlatformId::YouTube, "UCz", "Zirka"),
                    (PlatformId::Twitch, "1", "alice"),
                ],
            )
            .await;

            let unknown = names_unknown_youtube_viewer(viewers.as_ref(), key)
                .await
                .expect("lookup");

            assert_eq!(unknown, expected);
        }
    }
}
