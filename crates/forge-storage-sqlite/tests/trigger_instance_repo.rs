#![expect(clippy::expect_used, reason = "test fixtures")]
use std::collections::{BTreeMap, BTreeSet};

use forge_storage::{DataProvider, StorageError, StoreChange, TriggerChanges};
use forge_storage_sqlite::SqliteBackend;
use forge_storage_sqlite::test_support::insert_unscoped_trigger_instance;
use forge_types::{
    ActionId, PermissionRung, PlatformId, PlatformScope, TriggerInstance, TriggerInstanceId,
    Variant,
};
use rstest::rstest;

use crate::common;
use common::{insert_action, setup, trigger_instance};

async fn saved_instances_in_id_order<const N: usize>(
    backend: &SqliteBackend,
) -> [TriggerInstanceId; N] {
    let repo = backend.trigger_instance_repo();
    let mut ids = [(); N].map(|()| TriggerInstanceId::new());
    ids.sort();
    for (index, id) in ids.iter().enumerate() {
        let instance = TriggerInstance {
            id: *id,
            ..trigger_instance("twitch.chat.command", &format!("Linked {index}"), true)
        };
        repo.save(&instance).await.expect("save instance");
    }
    ids
}

async fn linked_ids(backend: &SqliteBackend, action_id: ActionId) -> Vec<TriggerInstanceId> {
    backend
        .trigger_instance_repo()
        .list_for_action(action_id)
        .await
        .expect("list_for_action")
        .into_iter()
        .map(|instance| instance.id)
        .collect()
}

async fn instance_on(
    backend: &SqliteBackend,
    action_id: ActionId,
    name: &str,
) -> TriggerInstanceId {
    let instance = trigger_instance("twitch.chat.command", name, true);
    let repo = backend.trigger_instance_repo();
    repo.save(&instance).await.expect("save instance");
    repo.link_action(action_id, instance.id)
        .await
        .expect("link instance");
    instance.id
}

async fn saved_round_trip(backend: &SqliteBackend, instance: &TriggerInstance) -> TriggerInstance {
    let repo = backend.trigger_instance_repo();
    repo.save(instance).await.expect("save");
    repo.get(instance.id)
        .await
        .expect("get")
        .expect("saved instance")
}

mod save {
    use super::*;

    #[tokio::test]
    async fn round_trips_instance() {
        let backend = setup().await;
        let instance = trigger_instance("twitch.chat.command", "My Trigger", true);

        assert_eq!(saved_round_trip(&backend, &instance).await, instance);
    }

    #[tokio::test]
    async fn overwrites_existing_instance() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let mut instance = trigger_instance("twitch.chat.command", "Original", true);
        repo.save(&instance).await.expect("save original");
        instance.name = "Updated".to_owned();
        repo.save(&instance).await.expect("save update");

        assert_eq!(repo.get(instance.id).await.expect("get"), Some(instance));
    }

    #[tokio::test]
    async fn round_trips_overrides() {
        let backend = setup().await;
        let instance = TriggerInstance {
            overrides: BTreeMap::from([
                ("min_bits".to_owned(), Variant::Int(500)),
                ("label".to_owned(), Variant::String("VIP".to_owned())),
            ]),
            ..trigger_instance("twitch.support.cheer", "Big Cheer", true)
        };

        assert_eq!(saved_round_trip(&backend, &instance).await, instance);
    }

    #[rstest]
    #[case::any(PlatformScope::Any)]
    #[case::only_twitch(PlatformScope::Only(BTreeSet::from([PlatformId::Twitch])))]
    #[tokio::test]
    async fn round_trips_platform_scope(#[case] scope: PlatformScope) {
        let backend = setup().await;
        let instance = TriggerInstance {
            platform_scope: scope.clone(),
            ..trigger_instance("twitch.chat.message", "Scoped", true)
        };

        assert_eq!(
            saved_round_trip(&backend, &instance).await.platform_scope,
            scope
        );
    }

    #[tokio::test]
    async fn round_trips_permission_rung() {
        let backend = setup().await;
        let rungs = [
            PermissionRung::Everyone,
            PermissionRung::Subscriber,
            PermissionRung::Vip,
            PermissionRung::Moderator,
            PermissionRung::Broadcaster,
        ];

        let mut stored = Vec::new();
        for rung in rungs {
            let instance = TriggerInstance {
                permission_rung: rung,
                ..trigger_instance("twitch.chat.command", "Gated", true)
            };
            stored.push(saved_round_trip(&backend, &instance).await.permission_rung);
        }

        assert_eq!(stored, rungs);
    }
}

