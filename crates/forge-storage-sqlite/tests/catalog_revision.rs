#![expect(clippy::expect_used, reason = "test fixtures")]
use forge_storage::{
    ActionExecution, DataProvider, ExecutionStatus, ScriptRecord, StorageError, TriggerChanges,
};
use forge_storage_sqlite::SqliteBackend;
use forge_types::{
    Action, ActionId, PermissionRung, Queue, QueueId, ScriptContract, ScriptId, TriggerConfig,
    TriggerInstance, TriggerInstanceId,
};
use rstest::rstest;
use time::OffsetDateTime;

use crate::common;
use common::{Sandboxed, setup};

fn action(queue_id: QueueId) -> Action {
    common::action_named("alert", queue_id)
}

fn instance() -> TriggerInstance {
    TriggerInstance {
        id: TriggerInstanceId::new(),
        kind_id: "twitch.follow".to_owned(),
        name: "follow".to_owned(),
        overrides: TriggerConfig::new(),
        enabled: true,
        user_defined: true,
        platform_scope: Default::default(),
        cooldown_secs: 0,
        cooldown_global: true,
        permission_rung: PermissionRung::Everyone,
    }
}

fn script() -> ScriptRecord {
    let now = OffsetDateTime::now_utc();
    ScriptRecord {
        id: ScriptId::new(),
        name: "greet".to_owned(),
        body: "let x = 1;".to_owned(),
        contract: ScriptContract::default(),
        enabled: true,
        created_at: now,
        last_modified: now,
    }
}

fn queue() -> Queue {
    Queue {
        id: QueueId::new(),
        name: "alerts".to_owned(),
        description: String::new(),
        concurrency: std::num::NonZeroU32::MIN,
    }
}

struct Catalog {
    backend: Sandboxed<SqliteBackend>,
    action: Action,
    instance: TriggerInstance,
}

async fn catalog() -> Catalog {
    let backend = setup().await;
    let q = queue();
    backend.queue_repo().save(&q).await.expect("queue");
    let action = action(q.id);
    backend.action_repo().save(&action).await.expect("action");
    let instance = instance();
    backend
        .trigger_instance_repo()
        .save(&instance)
        .await
        .expect("instance");
    Catalog {
        backend,
        action,
        instance,
    }
}

#[derive(Clone, Copy, Debug)]
enum Write {
    QueueSave,
    QueueDeleteReassigningActions,
    ActionSave,
    ActionSetEnabled,
    ActionToggleEnabled,
    ActionDuplicate,
    ActionArchive,
    ActionRestore,
    InstanceSave,
    InstanceLink,
    InstanceLinkAtPosition,
    InstanceUnlink,
    InstanceSetEnabled,
    InstanceToggleEnabled,
    InstanceApplyChanges,
    InstanceArchive,
    InstanceRestore,
    InstanceDelete,
    InstanceUpsertDefault,
    ScriptRenameCascading,
}

async fn prepare(catalog: &Catalog, write: Write) -> Option<QueueId> {
    let backend = &catalog.backend;
    match write {
        Write::ActionRestore => {
            backend
                .action_repo()
                .archive(catalog.action.id)
                .await
                .expect("archive action");
        }
        Write::InstanceUnlink => {
            backend
                .trigger_instance_repo()
                .link_action(catalog.action.id, catalog.instance.id)
                .await
                .expect("link");
        }
        Write::InstanceRestore => {
            backend
                .trigger_instance_repo()
                .archive(catalog.instance.id)
                .await
                .expect("archive instance");
        }
        Write::QueueDeleteReassigningActions => {
            let reassigned = queue();
            backend.queue_repo().save(&reassigned).await.expect("queue");
            backend
                .action_repo()
                .save(&action(reassigned.id))
                .await
                .expect("action");
            return Some(reassigned.id);
        }
        Write::ScriptRenameCascading => {
            backend.script_repo().save(script()).await.expect("script");
        }
        _ => {}
    }
    None
}

async fn perform(
    catalog: &Catalog,
    write: Write,
    reassigned: Option<QueueId>,
) -> Result<(), StorageError> {
    let backend = &catalog.backend;
    let actions = backend.action_repo();
    let instances = backend.trigger_instance_repo();
    let (a, i) = (catalog.action.id, catalog.instance.id);
    match write {
        Write::QueueSave => backend.queue_repo().save(&queue()).await,
        Write::QueueDeleteReassigningActions => backend
            .queue_repo()
            .delete_reassigning_actions(reassigned.expect("prepared queue"))
            .await
            .map(drop),
        Write::ActionSave => actions.save(&action(catalog.action.queue_id)).await,
        Write::ActionSetEnabled => actions.set_enabled(a, false).await.map(drop),
        Write::ActionToggleEnabled => actions.toggle_enabled(a).await.map(drop),
        Write::ActionDuplicate => actions
            .duplicate(a, ActionId::new(), "copy")
            .await
            .map(drop),
        Write::ActionArchive => actions.archive(a).await.map(drop),
        Write::ActionRestore => actions.restore(a).await.map(drop),
        Write::InstanceSave => instances.save(&instance()).await,
        Write::InstanceLink => instances.link_action(a, i).await.map(drop),
        Write::InstanceLinkAtPosition => instances.link_action_at(a, i, 3).await.map(drop),
        Write::InstanceUnlink => instances.unlink_action(a, i).await.map(drop),
        Write::InstanceSetEnabled => instances.set_enabled(i, false).await.map(drop),
        Write::InstanceToggleEnabled => instances.toggle_enabled(i).await.map(drop),
        Write::InstanceApplyChanges => instances.apply_changes(&TriggerChanges::default()).await,
        Write::InstanceArchive => instances.archive(i).await.map(drop),
        Write::InstanceRestore => instances.restore(i).await.map(drop),
        Write::InstanceDelete => instances.delete(i).await.map(drop),
        Write::InstanceUpsertDefault => instances
            .upsert_default("twitch.raid", "raid")
            .await
            .map(drop),
        Write::ScriptRenameCascading => {
            let script_id = backend
                .script_repo()
                .get_by_name("greet")
                .await?
                .expect("prepared script")
                .id;
            backend
                .script_repo()
                .rename_cascading(script_id, "renamed")
                .await
                .map(drop)
        }
    }
}

