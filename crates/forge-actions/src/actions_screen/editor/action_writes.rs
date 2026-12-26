use super::*;
use crate::actions_screen::tree::next_list_read;
use forge_types::ExecutionMode;
use forge_ui_base::RepoFailure;

#[derive(Clone)]
pub(in crate::actions_screen) struct ActionSettings {
    pub(crate) name: String,
    pub(crate) group: Option<String>,
    pub(crate) queue_id: QueueId,
    pub(crate) enabled: bool,
    pub(crate) concurrent: bool,
    pub(crate) bypass_pause: bool,
    pub(crate) execution_mode: ExecutionMode,
    pub(crate) description: Option<String>,
}

#[derive(Clone)]
pub(in crate::actions_screen) enum ActionWrite {
    Create(Action),
    Settings(ActionSettings),
    SetEnabled(bool),
    Rename(String),
    SetChain {
        path: Vec<nav::NavFrame>,
        chain: Vec<nav::ChainItem>,
    },
    InsertStep {
        path: Vec<nav::NavFrame>,
        owners: Vec<String>,
        index: usize,
        item: nav::ChainItem,
    },
    Duplicate {
        new_id: ActionId,
        copy_suffix: String,
    },
    Archive {
        name: String,
    },
    ArchiveInBulk {
        batch: u64,
    },
    Restore,
}

impl ActionWrite {
    pub(in crate::actions_screen) fn duplicate_copy() -> Self {
        Self::Duplicate {
            new_id: ActionId::new(),
            copy_suffix: tr!("actions_duplicate_name_suffix"),
        }
    }

    fn is_edit(&self) -> bool {
        matches!(
            self,
            Self::Settings(_)
                | Self::SetEnabled(_)
                | Self::Rename(_)
                | Self::SetChain { .. }
                | Self::InsertStep { .. }
        )
    }
}

enum WriteEffect {
    Select(ActionId),
    ArchiveUndo {
        name: String,
    },
    BulkArchived {
        batch: u64,
        archived: Result<(), RepoFailure>,
    },
}

#[derive(Default)]
pub(super) struct ActionWriteQueue {
    running: bool,
    pending: Vec<ActionWrite>,
    latest: Option<Action>,
}

enum ActionWriteError {
    MissingAction,
    MissingChain,
    Storage(RepoFailure),
}

impl ActionWriteError {
    fn storage(error: StorageError) -> Self {
        Self::Storage(error.into())
    }

    fn failure(&self) -> RepoFailure {
        match self {
            Self::MissingAction => RepoFailure::action_gone(),
            Self::MissingChain => RepoFailure::steps_gone(),
            Self::Storage(failure) => failure.clone(),
        }
    }
}

struct WriteBatchOutcome {
    effects: Vec<WriteEffect>,
    errors: Vec<ActionWriteError>,
    saved: Option<Action>,
    list_read: u64,
    listed: Result<Vec<Action>, RepoFailure>,
}

fn apply_action_edit(action: &mut Action, write: &ActionWrite) -> bool {
    match write {
        ActionWrite::Settings(settings) => {
            action.name = settings.name.clone();
            action.group = settings.group.clone();
            action.queue_id = settings.queue_id;
            action.enabled = settings.enabled;
            action.concurrent = settings.concurrent;
            action.bypass_pause = settings.bypass_pause;
            action.execution_mode = settings.execution_mode;
            action.description = settings.description.clone();
            true
        }
        ActionWrite::SetEnabled(enabled) => {
            action.enabled = *enabled;
            true
        }
        ActionWrite::Rename(name) => {
            action.name = name.clone();
            true
        }
        ActionWrite::SetChain { path, chain } => {
            nav::set_chain(&mut action.sub_actions, path, chain)
        }
        ActionWrite::InsertStep {
            path,
            owners,
            index,
            item,
        } => nav::insert_item(&mut action.sub_actions, path, owners, *index, item),
        ActionWrite::Create(_)
        | ActionWrite::Duplicate { .. }
        | ActionWrite::Archive { .. }
        | ActionWrite::ArchiveInBulk { .. }
        | ActionWrite::Restore => false,
    }
}

async fn stored_action(repo: &dyn ActionRepo, id: ActionId) -> Result<Action, ActionWriteError> {
    repo.get(id)
        .await
        .map_err(ActionWriteError::storage)?
        .ok_or(ActionWriteError::MissingAction)
}

