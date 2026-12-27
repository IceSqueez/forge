use forge_storage::OverlayId;

use crate::documents::inventory::PackInventory;
use crate::documents::model::{PackDocuments, TriggerDocument};
use crate::pack::import_plan::{PackConflict, PackItemKey, PackItemKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DetectedItem {
    pub(crate) key: PackItemKey,
    pub(crate) name: String,
    pub(crate) conflict: PackConflict,
    pub(crate) archived: bool,
}

impl DetectedItem {
    fn new(kind: PackItemKind, id: String, name: &str, conflict: PackConflict) -> Self {
        Self {
            key: PackItemKey { kind, id },
            name: name.to_owned(),
            conflict,
            archived: false,
        }
    }

    fn archived_local(mut self, archived: bool) -> Self {
        self.archived = archived;
        self
    }
}

fn conflict_of(id_matches: bool, name_match: Option<String>) -> PackConflict {
    match (id_matches, name_match) {
        (true, _) => PackConflict::IdMatch,
        (false, Some(local_id)) => PackConflict::NameMatch { local_id },
        (false, None) => PackConflict::Clear,
    }
}

pub(crate) fn detect_conflicts(
    documents: &PackDocuments,
    inventory: &PackInventory,
) -> Vec<DetectedItem> {
    let mut detected = media_items(documents);
    detected.extend(queue_items(documents, inventory));
    detected.extend(script_items(documents, inventory));
    detected.extend(global_items(documents, inventory));
    detected.extend(clip_items(documents, inventory));
    detected.extend(overlay_items(documents, inventory));
    detected.extend(trigger_items(documents, inventory));
    detected.extend(action_items(documents, inventory));
    detected
}

fn media_items(documents: &PackDocuments) -> Vec<DetectedItem> {
    documents
        .media
        .iter()
        .map(|media| {
            DetectedItem::new(
                PackItemKind::Media,
                media.id.clone(),
                &media.label,
                PackConflict::Clear,
            )
        })
        .collect()
}

fn queue_items(documents: &PackDocuments, inventory: &PackInventory) -> Vec<DetectedItem> {
    documents
        .queues
        .iter()
        .map(|queue| {
            let named = inventory
                .queues
                .values()
                .find(|local| local.name == queue.name)
                .map(|local| local.id.to_string());
            DetectedItem::new(
                PackItemKind::Queue,
                queue.id.to_string(),
                &queue.name,
                conflict_of(inventory.queues.contains_key(&queue.id), named),
            )
        })
        .collect()
}

fn script_items(documents: &PackDocuments, inventory: &PackInventory) -> Vec<DetectedItem> {
    documents
        .scripts
        .iter()
        .map(|script| {
            let by_id = inventory.stored_script(script.id);
            let by_name = inventory.stored_script_named(&script.name);
            let archived = by_id
                .as_ref()
                .or(by_name.as_ref())
                .is_some_and(|stored| stored.archived);
            DetectedItem::new(
                PackItemKind::Script,
                script.id.to_string(),
                &script.name,
                conflict_of(
                    by_id.is_some(),
                    by_name.map(|stored| stored.row.id.to_string()),
                ),
            )
            .archived_local(archived)
        })
        .collect()
}

fn global_items(documents: &PackDocuments, inventory: &PackInventory) -> Vec<DetectedItem> {
    documents
        .globals
        .iter()
        .map(|global| {
            let archived = inventory.archived_globals.contains_key(&global.name);
            DetectedItem::new(
                PackItemKind::Global,
                global.name.clone(),
                &global.name,
                conflict_of(
                    archived || inventory.globals.contains_key(&global.name),
                    None,
                ),
            )
            .archived_local(archived)
        })
        .collect()
}

fn clip_items(documents: &PackDocuments, inventory: &PackInventory) -> Vec<DetectedItem> {
    documents
        .clips
        .iter()
        .map(|clip| {
            let named = inventory
                .clips
                .values()
                .find(|local| local.name == clip.name)
                .map(|local| local.id.to_string());
            DetectedItem::new(
                PackItemKind::Clip,
                clip.id.to_string(),
                &clip.name,
                conflict_of(inventory.clips.contains_key(&clip.id), named),
            )
        })
        .collect()
}

fn overlay_items(documents: &PackDocuments, inventory: &PackInventory) -> Vec<DetectedItem> {
    documents
        .overlays
        .iter()
        .map(|overlay| {
            let named = inventory
                .overlays
                .values()
                .find(|local| local.display_name == overlay.display_name)
                .map(|local| local.id.as_str().to_owned());
            let id_matches = inventory
                .overlays
                .contains_key(&OverlayId::new(overlay.id.as_str()));
            DetectedItem::new(
                PackItemKind::Overlay,
                overlay.id.clone(),
                &overlay.display_name,
                conflict_of(id_matches, named),
            )
        })
        .collect()
}

fn trigger_items(documents: &PackDocuments, inventory: &PackInventory) -> Vec<DetectedItem> {
    documents
        .triggers
        .iter()
        .map(|trigger| {
            let archived = inventory.archived_triggers.contains_key(&trigger.id);
            DetectedItem::new(
                PackItemKind::Trigger,
                trigger.id.to_string(),
                &trigger.name,
                conflict_of(
                    archived || inventory.triggers.contains_key(&trigger.id),
                    trigger_name_match(trigger, inventory),
                ),
            )
            .archived_local(archived)
        })
        .collect()
}

fn action_items(documents: &PackDocuments, inventory: &PackInventory) -> Vec<DetectedItem> {
    documents
        .actions
        .iter()
        .map(|action| {
            let named = inventory
                .actions
                .values()
                .find(|local| local.name == action.name)
                .map(|local| local.id.to_string());
            let archived = inventory.archived_actions.contains_key(&action.id);
            DetectedItem::new(
                PackItemKind::Action,
                action.id.to_string(),
                &action.name,
                conflict_of(
                    archived || inventory.actions.contains_key(&action.id),
                    named,
                ),
            )
            .archived_local(archived)
        })
        .collect()
}

fn trigger_name_match(trigger: &TriggerDocument, inventory: &PackInventory) -> Option<String> {
    inventory
        .triggers
        .values()
        .find(|local| {
            local.kind_id == trigger.kind_id
                && local.user_defined == trigger.user_defined
                && (!trigger.user_defined || local.name == trigger.name)
        })
        .map(|local| local.id.to_string())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::documents::model::{
        ActionDocument, ClipDocument, ClipSourceDocument, GlobalDocument, MediaDocument,
        OverlayDocument, QueueDocument, ScriptDocument,
    };
    use crate::test_support::{
        OWNED_TRIGGER, PLAIN_TRIGGER, action, clip, global, no_documents, overlay, queue, script,
        trigger,
    };

    fn only_item(documents: &PackDocuments, inventory: &PackInventory) -> DetectedItem {
        let mut detected = detect_conflicts(documents, inventory);
        assert_eq!(detected.len(), 1);
        detected.remove(0)
    }

    fn conflict_and_archived(item: DetectedItem) -> (PackConflict, bool) {
        (item.conflict, item.archived)
    }

    mod queue {
        use forge_types::Queue;

        use super::*;

        fn same_id(local: &Queue) -> Queue {
            local.clone()
        }

        fn same_id_renamed(local: &Queue) -> Queue {
            Queue {
                name: "Renamed".to_owned(),
                ..local.clone()
            }
        }

        fn same_name(_: &Queue) -> Queue {
            queue("Alerts")
        }

        fn no_match(_: &Queue) -> Queue {
            queue("Elsewhere")
        }

        #[rstest]
        #[case::same_id(same_id, |_: &Queue| PackConflict::IdMatch)]
        #[case::same_id_renamed(same_id_renamed, |_: &Queue| PackConflict::IdMatch)]
        #[case::same_name(same_name, |local: &Queue| PackConflict::NameMatch { local_id: local.id.to_string() })]
        #[case::no_match(no_match, |_: &Queue| PackConflict::Clear)]
        fn detects_conflict(
            #[case] pack_of: fn(&Queue) -> Queue,
            #[case] expected: fn(&Queue) -> PackConflict,
        ) {
            let local = queue("Alerts");
            let mut inventory = PackInventory::default();
            inventory.queues.insert(local.id, local.clone());
            let mut documents = no_documents();
            documents.queues.push(QueueDocument::of(&pack_of(&local)));

            assert_eq!(only_item(&documents, &inventory).conflict, expected(&local));
        }
    }

    mod script {
        use forge_storage::ScriptRecord;

        use super::*;

        struct Local {
            live: ScriptRecord,
            archived: ScriptRecord,
        }

        #[rstest]
        #[case::live_id(|local: &Local| local.live.clone(), |_: &Local| PackConflict::IdMatch, false)]
        #[case::archived_id(|local: &Local| local.archived.clone(), |_: &Local| PackConflict::IdMatch, true)]
        #[case::archived_name(
            |_: &Local| script("archived"),
            |local: &Local| PackConflict::NameMatch { local_id: local.archived.id.to_string() },
            true
        )]
        #[case::no_match(|_: &Local| script("fresh"), |_: &Local| PackConflict::Clear, false)]
        fn detects_conflict(
            #[case] pack_of: fn(&Local) -> ScriptRecord,
            #[case] expected: fn(&Local) -> PackConflict,
            #[case] archived: bool,
        ) {
            let local = Local {
                live: script("live"),
                archived: script("archived"),
            };
            let mut inventory = PackInventory::default();
            inventory
                .scripts
                .insert(local.live.name.clone(), local.live.clone());
            inventory
                .archived_scripts
                .insert(local.archived.name.clone(), local.archived.clone());
            let mut documents = no_documents();
            documents.scripts.push(ScriptDocument::of(&pack_of(&local)));

            assert_eq!(
                conflict_and_archived(only_item(&documents, &inventory)),
                (expected(&local), archived)
            );
        }
    }

    mod global {
        use super::*;

        #[rstest]
        #[case::live("live", PackConflict::IdMatch, false)]
        #[case::archived("old", PackConflict::IdMatch, true)]
        #[case::no_match("fresh", PackConflict::Clear, false)]
        fn detects_conflict_by_name(
            #[case] name: &str,
            #[case] conflict: PackConflict,
            #[case] archived: bool,
        ) {
            let mut inventory = PackInventory::default();
            inventory.globals.insert("live".to_owned(), global("live"));
            inventory
                .archived_globals
                .insert("old".to_owned(), global("old"));
            let mut documents = no_documents();
            documents.globals.push(GlobalDocument::of(&global(name)));

            assert_eq!(
                conflict_and_archived(only_item(&documents, &inventory)),
                (conflict, archived)
            );
        }
    }

    mod trigger {
        use forge_types::TriggerInstance;

        use super::*;

        fn conflict_with(local: &TriggerInstance, pack: &TriggerInstance) -> PackConflict {
            let mut inventory = PackInventory::default();
            inventory.triggers.insert(local.id, local.clone());
            let mut documents = no_documents();
            documents.triggers.push(TriggerDocument::of(pack));
            only_item(&documents, &inventory).conflict
        }

        #[test]
        fn matches_stock_trigger_by_kind_regardless_of_name() {
            let local = trigger(PLAIN_TRIGGER, "Local label", false);

            assert_eq!(
                conflict_with(&local, &trigger(PLAIN_TRIGGER, "Pack label", false)),
                PackConflict::NameMatch {
                    local_id: local.id.to_string()
                }
            );
        }

        #[test]
        fn matches_user_defined_trigger_with_same_name() {
            let local = trigger(PLAIN_TRIGGER, "Mine", true);

            assert_eq!(
                conflict_with(&local, &trigger(PLAIN_TRIGGER, "Mine", true)),
                PackConflict::NameMatch {
                    local_id: local.id.to_string()
                }
            );
        }

        #[test]
        fn reports_clear_for_user_defined_trigger_with_other_name() {
            let local = trigger(PLAIN_TRIGGER, "Mine", true);

            assert_eq!(
                conflict_with(&local, &trigger(PLAIN_TRIGGER, "Other", true)),
                PackConflict::Clear
            );
        }

        #[rstest]
        #[case::different_kind(trigger(OWNED_TRIGGER, "Same", false))]
        #[case::different_authorship(trigger(PLAIN_TRIGGER, "Same", true))]
        fn never_matches_by_name_across(#[case] pack: TriggerInstance) {
            let local = trigger(PLAIN_TRIGGER, "Same", false);

            assert_eq!(conflict_with(&local, &pack), PackConflict::Clear);
        }

        #[test]
        fn reports_id_match_for_archived_trigger() {
            let local = trigger(PLAIN_TRIGGER, "Gone", false);
            let mut inventory = PackInventory::default();
            inventory.archived_triggers.insert(local.id, local.clone());
            let mut documents = no_documents();
            documents.triggers.push(TriggerDocument::of(&local));

            assert_eq!(
                conflict_and_archived(only_item(&documents, &inventory)),
                (PackConflict::IdMatch, true)
            );
        }
    }

    mod action {
        use forge_types::{Action, QueueId, TriggerInstanceId};

        use super::*;

        struct Local {
            queue_id: QueueId,
            live: Action,
            archived: Action,
        }

        #[rstest]
        #[case::live_id(|local: &Local| local.live.clone(), |_: &Local| PackConflict::IdMatch, false)]
        #[case::archived_id(|local: &Local| local.archived.clone(), |_: &Local| PackConflict::IdMatch, true)]
        #[case::same_name(
            |local: &Local| action("live", local.queue_id, Vec::new()),
            |local: &Local| PackConflict::NameMatch { local_id: local.live.id.to_string() },
            false
        )]
        #[case::no_match(
            |local: &Local| action("fresh", local.queue_id, Vec::new()),
            |_: &Local| PackConflict::Clear,
            false
        )]
        fn detects_conflict(
            #[case] pack_of: fn(&Local) -> Action,
            #[case] expected: fn(&Local) -> PackConflict,
            #[case] archived: bool,
        ) {
            let queue_id = QueueId::new();
            let local = Local {
                queue_id,
                live: action("live", queue_id, Vec::new()),
                archived: action("archived", queue_id, Vec::new()),
            };
            let mut inventory = PackInventory::default();
            inventory.actions.insert(local.live.id, local.live.clone());
            inventory
                .archived_actions
                .insert(local.archived.id, local.archived.clone());
            let mut documents = no_documents();
            documents.actions.push(ActionDocument::of(
                &pack_of(&local),
                Vec::<TriggerInstanceId>::new(),
            ));

            assert_eq!(
                conflict_and_archived(only_item(&documents, &inventory)),
                (expected(&local), archived)
            );
        }
    }

    mod clip {
        use forge_storage::StoredClip;

        use super::*;

        #[rstest]
        #[case::same_id(|local: &StoredClip| local.clone(), |_: &StoredClip| PackConflict::IdMatch)]
        #[case::same_name(
            |_: &StoredClip| clip("Ding"),
            |local: &StoredClip| PackConflict::NameMatch { local_id: local.id.to_string() }
        )]
        fn detects_id_then_name_conflict(
            #[case] pack_of: fn(&StoredClip) -> StoredClip,
            #[case] expected: fn(&StoredClip) -> PackConflict,
        ) {
            let local = clip("Ding");
            let mut inventory = PackInventory::default();
            inventory.clips.insert(local.id, local.clone());
            let mut documents = no_documents();
            documents.clips.push(ClipDocument::of(
                &pack_of(&local),
                ClipSourceDocument::Missing,
            ));

            assert_eq!(only_item(&documents, &inventory).conflict, expected(&local));
        }
    }

    mod overlay {
        use forge_storage::OverlayId;

        use super::*;

        #[rstest]
        #[case::same_id("local-overlay", PackConflict::IdMatch)]
        #[case::same_name(
            "pack-overlay",
            PackConflict::NameMatch { local_id: "local-overlay".to_owned() }
        )]
        fn detects_id_then_name_conflict(#[case] pack_id: &str, #[case] expected: PackConflict) {
            let mut inventory = PackInventory::default();
            inventory.overlays.insert(
                OverlayId::new("local-overlay"),
                overlay("local-overlay", "Alert box"),
            );
            let mut documents = no_documents();
            documents.overlays.push(OverlayDocument::of(
                &overlay(pack_id, "Alert box"),
                Vec::new(),
            ));

            assert_eq!(only_item(&documents, &inventory).conflict, expected);
        }
    }

    mod media {
        use forge_storage::MediaFormat;

        use super::*;

        #[test]
        fn never_conflicts() {
            let mut documents = no_documents();
            documents.media.push(MediaDocument {
                id: "blob".to_owned(),
                label: "Ding".to_owned(),
                format: MediaFormat::Ogg,
                file: "media/blob".to_owned(),
            });

            assert_eq!(
                only_item(&documents, &PackInventory::default()).conflict,
                PackConflict::Clear
            );
        }
    }
}