mod get {
    use super::*;

    #[tokio::test]
    async fn returns_none_when_missing() {
        let backend = setup().await;

        let got = backend
            .trigger_instance_repo()
            .get(TriggerInstanceId::new())
            .await
            .expect("get");

        assert!(got.is_none());
    }
}

mod legacy_row {
    use super::*;

    async fn legacy_instance(backend: &SqliteBackend) -> TriggerInstance {
        let id = TriggerInstanceId::new();
        insert_unscoped_trigger_instance(backend, &id.to_string(), "twitch.chat.command", "Legacy")
            .await
            .expect("raw insert without the newer columns");
        backend
            .trigger_instance_repo()
            .get(id)
            .await
            .expect("get")
            .expect("legacy row")
    }

    #[tokio::test]
    async fn reads_permission_rung_as_everyone() {
        let backend = setup().await;

        assert_eq!(
            legacy_instance(&backend).await.permission_rung,
            PermissionRung::Everyone
        );
    }

    #[tokio::test]
    async fn reads_platform_scope_as_any() {
        let backend = setup().await;

        assert_eq!(
            legacy_instance(&backend).await.platform_scope,
            PlatformScope::Any
        );
    }
}

mod list_user_defined {
    use super::*;

    #[tokio::test]
    async fn excludes_default_instances() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let user = trigger_instance("twitch.chat.command", "User Trigger", true);
        let default = trigger_instance("twitch.chat.command", "Default", false);
        repo.save(&user).await.expect("save user");
        repo.save(&default).await.expect("save default");

        assert_eq!(repo.list_user_defined().await.expect("list"), vec![user]);
    }
}

mod list_all {
    use super::*;

    #[tokio::test]
    async fn returns_empty_on_empty_table() {
        let backend = setup().await;

        let all = backend
            .trigger_instance_repo()
            .list_all()
            .await
            .expect("list_all");

        assert!(all.is_empty());
    }

    #[tokio::test]
    async fn orders_defaults_before_user_defined() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let user = trigger_instance("twitch.support.cheer", "Cheer Trigger", true);
        repo.save(&user).await.expect("save user-defined");
        let default_id = repo
            .upsert_default("twitch.chat.message", "Chat Message")
            .await
            .expect("upsert_default");

        let ids: Vec<_> = repo
            .list_all()
            .await
            .expect("list_all")
            .into_iter()
            .map(|instance| instance.id)
            .collect();

        assert_eq!(ids, vec![default_id, user.id]);
    }
}

mod list_for_action {
    use super::*;

    #[tokio::test]
    async fn orders_by_position() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let action_id = insert_action(&backend, "ordered action").await;
        let [first, second] = saved_instances_in_id_order(&backend).await;
        repo.link_action_at(action_id, first, 1)
            .await
            .expect("link first");
        repo.link_action_at(action_id, second, 0)
            .await
            .expect("link second");

        assert_eq!(linked_ids(&backend, action_id).await, vec![second, first]);
    }

    #[tokio::test]
    async fn breaks_position_ties_by_instance_id() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let action_id = insert_action(&backend, "tied action").await;
        let [lower, higher] = saved_instances_in_id_order(&backend).await;
        repo.link_action_at(action_id, higher, 0)
            .await
            .expect("link higher");
        repo.link_action_at(action_id, lower, 0)
            .await
            .expect("link lower");

        assert_eq!(linked_ids(&backend, action_id).await, vec![lower, higher]);
    }

    #[tokio::test]
    async fn returns_empty_when_unlinked() {
        let backend = setup().await;
        let action_id = insert_action(&backend, "empty action").await;

        assert!(linked_ids(&backend, action_id).await.is_empty());
    }
}

mod actions_using {
    use super::*;

    #[tokio::test]
    async fn returns_linked_actions() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let first = insert_action(&backend, "action a").await;
        let second = insert_action(&backend, "action b").await;
        let shared = instance_on(&backend, first, "Shared").await;
        repo.link_action(second, shared).await.expect("link second");

