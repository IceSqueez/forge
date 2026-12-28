#![expect(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]
use std::collections::BTreeMap;

use forge_storage::{ActionRepo, ScriptRecord, ScriptReferences, ScriptRepo, StorageError};
use forge_storage_sqlite::{
    MIGRATIONS, SqliteActionRepo, SqlitePools, SqliteScriptRepo, apply_migrations,
};
use forge_types::{
    Action, ActionId, DEFAULT_QUEUE_ID, ScriptContract, ScriptId, SubActionStep, Variant,
};
use rstest::rstest;
use time::OffsetDateTime;

use crate::common;

const RUN_NAMED: &str = "script.run.named";
const OLD_NAME: &str = "greet";
const NEW_NAME: &str = "welcome";
const VERSION_BEFORE_ARCHIVE: i64 = 54;

struct Db {
    pools: common::Sandboxed<SqlitePools>,
    scripts: SqliteScriptRepo,
    actions: SqliteActionRepo,
}

async fn open_at(version: Option<i64>) -> Db {
    let pools = common::empty_pools().await;
    match version {
        Some(version) => MIGRATIONS
            .run_to(version, pools.writer())
            .await
            .expect("the older schema"),
        None => apply_migrations(pools.writer()).await.expect("migrate"),
    }
    Db {
        scripts: SqliteScriptRepo::new(pools.clone()),
        actions: SqliteActionRepo::new(pools.clone()),
        pools,
    }
}

async fn db() -> Db {
    open_at(None).await
}

fn text(value: &str) -> Variant {
    Variant::String(value.to_owned())
}

fn object(pairs: Vec<(&str, Variant)>) -> Variant {
    Variant::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

fn step(kind_id: &str, pairs: Vec<(&str, Variant)>) -> SubActionStep {
    SubActionStep {
        kind_id: kind_id.to_owned(),
        config: pairs
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect::<BTreeMap<_, _>>(),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }
}

fn runs(name: &str) -> SubActionStep {
    step(RUN_NAMED, vec![("script_name", text(name))])
}

fn nested_runs(name: &str) -> Variant {
    object(vec![
        ("kind_id", text(RUN_NAMED)),
        ("config", object(vec![("script_name", text(name))])),
    ])
}

fn branching_around(name: &str) -> SubActionStep {
    step(
        "core.logic.if_then_else",
        vec![
            ("condition", text("1 == 1")),
            ("then_chain", Variant::Array(vec![nested_runs(name)])),
        ],
    )
}

fn switching_around(name: &str) -> SubActionStep {
    step(
        "core.logic.switch_case",
        vec![(
            "cases",
            Variant::Array(vec![object(vec![
                ("match", text("a")),
                ("chain", Variant::Array(vec![nested_runs(name)])),
            ])]),
        )],
    )
}

fn record(name: &str) -> ScriptRecord {
    let now = OffsetDateTime::now_utc();
    ScriptRecord {
        id: ScriptId::new(),
        name: name.to_owned(),
        body: "let x = 1;".to_owned(),
        contract: ScriptContract::default(),
        enabled: true,
        created_at: now,
        last_modified: now,
    }
}

fn field<'a>(value: &'a Variant, key: &str) -> &'a Variant {
    value.as_object().unwrap().get(key).unwrap()
}

fn first(value: &Variant) -> &Variant {
    value.as_array().unwrap().first().unwrap()
}

fn named_in(value: &Variant) -> &str {
    field(field(value, "config"), "script_name")
        .as_str()
        .unwrap()
}

impl Db {
    async fn with_script(&self, name: &str) -> ScriptId {
        let r = record(name);
        self.scripts.save(r.clone()).await.unwrap();
        r.id
    }

    async fn with_action(&self, name: &str, steps: Vec<SubActionStep>) -> ActionId {
        let action = Action {
            sub_actions: steps,
            ..common::action_named(name, DEFAULT_QUEUE_ID)
        };
        self.actions.save(&action).await.unwrap();
        action.id
    }

    async fn steps_of(&self, id: ActionId) -> Vec<SubActionStep> {
        self.actions.get(id).await.unwrap().unwrap().sub_actions
    }

    async fn top_level_name(&self, id: ActionId) -> String {
        self.steps_of(id).await[0]
            .config
            .get("script_name")
            .and_then(Variant::as_str)
            .unwrap()
            .to_owned()
    }

    async fn names(&self) -> (Vec<String>, Vec<String>) {
        let names = |records: Vec<ScriptRecord>| records.into_iter().map(|r| r.name).collect();
        (
            names(self.scripts.list().await.unwrap()),
            names(self.scripts.list_archived_scripts().await.unwrap()),
        )
    }
}