async fn perform_operation(
    repo: &dyn ActionRepo,
    id: ActionId,
    write: ActionWrite,
) -> Result<Option<WriteEffect>, ActionWriteError> {
    match write {
        ActionWrite::Create(action) => {
            repo.save(&action)
                .await
                .map_err(ActionWriteError::storage)?;
            Ok(Some(WriteEffect::Select(action.id)))
        }
        ActionWrite::Duplicate {
            new_id,
            copy_suffix,
        } => {
            let source = stored_action(repo, id).await?;
            let new_name = format!("{} {copy_suffix}", source.name);
            repo.duplicate(id, new_id, &new_name)
                .await
                .map_err(ActionWriteError::storage)?;
            Ok(None)
        }
        ActionWrite::Archive { name } => {
            repo.archive(id).await.map_err(ActionWriteError::storage)?;
            Ok(Some(WriteEffect::ArchiveUndo { name }))
        }
        ActionWrite::ArchiveInBulk { batch } => {
            let archived = repo
                .archive(id)
                .await
                .map(drop)
                .map_err(|error| ActionWriteError::storage(error).failure());
            Ok(Some(WriteEffect::BulkArchived { batch, archived }))
        }
        ActionWrite::Restore => {
            repo.restore(id).await.map_err(ActionWriteError::storage)?;
            Ok(None)
        }
        ActionWrite::Settings(_)
        | ActionWrite::SetEnabled(_)
        | ActionWrite::Rename(_)
        | ActionWrite::SetChain { .. }
        | ActionWrite::InsertStep { .. } => Ok(None),
    }
}

struct EditBatch {
    working: Option<Action>,
    dirty: bool,
    save_failed: bool,
}

impl EditBatch {
    async fn apply(
        &mut self,
        repo: &dyn ActionRepo,
        id: ActionId,
        write: &ActionWrite,
    ) -> Result<(), ActionWriteError> {
        if self.working.is_none() {
            self.working = Some(stored_action(repo, id).await?);
        }
        let Some(action) = self.working.as_mut() else {
            return Err(ActionWriteError::MissingAction);
        };
        if !apply_action_edit(action, write) {
            return Err(ActionWriteError::MissingChain);
        }
        self.dirty = true;
        Ok(())
    }

    async fn flush(&mut self, repo: &dyn ActionRepo) -> Result<(), ActionWriteError> {
        if !self.dirty {
            return Ok(());
        }
        self.dirty = false;
        let Some(action) = self.working.as_ref() else {
            return Ok(());
        };
        let saved = repo.save(action).await.map_err(ActionWriteError::storage);
        if saved.is_err() {
            self.save_failed = true;
        }
        saved
    }
}

async fn perform_writes(
    repo: Arc<dyn ActionRepo>,
    id: ActionId,
    latest: Option<Action>,
    writes: Vec<ActionWrite>,
    list_reads: Arc<AtomicU64>,
) -> WriteBatchOutcome {
    let mut effects = Vec::new();
    let mut errors = Vec::new();
    let mut batch = EditBatch {
        working: latest,
        dirty: false,
        save_failed: false,
    };
    let mut settings_changed = false;
    for write in writes {
        if write.is_edit() {
            settings_changed |= matches!(write, ActionWrite::Settings(_));
            if let Err(message) = batch.apply(&*repo, id, &write).await {
                errors.push(message);
            }
            continue;
        }
        if let Err(message) = batch.flush(&*repo).await {
            errors.push(message);
        }
        if let ActionWrite::Create(action) = &write {
            batch.working = Some(action.clone());
        }
        match perform_operation(&*repo, id, write).await {
            Ok(effect) => effects.extend(effect),
            Err(message) => errors.push(message),
        }
    }
    if let Err(message) = batch.flush(&*repo).await {
        errors.push(message);
    }
    if settings_changed {
        effects.push(WriteEffect::Select(id));
    }
    let list_read = next_list_read(&list_reads);
    let listed = repo.list().await.map_err(RepoFailure::from);
    WriteBatchOutcome {
        effects,
        errors,
        saved: batch.working.filter(|_| !batch.save_failed),
        list_read,
        listed,
    }
}