        let users: BTreeSet<_> = repo
            .actions_using(shared)
            .await
            .expect("actions_using")
            .into_iter()
            .collect();

        assert_eq!(users, BTreeSet::from([first, second]));
    }

    #[tokio::test]
    async fn returns_empty_when_unreferenced() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let instance = trigger_instance("twitch.chat.command", "Lonely", true);
        repo.save(&instance).await.expect("save");

        assert!(
            repo.actions_using(instance.id)
                .await
                .expect("actions_using")
                .is_empty()
        );
    }
}

mod delete {
    use super::*;

    async fn refusal_of_instance_used_by_five_actions(
        backend: &SqliteBackend,
    ) -> (u32, Vec<String>) {
        let repo = backend.trigger_instance_repo();
        let instance = trigger_instance("twitch.chat.command", "Many Refs", true);
        repo.save(&instance).await.expect("save");
        for index in 0..5u32 {
            let action_id = insert_action(backend, &format!("action {index}")).await;
            repo.link_action_at(action_id, instance.id, 0)
                .await
                .expect("link");
        }
        match repo.delete(instance.id).await {
            Err(StorageError::ReferenceBlock {
                used_in_count,
                sample_action_names,
            }) => Some((used_in_count, sample_action_names)),
            _ => None,
        }
        .expect("delete refused with ReferenceBlock")
    }

    #[tokio::test]
    async fn removes_unreferenced_instance() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let instance = trigger_instance("twitch.chat.command", "To Delete", true);
        repo.save(&instance).await.expect("save");

        let deleted = repo.delete(instance.id).await.expect("delete");

        assert_eq!(
            (deleted, repo.get(instance.id).await.expect("get")),
            (true, None)
        );
    }

    #[tokio::test]
    async fn returns_false_when_missing() {
        let backend = setup().await;

        let deleted = backend
            .trigger_instance_repo()
            .delete(TriggerInstanceId::new())
            .await
            .expect("delete");

        assert!(!deleted);
    }

    #[tokio::test]
    async fn succeeds_after_referring_action_deleted() {
        let backend = setup().await;
        let action_id = insert_action(&backend, "temporary action").await;
        let instance = instance_on(&backend, action_id, "Unblocked").await;
        backend
            .commit_changes(&[StoreChange::DeleteAction(action_id)])
            .await
            .expect("delete action");

        assert!(
            backend
                .trigger_instance_repo()
                .delete(instance)
                .await
                .expect("delete")
        );
    }

    #[tokio::test]
    async fn refusal_counts_every_referring_action() {
        let backend = setup().await;

        let (used_in_count, _) = refusal_of_instance_used_by_five_actions(&backend).await;

        assert_eq!(used_in_count, 5);
    }

    #[tokio::test]
    async fn refusal_caps_sample_names_at_three() {
        let backend = setup().await;

        let (_, sample_action_names) = refusal_of_instance_used_by_five_actions(&backend).await;

        assert_eq!(sample_action_names.len(), 3);
    }

    #[tokio::test]
    async fn refusal_samples_only_referring_actions() {
        let backend = setup().await;
        let referrers = ["action 0", "action 1", "action 2", "action 3", "action 4"];

        let (_, sample_action_names) = refusal_of_instance_used_by_five_actions(&backend).await;

        assert!(
            sample_action_names
                .iter()
                .all(|name| referrers.contains(&name.as_str())),
            "{sample_action_names:?}"
        );
    }
}

mod set_enabled {
    use super::*;

    #[rstest]
    #[case::disable(true, false)]
    #[case::enable(false, true)]
    #[tokio::test]
    async fn stores_flag(#[case] initially: bool, #[case] target: bool) {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let instance = TriggerInstance {
            enabled: initially,
            ..trigger_instance("twitch.chat.command", "Toggle Me", true)
        };
        repo.save(&instance).await.expect("save");

        repo.set_enabled(instance.id, target)
            .await
            .expect("set_enabled");

        let stored = repo.get(instance.id).await.expect("get").expect("stored");
        assert_eq!(stored.enabled, target);
    }

    #[tokio::test]
    async fn returns_false_when_missing() {
        let backend = setup().await;

        let updated = backend
            .trigger_instance_repo()
            .set_enabled(TriggerInstanceId::new(), true)
            .await
            .expect("set_enabled");

        assert!(!updated);
    }
}