fn action_names(references: &ScriptReferences) -> (Vec<String>, Vec<String>) {
    let names = |list: &[forge_storage::ScriptReferrer]| {
        let mut names: Vec<_> = list.iter().map(|r| r.action_name.clone()).collect();
        names.sort();
        names
    };
    (names(&references.literal), names(&references.templated))
}

#[derive(Debug, PartialEq, Clone, Copy)]
enum Refusal {
    Invalid,
    Taken,
    Missing,
    Other,
}

fn refusal(result: Result<ScriptReferences, StorageError>) -> Refusal {
    match result {
        Err(StorageError::ValidationFailed { .. }) => Refusal::Invalid,
        Err(StorageError::NameCollision { .. }) => Refusal::Taken,
        Err(StorageError::NotFound { .. }) => Refusal::Missing,
        _ => Refusal::Other,
    }
}

#[derive(Clone, Copy)]
enum Placement {
    TopLevel,
    IfBranch,
    SwitchCase,
}

fn placed(placement: Placement, name: &str) -> SubActionStep {
    match placement {
        Placement::TopLevel => runs(name),
        Placement::IfBranch => branching_around(name),
        Placement::SwitchCase => switching_around(name),
    }
}

fn placed_name(placement: Placement, step: &SubActionStep) -> String {
    let named = match placement {
        Placement::TopLevel => step.config.get("script_name").and_then(Variant::as_str),
        Placement::IfBranch => Some(named_in(first(step.config.get("then_chain").unwrap()))),
        Placement::SwitchCase => Some(named_in(first(field(
            first(step.config.get("cases").unwrap()),
            "chain",
        )))),
    };
    named.unwrap().to_owned()
}

#[derive(Clone, Copy)]
enum RenameTarget {
    Live,
    Archived,
    Unknown,
}

struct RefusalFixture {
    db: Db,
    live: ScriptId,
    shelved: ScriptId,
    greeter: ActionId,
}

async fn refusal_fixture() -> RefusalFixture {
    let db = db().await;
    let live = db.with_script(OLD_NAME).await;
    db.with_script("taken").await;
    let shelved = db.with_script("shelved").await;
    assert!(db.scripts.archive_script(shelved).await.unwrap());
    let greeter = db.with_action("Greeter", vec![runs(OLD_NAME)]).await;
    RefusalFixture {
        db,
        live,
        shelved,
        greeter,
    }
}

impl RefusalFixture {
    fn id_of(&self, target: RenameTarget) -> ScriptId {
        match target {
            RenameTarget::Live => self.live,
            RenameTarget::Archived => self.shelved,
            RenameTarget::Unknown => ScriptId::new(),
        }
    }
}

struct RenameReport {
    db: Db,
    references: ScriptReferences,
    picker: ActionId,
    other: ActionId,
}

async fn renamed_among_templated_and_other() -> RenameReport {
    let db = db().await;
    let id = db.with_script(OLD_NAME).await;
    db.with_script("other").await;
    db.with_action("Greeter", vec![runs(OLD_NAME)]).await;
    let picker = db.with_action("Picker", vec![runs("%pick%")]).await;
    let other = db.with_action("Other", vec![runs("other")]).await;

    let references = db.scripts.rename_cascading(id, NEW_NAME).await.unwrap();
    RenameReport {
        db,
        references,
        picker,
        other,
    }
}

struct ArchivedRename {
    db: Db,
    references: ScriptReferences,
    shelved: ActionId,
}