impl ActionEditor {
    fn settled_against_known_action(
        &self,
        id: ActionId,
        write: ActionWrite,
    ) -> Option<ActionWrite> {
        let ActionWrite::InsertStep {
            path,
            owners,
            index,
            item,
        } = &write
        else {
            return Some(write);
        };
        let shown = self
            .detail
            .as_ref()
            .filter(|detail| detail.action.id == id)
            .map(|detail| &detail.action);
        let Some(known) = shown.or_else(|| self.latest_written_action(id)) else {
            return Some(write);
        };
        let mut steps = known.sub_actions.clone();
        nav::insert_item(&mut steps, path, owners, *index, item).then(|| ActionWrite::SetChain {
            path: path.clone(),
            chain: nav::resolve_chain(&steps, path),
        })
    }

    pub(in crate::actions_screen) fn write_action(
        &mut self,
        id: ActionId,
        write: ActionWrite,
        cx: &mut Context<Self>,
    ) {
        let Some(write) = self.settled_against_known_action(id, write) else {
            on_repo_error(&RepoFailure::steps_gone(), cx);
            return;
        };
        let mut shown: Option<Action> = None;
        if let Some(detail) = self.detail.as_mut()
            && detail.action.id == id
        {
            if apply_action_edit(&mut detail.action, &write) {
                shown = Some(detail.action.clone());
            } else if write.is_edit() {
                return;
            }
        }
        let is_new = !self.action_writes.contains_key(&id);
        let queue = self.action_writes.entry(id).or_default();
        match (queue.latest.as_mut(), &write) {
            (_, ActionWrite::Create(action)) => queue.latest = Some(action.clone()),
            (Some(latest), _) => {
                apply_action_edit(latest, &write);
            }
            (None, _) if is_new => queue.latest = shown,
            (None, _) => {}
        }
        queue.pending.push(write);
        if self.detail.as_ref().is_some_and(|d| d.action.id == id) {
            self.sync_case_fields(cx);
            self.recompute_step_health();
        }
        self.run_action_writes(id, cx);
        cx.notify();
    }

    pub(super) fn has_pending_action_writes(&self, id: ActionId) -> bool {
        self.action_writes.contains_key(&id)
    }

    pub(super) fn latest_written_action(&self, id: ActionId) -> Option<&Action> {
        self.action_writes.get(&id)?.latest.as_ref()
    }

    fn raise_undo_toast(&self, id: ActionId, name: String, cx: &mut Context<Self>) {
        let view = cx.entity();
        let message = tr!("actions_deleted_toast", name = name.as_str());
        cx.push_undo_toast(message, move |_window, app: &mut App| {
            view.update(app, |this, cx| {
                this.write_action(id, ActionWrite::Restore, cx)
            });
        });
    }

    fn run_action_writes(&mut self, id: ActionId, cx: &mut Context<Self>) {
        let Some(queue) = self.action_writes.get_mut(&id) else {
            return;
        };
        if queue.running || queue.pending.is_empty() {
            return;
        }
        queue.running = true;
        let writes = std::mem::take(&mut queue.pending);
        let latest = queue.latest.clone();
        let repo = Arc::clone(&self.deps.action_repo);
        let list_reads = Arc::clone(&self.list_reads);
        forge_ui_base::run_async(
            &self.deps.rt_handle,
            perform_writes(repo, id, latest, writes, list_reads),
            move |this, outcome, cx| this.finish_action_writes(id, outcome, cx),
            cx,
        );
    }

    fn finish_action_writes(
        &mut self,
        id: ActionId,
        outcome: WriteBatchOutcome,
        cx: &mut Context<Self>,
    ) {
        let save_failed = outcome.saved.is_none();
        let drained = match self.action_writes.get_mut(&id) {
            Some(queue) => {
                queue.running = false;
                if save_failed {
                    queue.latest = None;
                } else if queue.latest.is_none() {
                    queue.latest = outcome.saved;
                }
                queue.pending.is_empty()
            }
            None => true,
        };
        if drained {
            self.action_writes.remove(&id);
        }
        for error in &outcome.errors {
            on_repo_error(&error.failure(), cx);
        }
        for effect in outcome.effects {
            match effect {
                WriteEffect::Select(new_id) => cx.emit(ActionEditorEvent::SelectAction(new_id)),
                WriteEffect::ArchiveUndo { name } => self.raise_undo_toast(id, name, cx),
                WriteEffect::BulkArchived { batch, archived } => {
                    self.settle_bulk_archive(batch, id, archived, cx)
                }
            }
        }
        if drained {
            cx.emit(ActionEditorEvent::ListRead {
                list_read: outcome.list_read,
                listed: outcome.listed,
            });
        } else {
            self.run_action_writes(id, cx);
        }
        cx.notify();
    }
}