mod toggle_enabled {
    use super::*;

    #[rstest]
    #[case::enabled(true, Some(false))]
    #[case::disabled(false, Some(true))]
    #[tokio::test]
    async fn returns_flipped_state(#[case] initially: bool, #[case] expected: Option<bool>) {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let instance = TriggerInstance {
            enabled: initially,
            ..trigger_instance("twitch.chat.command", "Toggle Me", true)
        };
        repo.save(&instance).await.expect("save");

        assert_eq!(
            repo.toggle_enabled(instance.id).await.expect("toggle"),
            expected
        );
    }

    #[tokio::test]
    async fn returns_none_when_missing() {
        let backend = setup().await;

        let toggled = backend
            .trigger_instance_repo()
            .toggle_enabled(TriggerInstanceId::new())
            .await
            .expect("toggle");

        assert_eq!(toggled, None);
    }

    #[tokio::test]
    async fn returns_none_when_archived() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let instance = trigger_instance("twitch.chat.command", "Gone", true);
        repo.save(&instance).await.expect("save");
        repo.archive(instance.id).await.expect("archive");

        assert_eq!(
            repo.toggle_enabled(instance.id).await.expect("toggle"),
            None
        );
    }

    const PARALLEL_TOGGLES: usize = 40;

    async fn toggle_in_parallel(backend: &SqliteBackend) -> (TriggerInstanceId, usize) {
        let repo = backend.trigger_instance_repo();
        let instance = trigger_instance("twitch.chat.command", "Busy", true);
        repo.save(&instance).await.expect("save");
        let toggles: Vec<_> = (0..PARALLEL_TOGGLES)
            .map(|_| {
                let repo = std::sync::Arc::clone(&repo);
                tokio::spawn(async move { repo.toggle_enabled(instance.id).await })
            })
            .collect();
        let mut turned_on = 0;
        for toggle in toggles {
            if toggle.await.expect("join").expect("toggle") == Some(true) {
                turned_on += 1;
            }
        }
        (instance.id, turned_on)
    }

    #[tokio::test]
    async fn parallel_toggles_flip_flag_once_each() {
        let backend = setup().await;

        let (_, turned_on) = toggle_in_parallel(&backend).await;

        assert_eq!(turned_on, PARALLEL_TOGGLES / 2);
    }

    #[tokio::test]
    async fn even_parallel_toggles_end_on_initial_state() {
        let backend = setup().await;

        let (id, _) = toggle_in_parallel(&backend).await;

        let stored = backend
            .trigger_instance_repo()
            .get(id)
            .await
            .expect("get")
            .expect("stored");
        assert!(stored.enabled);
    }
}

mod upsert_default {
    use super::*;

    #[tokio::test]
    async fn inserts_enabled_default_instance() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();

        let id = repo
            .upsert_default("twitch.chat.message", "Chat Message")
            .await
            .expect("upsert_default");

        let stored = repo.get(id).await.expect("get").expect("stored");
        assert_eq!(
            (stored.kind_id.as_str(), stored.user_defined, stored.enabled),
            ("twitch.chat.message", false, true)
        );
    }

    #[tokio::test]
    async fn returns_existing_id_for_same_kind() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let first = repo
            .upsert_default("twitch.chat.message", "Chat Message")
            .await
            .expect("first upsert");

        let second = repo
            .upsert_default("twitch.chat.message", "Chat Message Again")
            .await
            .expect("second upsert");

        assert_eq!(first, second);
    }

    #[tokio::test]
    async fn keeps_one_instance_per_kind() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let chat = repo
            .upsert_default("twitch.chat.message", "Chat")
            .await
            .expect("upsert chat");

        let cheer = repo
            .upsert_default("twitch.support.cheer", "Cheer")
            .await
            .expect("upsert cheer");

        assert_ne!(chat, cheer);
    }
}

mod link_action {
    use super::*;

    #[tokio::test]
    async fn links_instance() {
        let backend = setup().await;
        let action_id = insert_action(&backend, "link test action").await;

        let instance = instance_on(&backend, action_id, "Link Me").await;

        assert_eq!(linked_ids(&backend, action_id).await, vec![instance]);
    }