async fn renamed_with_archived_referrer() -> ArchivedRename {
    let db = db().await;
    let id = db.with_script(OLD_NAME).await;
    let shelved = db.with_action("Shelved", vec![runs(OLD_NAME)]).await;
    assert!(db.actions.archive(shelved).await.unwrap());

    let references = db.scripts.rename_cascading(id, NEW_NAME).await.unwrap();
    ArchivedRename {
        db,
        references,
        shelved,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LiveRead {
    Get,
    GetByName,
    ListEnabled,
    List,
}

impl Db {
    async fn visible_to(&self, read: LiveRead, id: ScriptId) -> bool {
        match read {
            LiveRead::Get => self.scripts.get(id).await.unwrap().is_some(),
            LiveRead::GetByName => self.scripts.get_by_name(OLD_NAME).await.unwrap().is_some(),
            LiveRead::ListEnabled => self
                .scripts
                .list_enabled()
                .await
                .unwrap()
                .iter()
                .any(|r| r.id == id),
            LiveRead::List => self
                .scripts
                .list()
                .await
                .unwrap()
                .iter()
                .any(|r| r.id == id),
        }
    }
}

#[derive(Clone, Copy)]
enum ArchiveState {
    Unknown,
    Live,
    Archived,
    Restored,
}

async fn script_in(db: &Db, state: ArchiveState) -> ScriptId {
    if matches!(state, ArchiveState::Unknown) {
        return ScriptId::new();
    }
    let id = db.with_script(OLD_NAME).await;
    if matches!(state, ArchiveState::Archived | ArchiveState::Restored) {
        assert!(db.scripts.archive_script(id).await.unwrap());
    }
    if matches!(state, ArchiveState::Restored) {
        assert!(db.scripts.restore_script(id).await.unwrap());
    }
    id
}

async fn upgraded_script() -> (Db, ScriptId) {
    let db = open_at(Some(VERSION_BEFORE_ARCHIVE)).await;
    let id = ScriptId::new();
    sqlx::query(
        "INSERT INTO scripts (id, name, body, contract_json, enabled, created_at, last_modified) \
         VALUES (?, ?, 'let x = 1;', ?, 1, 0, 0)",
    )
    .bind(id.to_string())
    .bind(OLD_NAME)
    .bind(serde_json::to_string(&ScriptContract::default()).unwrap())
    .execute(db.pools.writer())
    .await
    .expect("a script row in the older schema");

    apply_migrations(db.pools.writer()).await.expect("upgrade");
    (db, id)
}

mod script_rename {
    use super::*;

    #[rstest]
    #[case::top_level(Placement::TopLevel)]
    #[case::if_branch(Placement::IfBranch)]
    #[case::switch_case(Placement::SwitchCase)]
    #[tokio::test]
    async fn rewrites_literal_name(#[case] placement: Placement) {
        let db = db().await;
        let id = db.with_script(OLD_NAME).await;
        let greeter = db
            .with_action("Greeter", vec![placed(placement, OLD_NAME)])
            .await;

        db.scripts.rename_cascading(id, NEW_NAME).await.unwrap();

        let steps = db.steps_of(greeter).await;
        assert_eq!(placed_name(placement, &steps[0]), NEW_NAME);
    }

    #[tokio::test]
    async fn renames_script_record() {
        let report = renamed_among_templated_and_other().await;

        assert_eq!(report.db.names().await.0, ["other", NEW_NAME]);
    }

    #[tokio::test]
    async fn keeps_templated_step() {
        let report = renamed_among_templated_and_other().await;

        assert_eq!(report.db.top_level_name(report.picker).await, "%pick%");
    }

    #[tokio::test]
    async fn keeps_other_script_step() {
        let report = renamed_among_templated_and_other().await;

        assert_eq!(report.db.top_level_name(report.other).await, "other");
    }

    #[tokio::test]
    async fn reports_referrers_by_kind() {
        let report = renamed_among_templated_and_other().await;

        assert_eq!(
            action_names(&report.references),
            (vec!["Greeter".to_owned()], vec!["Picker".to_owned()])
        );
    }

    #[tokio::test]
    async fn rewrites_archived_action() {
        let renamed = renamed_with_archived_referrer().await;
        assert!(renamed.db.actions.restore(renamed.shelved).await.unwrap());

        assert_eq!(renamed.db.top_level_name(renamed.shelved).await, NEW_NAME);
    }

    #[tokio::test]
    async fn omits_archived_action_from_report() {
        let renamed = renamed_with_archived_referrer().await;

        assert_eq!(renamed.references, ScriptReferences::default());
    }

    #[tokio::test]
    async fn same_name_changes_nothing() {
        let db = db().await;
        let id = db.with_script(OLD_NAME).await;
        db.with_action("Greeter", vec![runs(OLD_NAME)]).await;

        let references = db.scripts.rename_cascading(id, OLD_NAME).await.unwrap();

        assert_eq!(
            (references, db.names().await.0),
            (ScriptReferences::default(), vec![OLD_NAME.to_owned()])
        );
    }

    #[rstest]
    #[case::blank(RenameTarget::Live, "   ", Refusal::Invalid)]
    #[case::taken(RenameTarget::Live, "taken", Refusal::Taken)]
    #[case::archived_name(RenameTarget::Live, "shelved", Refusal::Taken)]
    #[case::archived_script(RenameTarget::Archived, NEW_NAME, Refusal::Missing)]
    #[case::unknown(RenameTarget::Unknown, NEW_NAME, Refusal::Missing)]
    #[tokio::test]
    async fn refuses_rename(
        #[case] target: RenameTarget,
        #[case] name: &str,
        #[case] expected: Refusal,
    ) {
        let fixture = refusal_fixture().await;

        let outcome = refusal(
            fixture
                .db
                .scripts
                .rename_cascading(fixture.id_of(target), name)
                .await,
        );

        assert_eq!(outcome, expected);
    }

    #[rstest]
    #[case::blank(RenameTarget::Live, "   ")]
    #[case::taken(RenameTarget::Live, "taken")]
    #[case::unknown(RenameTarget::Unknown, NEW_NAME)]
    #[tokio::test]
    async fn refusal_changes_nothing(#[case] target: RenameTarget, #[case] name: &str) {
        let fixture = refusal_fixture().await;
        let before = fixture.db.names().await;

        fixture
            .db
            .scripts
            .rename_cascading(fixture.id_of(target), name)
            .await
            .unwrap_err();

        assert_eq!(
            (
                fixture.db.names().await,
                fixture.db.top_level_name(fixture.greeter).await
            ),
            (before, OLD_NAME.to_owned())
        );
    }

    #[tokio::test]
    async fn referrers_lists_live_actions_at_any_depth() {
        let db = db().await;
        db.with_script(OLD_NAME).await;
        db.with_action("Greeter", vec![switching_around(OLD_NAME)])
            .await;
        db.with_action("Picker", vec![branching_around("%pick%")])
            .await;
        db.with_action("Other", vec![runs("other")]).await;
        let shelved = db.with_action("Shelved", vec![runs(OLD_NAME)]).await;
        assert!(db.actions.archive(shelved).await.unwrap());

        let references = db.scripts.referrers(OLD_NAME).await.unwrap();

        assert_eq!(
            action_names(&references),
            (vec!["Greeter".to_owned()], vec!["Picker".to_owned()])
        );
    }
}

mod script_archive {
    use super::*;

    #[tokio::test]
    async fn save_refuses_archived_name() {
        let db = db().await;
        let shelved = db.with_script(OLD_NAME).await;
        assert!(db.scripts.archive_script(shelved).await.unwrap());

        let saved = db.scripts.save(record(OLD_NAME)).await;

        assert!(
            matches!(&saved, Err(StorageError::NameCollision { name }) if name == OLD_NAME),
            "{saved:?}"
        );
    }

    #[tokio::test]
    async fn hides_archived_script_from() {
        let db = db().await;
        let id = db.with_script(OLD_NAME).await;

        assert!(db.scripts.archive_script(id).await.unwrap());

        let mut seen = Vec::new();
        for read in [
            LiveRead::Get,
            LiveRead::GetByName,
            LiveRead::ListEnabled,
            LiveRead::List,
        ] {
            seen.push((read, db.visible_to(read, id).await));
        }

        assert_eq!(
            seen,
            [
                LiveRead::Get,
                LiveRead::GetByName,
                LiveRead::ListEnabled,
                LiveRead::List
            ]
            .map(|read| (read, false))
        );
    }

    #[tokio::test]
    async fn lists_archived_script_among_archived() {
        let db = db().await;
        let id = db.with_script(OLD_NAME).await;
        db.with_script("other").await;

        assert!(db.scripts.archive_script(id).await.unwrap());

        assert_eq!(db.names().await.1, [OLD_NAME]);
    }

    #[rstest]
    #[case::unknown(ArchiveState::Unknown, false)]
    #[case::live(ArchiveState::Live, true)]
    #[case::already_archived(ArchiveState::Archived, false)]
    #[tokio::test]
    async fn archive_reports_move(#[case] state: ArchiveState, #[case] expected: bool) {
        let db = db().await;
        let id = script_in(&db, state).await;

        assert_eq!(db.scripts.archive_script(id).await.unwrap(), expected);
    }

    #[rstest]
    #[case::unknown(ArchiveState::Unknown, false)]
    #[case::never_archived(ArchiveState::Live, false)]
    #[case::archived(ArchiveState::Archived, true)]
    #[case::already_live(ArchiveState::Restored, false)]
    #[tokio::test]
    async fn restore_reports_move(#[case] state: ArchiveState, #[case] expected: bool) {
        let db = db().await;
        let id = script_in(&db, state).await;

        assert_eq!(db.scripts.restore_script(id).await.unwrap(), expected);
    }

    #[tokio::test]
    async fn restore_makes_script_readable_by_name() {
        let db = db().await;
        let id = script_in(&db, ArchiveState::Restored).await;

        let found = db
            .scripts
            .get_by_name(OLD_NAME)
            .await
            .unwrap()
            .map(|r| r.id);

        assert_eq!(found, Some(id));
    }

    #[tokio::test]
    async fn upgrade_keeps_existing_script_live() {
        let (db, id) = upgraded_script().await;

        let live = db.scripts.get(id).await.unwrap().map(|r| r.name);

        assert_eq!(live.as_deref(), Some(OLD_NAME));
    }

    #[tokio::test]
    async fn upgrade_keeps_existing_script_archivable() {
        let (db, id) = upgraded_script().await;

        assert!(db.scripts.archive_script(id).await.unwrap());
    }
}