#[rstest]
#[case::queue_save(Write::QueueSave)]
#[case::queue_delete_reassigning_actions(Write::QueueDeleteReassigningActions)]
#[case::action_save(Write::ActionSave)]
#[case::action_set_enabled(Write::ActionSetEnabled)]
#[case::action_toggle_enabled(Write::ActionToggleEnabled)]
#[case::action_duplicate(Write::ActionDuplicate)]
#[case::action_archive(Write::ActionArchive)]
#[case::action_restore(Write::ActionRestore)]
#[case::instance_save(Write::InstanceSave)]
#[case::instance_link(Write::InstanceLink)]
#[case::instance_link_at_position(Write::InstanceLinkAtPosition)]
#[case::instance_unlink(Write::InstanceUnlink)]
#[case::instance_set_enabled(Write::InstanceSetEnabled)]
#[case::instance_toggle_enabled(Write::InstanceToggleEnabled)]
#[case::instance_apply_changes(Write::InstanceApplyChanges)]
#[case::instance_archive(Write::InstanceArchive)]
#[case::instance_restore(Write::InstanceRestore)]
#[case::instance_delete(Write::InstanceDelete)]
#[case::instance_upsert_default(Write::InstanceUpsertDefault)]
#[case::script_rename_cascading(Write::ScriptRenameCascading)]
#[tokio::test]
async fn write_advances_revision(#[case] write: Write) {
    let catalog = catalog().await;
    let reassigned = prepare(&catalog, write).await;
    let revision = catalog.backend.catalog_revision();
    let before = revision.current();

    perform(&catalog, write, reassigned).await.expect("write");

    assert!(revision.current() > before, "{write:?}");
}

#[derive(Clone, Copy, Debug)]
enum Read {
    ActionRecordExecutions,
    ActionPruneExecutionsBefore,
    ActionList,
    ActionGet,
    ActionTelemetry,
    InstanceListAll,
    InstanceListForAction,
    InstanceActionsUsing,
    QueueList,
    QueueGetByName,
}

async fn read(catalog: &Catalog, read: Read) -> Result<(), StorageError> {
    let backend = &catalog.backend;
    let actions = backend.action_repo();
    let instances = backend.trigger_instance_repo();
    let (a, i) = (catalog.action.id, catalog.instance.id);
    match read {
        Read::ActionRecordExecutions => {
            actions
                .record_executions(&[ActionExecution {
                    action_id: a,
                    started_at: OffsetDateTime::now_utc(),
                    duration_ms: 5,
                    status: ExecutionStatus::Success,
                }])
                .await
        }
        Read::ActionPruneExecutionsBefore => actions
            .prune_executions_before(OffsetDateTime::now_utc(), u32::MAX)
            .await
            .map(drop),
        Read::ActionList => actions.list().await.map(drop),
        Read::ActionGet => actions.get(a).await.map(drop),
        Read::ActionTelemetry => actions.telemetry(a).await.map(drop),
        Read::InstanceListAll => instances.list_all().await.map(drop),
        Read::InstanceListForAction => instances.list_for_action(a).await.map(drop),
        Read::InstanceActionsUsing => instances.actions_using(i).await.map(drop),
        Read::QueueList => backend.queue_repo().list().await.map(drop),
        Read::QueueGetByName => backend.queue_repo().get_by_name("alerts").await.map(drop),
    }
}

#[rstest]
#[case::action_record_executions(Read::ActionRecordExecutions)]
#[case::action_prune_executions_before(Read::ActionPruneExecutionsBefore)]
#[case::action_list(Read::ActionList)]
#[case::action_get(Read::ActionGet)]
#[case::action_telemetry(Read::ActionTelemetry)]
#[case::instance_list_all(Read::InstanceListAll)]
#[case::instance_list_for_action(Read::InstanceListForAction)]
#[case::instance_actions_using(Read::InstanceActionsUsing)]
#[case::queue_list(Read::QueueList)]
#[case::queue_get_by_name(Read::QueueGetByName)]
#[tokio::test]
async fn read_or_telemetry_write_keeps_revision(#[case] operation: Read) {
    let catalog = catalog().await;
    let revision = catalog.backend.catalog_revision();
    let before = revision.current();

    read(&catalog, operation).await.expect("read");

    assert_eq!(revision.current(), before, "{operation:?}");
}

#[tokio::test]
async fn duplicate_keeps_trigger_links() {
    let backend = setup().await;
    let q = queue();
    backend.queue_repo().save(&q).await.unwrap();
    let a = action(q.id);
    backend.action_repo().save(&a).await.unwrap();
    let i = instance();
    let instances = backend.trigger_instance_repo();
    instances.save(&i).await.unwrap();
    instances.link_action(a.id, i.id).await.unwrap();

    let copy = ActionId::new();
    backend
        .action_repo()
        .duplicate(a.id, copy, "copy")
        .await
        .unwrap();

    let linked: Vec<_> = instances
        .list_for_action(copy)
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(
        linked,
        vec![i.id],
        "the revision decorator must forward to the backend's link-copying duplicate",
    );
}