    #[tokio::test]
    async fn ignores_duplicate_link() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let action_id = insert_action(&backend, "idempotent action").await;
        let [first, second] = saved_instances_in_id_order(&backend).await;
        repo.link_action(action_id, first)
            .await
            .expect("link first");
        repo.link_action(action_id, second)
            .await
            .expect("link second");

        repo.link_action(action_id, first)
            .await
            .expect("appended duplicate");

        assert_eq!(linked_ids(&backend, action_id).await, vec![first, second]);
    }

    #[tokio::test]
    async fn appends_after_highest_position_left_by_unlink() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let action_id = insert_action(&backend, "gapped action").await;
        let [late, first, middle, last] = saved_instances_in_id_order(&backend).await;
        for instance in [first, middle, last] {
            repo.link_action(action_id, instance).await.expect("link");
        }
        repo.unlink_action(action_id, middle).await.expect("unlink");

        repo.link_action(action_id, late).await.expect("relink");

        assert_eq!(
            linked_ids(&backend, action_id).await,
            vec![first, last, late]
        );
    }

    #[tokio::test]
    async fn counts_archived_links_when_choosing_next_position() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let action_id = insert_action(&backend, "archive action").await;
        let [late, first, archived] = saved_instances_in_id_order(&backend).await;
        repo.link_action(action_id, first)
            .await
            .expect("link first");
        repo.link_action(action_id, archived)
            .await
            .expect("link archived");
        repo.archive(archived).await.expect("archive");

        repo.link_action(action_id, late).await.expect("link late");
        repo.restore(archived).await.expect("restore");

        assert_eq!(
            linked_ids(&backend, action_id).await,
            vec![first, archived, late]
        );
    }
}

mod link_action_at {
    use super::*;

    #[tokio::test]
    async fn places_instance_at_given_position() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let action_id = insert_action(&backend, "restore action").await;
        let [first, second, third] = saved_instances_in_id_order(&backend).await;
        for instance in [first, second, third] {
            repo.link_action(action_id, instance).await.expect("link");
        }
        repo.unlink_action(action_id, first).await.expect("unlink");

        repo.link_action_at(action_id, first, 0)
            .await
            .expect("relink at position");

        assert_eq!(
            linked_ids(&backend, action_id).await,
            vec![first, second, third]
        );
    }

    #[tokio::test]
    async fn ignores_duplicate_link_keeping_original_position() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let action_id = insert_action(&backend, "idempotent action").await;
        let [first, second] = saved_instances_in_id_order(&backend).await;
        repo.link_action(action_id, first)
            .await
            .expect("link first");
        repo.link_action(action_id, second)
            .await
            .expect("link second");

        repo.link_action_at(action_id, first, 99)
            .await
            .expect("positioned duplicate");

        assert_eq!(linked_ids(&backend, action_id).await, vec![first, second]);
    }
}

mod unlink_action {
    use super::*;

    #[tokio::test]
    async fn removes_link() {
        let backend = setup().await;
        let action_id = insert_action(&backend, "unlink action").await;
        let instance = instance_on(&backend, action_id, "Unlink Me").await;

        let removed = backend
            .trigger_instance_repo()
            .unlink_action(action_id, instance)
            .await
            .expect("unlink");

        assert_eq!(
            (removed, linked_ids(&backend, action_id).await),
            (true, Vec::new())
        );
    }
}

mod apply_changes {
    use super::*;

    struct FailedChangeSet {
        backend: common::Sandboxed<SqliteBackend>,
        action_id: ActionId,
        removed: TriggerInstanceId,
        unlinked: TriggerInstanceId,
        fresh: TriggerInstanceId,
    }

    async fn change_set_failing_on_last_write() -> FailedChangeSet {
        let backend = setup().await;
        let action_id = insert_action(&backend, "Alert").await;
        let removed = instance_on(&backend, action_id, "Removed").await;
        let unlinked = instance_on(&backend, action_id, "Unlinked").await;
        let fresh = trigger_instance("twitch.chat.command", "Fresh", true);
        let outcome = backend
            .trigger_instance_repo()
            .apply_changes(&TriggerChanges {
                removed: vec![removed],
                unlinked: vec![(action_id, unlinked)],
                saved: vec![fresh.clone()],
                linked: vec![(ActionId::new(), fresh.id)],
            })
            .await;
        assert!(outcome.is_err(), "got {outcome:?}");
        FailedChangeSet {
            backend,
            action_id,
            removed,
            unlinked,
            fresh: fresh.id,
        }
    }

    #[tokio::test]
    async fn keeps_removed_instance_when_last_write_fails() {
        let failed = change_set_failing_on_last_write().await;

        let removed = failed
            .backend
            .trigger_instance_repo()
            .get(failed.removed)
            .await
            .expect("get");

        assert!(removed.is_some());
    }

    #[tokio::test]
    async fn discards_saved_instance_when_last_write_fails() {
        let failed = change_set_failing_on_last_write().await;

        let fresh = failed
            .backend
            .trigger_instance_repo()
            .get(failed.fresh)
            .await
            .expect("get");

        assert!(fresh.is_none());
    }

    #[tokio::test]
    async fn keeps_links_when_last_write_fails() {
        let failed = change_set_failing_on_last_write().await;

        assert_eq!(
            linked_ids(&failed.backend, failed.action_id).await,
            [failed.removed, failed.unlinked]
        );
    }

    #[tokio::test]
    async fn links_instance_saved_in_same_write() {
        let backend = setup().await;
        let action_id = insert_action(&backend, "Alert").await;
        let existing = instance_on(&backend, action_id, "Existing").await;
        let fresh = trigger_instance("twitch.chat.command", "Fresh", true);

        backend
            .trigger_instance_repo()
            .apply_changes(&TriggerChanges {
                saved: vec![fresh.clone()],
                linked: vec![(action_id, fresh.id)],
                ..TriggerChanges::default()
            })
            .await
            .expect("apply");

        assert_eq!(linked_ids(&backend, action_id).await, [existing, fresh.id]);
    }

    async fn replace_linked_instance(backend: &SqliteBackend) -> (ActionId, TriggerInstanceId) {
        let action_id = insert_action(backend, "Alert").await;
        let id = instance_on(backend, action_id, "Before").await;
        let replacement = TriggerInstance {
            id,
            ..trigger_instance("twitch.chat.command", "After", true)
        };
        backend
            .trigger_instance_repo()
            .apply_changes(&TriggerChanges {
                removed: vec![id],
                saved: vec![replacement],
                ..TriggerChanges::default()
            })
            .await
            .expect("apply");
        (action_id, id)
    }

    #[tokio::test]
    async fn removes_before_saving_so_same_id_is_replaced() {
        let backend = setup().await;

        let (_, id) = replace_linked_instance(&backend).await;

        let stored = backend
            .trigger_instance_repo()
            .get(id)
            .await
            .expect("get")
            .expect("stored");
        assert_eq!(stored.name, "After");
    }

    #[tokio::test]
    async fn drops_links_of_replaced_instance() {
        let backend = setup().await;

        let (action_id, _) = replace_linked_instance(&backend).await;

        assert!(linked_ids(&backend, action_id).await.is_empty());
    }

    #[tokio::test]
    async fn unlinks_before_linking_so_pair_moves_to_end() {
        let backend = setup().await;
        let action_id = insert_action(&backend, "Alert").await;
        let first = instance_on(&backend, action_id, "First").await;
        let second = instance_on(&backend, action_id, "Second").await;

        backend
            .trigger_instance_repo()
            .apply_changes(&TriggerChanges {
                unlinked: vec![(action_id, first)],
                linked: vec![(action_id, first)],
                ..TriggerChanges::default()
            })
            .await
            .expect("apply");

        assert_eq!(linked_ids(&backend, action_id).await, [second, first]);
    }

    async fn create_applied_twice(backend: &SqliteBackend) -> (ActionId, TriggerInstanceId) {
        let repo = backend.trigger_instance_repo();
        let action_id = insert_action(backend, "Alert").await;
        let fresh = trigger_instance("twitch.chat.command", "Fresh", true);
        let create = TriggerChanges {
            saved: vec![fresh.clone()],
            linked: vec![(action_id, fresh.id)],
            ..TriggerChanges::default()
        };
        repo.apply_changes(&create).await.expect("first apply");
        repo.apply_changes(&create).await.expect("second apply");
        (action_id, fresh.id)
    }

    #[tokio::test]
    async fn repeated_create_keeps_one_link() {
        let backend = setup().await;

        let (action_id, fresh) = create_applied_twice(&backend).await;

        assert_eq!(linked_ids(&backend, action_id).await, [fresh]);
    }

    #[tokio::test]
    async fn repeated_create_keeps_one_row() {
        let backend = setup().await;

        create_applied_twice(&backend).await;

        let all = backend
            .trigger_instance_repo()
            .list_all()
            .await
            .expect("list");
        assert_eq!(all.len(), 1);
    }

    async fn remove_instance_shared_with_archived_action(
        backend: &SqliteBackend,
    ) -> (ActionId, TriggerInstanceId) {
        let repo = backend.trigger_instance_repo();
        let live = insert_action(backend, "Live").await;
        let archived = insert_action(backend, "Archived").await;
        let instance = instance_on(backend, live, "Shared").await;
        repo.link_action(archived, instance).await.expect("link");
        backend
            .action_repo()
            .archive(archived)
            .await
            .expect("archive");
        repo.apply_changes(&TriggerChanges {
            removed: vec![instance],
            ..TriggerChanges::default()
        })
        .await
        .expect("apply");
        (live, instance)
    }

    #[tokio::test]
    async fn removes_instance_still_linked_by_archived_action() {
        let backend = setup().await;

        let (_, instance) = remove_instance_shared_with_archived_action(&backend).await;

        let stored = backend
            .trigger_instance_repo()
            .get(instance)
            .await
            .expect("get");
        assert!(stored.is_none());
    }

    #[tokio::test]
    async fn drops_live_action_link_of_removed_instance() {
        let backend = setup().await;

        let (live, _) = remove_instance_shared_with_archived_action(&backend).await;

        assert!(linked_ids(&backend, live).await.is_empty());
    }
}

mod actions_by_instance {
    use super::*;

    #[tokio::test]
    async fn groups_actions_by_instance() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let first = insert_action(&backend, "First").await;
        let second = insert_action(&backend, "Second").await;
        let shared = instance_on(&backend, first, "Shared").await;
        repo.link_action(second, shared).await.expect("link");
        let single = instance_on(&backend, second, "Single").await;

        let sets: BTreeMap<TriggerInstanceId, BTreeSet<ActionId>> = repo
            .actions_by_instance()
            .await
            .expect("links")
            .into_iter()
            .map(|(instance, actions)| (instance, actions.into_iter().collect()))
            .collect();

        assert_eq!(
            sets,
            BTreeMap::from([
                (shared, BTreeSet::from([first, second])),
                (single, BTreeSet::from([second])),
            ])
        );
    }

    #[tokio::test]
    async fn omits_unlinked_instances() {
        let backend = setup().await;
        let repo = backend.trigger_instance_repo();
        let unlinked = trigger_instance("twitch.chat.command", "Unlinked", true);
        repo.save(&unlinked).await.expect("save");

        let links = repo.actions_by_instance().await.expect("links");

        assert!(!links.contains_key(&unlinked.id));
    }

    async fn links_after_archiving_action(
        backend: &SqliteBackend,
    ) -> (
        ActionId,
        TriggerInstanceId,
        TriggerInstanceId,
        BTreeMap<TriggerInstanceId, Vec<ActionId>>,
    ) {
        let repo = backend.trigger_instance_repo();
        let live = insert_action(backend, "Live").await;
        let archived = insert_action(backend, "Archived").await;
        let shared = instance_on(backend, live, "Shared").await;
        repo.link_action(archived, shared).await.expect("link");
        let orphaned = instance_on(backend, archived, "Orphaned").await;
        backend
            .action_repo()
            .archive(archived)
            .await
            .expect("archive");
        let links = repo
            .actions_by_instance()
            .await
            .expect("links")
            .into_iter()
            .collect();
        (live, shared, orphaned, links)
    }

    #[tokio::test]
    async fn drops_archived_action_from_shared_instance() {
        let backend = setup().await;

        let (live, shared, _, links) = links_after_archiving_action(&backend).await;

        assert_eq!(links.get(&shared), Some(&vec![live]));
    }

    #[tokio::test]
    async fn omits_instance_linked_only_by_archived_action() {
        let backend = setup().await;

        let (_, _, orphaned, links) = links_after_archiving_action(&backend).await;

        assert!(!links.contains_key(&orphaned));
    }
}
