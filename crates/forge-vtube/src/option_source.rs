use std::collections::BTreeMap;

use async_trait::async_trait;
use forge_platform_core::{
    BuiltinOptionSource, CollectionFailure, CollectionOutcome, CollectionRevisions, OptionEntry,
    OptionHint, OptionListId, OptionListMetadata, QuickActionFieldValue, SectionIcon,
};
use serde_json::{Value, json};

use crate::catalog::{VTubeChoice, choice};
use crate::client::VTubeClient;
use crate::content::ContentSnapshot;
use crate::error::VTubeError;
use crate::vocabulary::option_lists::{
    EXPRESSION_LIST, HOTKEY_LIST, ITEM_FILE_LIST, ITEM_INSTANCE_LIST, MODEL_LIST,
};
use crate::vocabulary::picker_keys::{EXPRESSION_FILES, HOTKEY_IDS, MODEL_IDS};
use crate::vts::message_type::ITEM_LIST_REQUEST;
use crate::vts::protocol::check_response;

const HINT_LOADED: &str = "option_hint_loaded";
const HINT_ACTIVE: &str = "option_hint_active";

const MODEL_ICON: &str = "user-square";
const HOTKEY_ICON: &str = "keyboard";
const EXPRESSION_ICON: &str = "mood-smile";
const ITEM_FILE_ICON: &str = "photo";
const ITEM_INSTANCE_ICON: &str = "confetti";

fn listing_failure(error: &VTubeError) -> CollectionFailure {
    match error {
        VTubeError::NotConnected
        | VTubeError::NotStored
        | VTubeError::Connect { .. }
        | VTubeError::ApiDisabled => CollectionFailure::NotConnected,
        VTubeError::TokenDenied | VTubeError::TokenTimeout | VTubeError::TokenRejected => {
            CollectionFailure::Unauthorized
        }
        VTubeError::Timeout
        | VTubeError::Request { .. }
        | VTubeError::Rejected { .. }
        | VTubeError::Json(_)
        | VTubeError::Credentials(_) => CollectionFailure::Transport,
    }
}

fn marked_entry(choice: VTubeChoice, icon: &str, marker: Option<&'static str>) -> OptionEntry {
    let entry = OptionEntry::new(choice.value, choice.label).with_icon(SectionIcon::new(icon));
    match marker {
        Some(hint) => entry.with_hint(OptionHint::new(hint)).as_current(),
        None => entry,
    }
}

pub(crate) fn model_entries(snapshot: &ContentSnapshot) -> Vec<OptionEntry> {
    let loaded = snapshot.current_model_id.as_deref();
    snapshot
        .models
        .iter()
        .filter_map(|model| {
            let marker = (loaded == Some(model.id.as_str())).then_some(HINT_LOADED);
            choice(&model.id, &model.name).map(|c| marked_entry(c, MODEL_ICON, marker))
        })
        .collect()
}

pub(crate) fn hotkey_entries(snapshot: &ContentSnapshot) -> Vec<OptionEntry> {
    snapshot
        .hotkeys
        .iter()
        .filter_map(|hotkey| {
            choice(&hotkey.id, &hotkey.name).map(|c| marked_entry(c, HOTKEY_ICON, None))
        })
        .collect()
}

pub(crate) fn expression_entries(snapshot: &ContentSnapshot) -> Vec<OptionEntry> {
    snapshot
        .expressions
        .iter()
        .filter_map(|expression| {
            let marker = expression.active.then_some(HINT_ACTIVE);
            choice(&expression.file, &expression.name)
                .map(|c| marked_entry(c, EXPRESSION_ICON, marker))
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ItemLists {
    files: Vec<OptionEntry>,
    instances: Vec<OptionEntry>,
}

fn rows<'a>(data: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    data[key]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}

pub(crate) fn item_lists(data: &Value) -> ItemLists {
    let files = rows(data, "availableItemFiles")
        .filter_map(|row| {
            let in_scene = row["loadedCount"].as_u64().unwrap_or_default() > 0;
            let name = text(row, "fileName");
            choice(name, name).map(|c| {
                let entry =
                    OptionEntry::new(c.value, c.label).with_icon(SectionIcon::new(ITEM_FILE_ICON));
                if in_scene {
                    entry.with_hint(OptionHint::new(HINT_LOADED))
                } else {
                    entry
                }
            })
        })
        .collect();
    let instances = rows(data, "itemInstancesInScene")
        .filter_map(|row| {
            choice(text(row, "instanceID"), text(row, "fileName"))
                .map(|c| marked_entry(c, ITEM_INSTANCE_ICON, None))
        })
        .collect();
    ItemLists { files, instances }
}

impl VTubeClient {
    fn read_content<T>(&self, read: impl FnOnce(&ContentSnapshot) -> T) -> CollectionOutcome<T> {
        if !self.connection_state().is_connected() {
            return Err(CollectionFailure::NotConnected);
        }
        self.content
            .state
            .read()
            .map(|snapshot| read(&snapshot))
            .map_err(|_| CollectionFailure::Transport)
    }

    async fn fetch_item_lists(&self) -> CollectionOutcome<ItemLists> {
        let data = json!({
            "includeAvailableSpots": false,
            "includeItemInstancesInScene": true,
            "includeAvailableItemFiles": true,
        });
        let response = self
            .send_json_request(ITEM_LIST_REQUEST, data)
            .await
            .map_err(|e| listing_failure(&e))?;
        check_response(&response).map_err(|e| listing_failure(&e))?;
        Ok(item_lists(&response))
    }
}

#[async_trait]
impl BuiltinOptionSource for VTubeClient {
    fn option_lists(&self) -> Vec<OptionListMetadata> {
        [
            MODEL_LIST,
            HOTKEY_LIST,
            EXPRESSION_LIST,
            ITEM_FILE_LIST,
            ITEM_INSTANCE_LIST,
            MODEL_IDS,
            HOTKEY_IDS,
            EXPRESSION_FILES,
        ]
        .into_iter()
        .map(|id| OptionListMetadata::new(OptionListId::new(id)))
        .collect()
    }

    fn revisions(&self) -> CollectionRevisions {
        self.catalog_signal().revisions()
    }

    async fn resolve(
        &self,
        list: &OptionListId,
        _: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<Vec<OptionEntry>> {
        match list.as_str() {
            MODEL_LIST | MODEL_IDS => self.read_content(model_entries),
            HOTKEY_LIST | HOTKEY_IDS => self.read_content(hotkey_entries),
            EXPRESSION_LIST | EXPRESSION_FILES => self.read_content(expression_entries),
            ITEM_FILE_LIST => self.fetch_item_lists().await.map(|lists| lists.files),
            ITEM_INSTANCE_LIST => self.fetch_item_lists().await.map(|lists| lists.instances),
            _ => Err(CollectionFailure::NotEligible),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use forge_events::ConnectionState;
    use forge_platform_core::RevisionWait;
    use rstest::rstest;
    use tokio::sync::mpsc;

    use super::*;
    use crate::client::tests::stopped_client;
    use crate::client::tests::{CapturingPublisher, FakeVts, stored_token_creds};
    use crate::content::{ExpressionItem, HotkeyItem, ModelItem};
    use crate::vts::request::PendingRequest;

    const HANG_GUARD: Duration = Duration::from_secs(30);

    fn snapshot() -> ContentSnapshot {
        ContentSnapshot {
            models: vec![
                ModelItem {
                    id: "m-akari".to_owned(),
                    name: "Akari".to_owned(),
                },
                ModelItem {
                    id: "m-hiyori".to_owned(),
                    name: "Hiyori".to_owned(),
                },
            ],
            current_model_id: Some("m-hiyori".to_owned()),
            hotkeys: vec![
                HotkeyItem {
                    id: "h-wave".to_owned(),
                    name: "Wave".to_owned(),
                },
                HotkeyItem {
                    id: "h-spin".to_owned(),
                    name: "Spin".to_owned(),
                },
            ],
            expressions: vec![
                ExpressionItem {
                    name: "Blush".to_owned(),
                    file: "blush.exp3.json".to_owned(),
                    active: true,
                },
                ExpressionItem {
                    name: "Wink".to_owned(),
                    file: "wink.exp3.json".to_owned(),
                    active: false,
                },
                ExpressionItem {
                    name: "Tears".to_owned(),
                    file: "tears.exp3.json".to_owned(),
                    active: true,
                },
            ],
            ..ContentSnapshot::default()
        }
    }

    fn item_list_response() -> Value {
        json!({
            "itemsInSceneCount": 2,
            "availableItemFiles": [
                { "fileName": "hat.png", "type": "PNG", "loadedCount": 1 },
                { "fileName": "confetti.gif", "type": "GIF", "loadedCount": 0 },
                { "fileName": "cake.png", "type": "PNG" },
                { "fileName": "sign.png", "type": "PNG", "loadedCount": 2 }
            ],
            "itemInstancesInScene": [
                { "instanceID": "i-01", "fileName": "hat.png", "order": 1 },
                { "instanceID": "i-02", "fileName": "sign.png", "order": 2 },
                { "instanceID": "i-03", "fileName": "", "order": 3 }
            ]
        })
    }

    type Row = (String, String, bool, Option<&'static str>);

    fn rows_of(entries: &[OptionEntry]) -> Vec<Row> {
        entries
            .iter()
            .map(|e| {
                (
                    e.value.clone(),
                    e.label.clone(),
                    e.current,
                    e.hint.as_ref().map(|h| h.key),
                )
            })
            .collect()
    }

    fn row(value: &str, label: &str, current: bool, hint: Option<&'static str>) -> Row {
        (value.to_owned(), label.to_owned(), current, hint)
    }

    mod model_entries {
        use super::*;

        #[test]
        fn mark_only_loaded_model_current() {
            assert_eq!(
                rows_of(&model_entries(&snapshot())),
                [
                    row("m-akari", "Akari", false, None),
                    row("m-hiyori", "Hiyori", true, Some(HINT_LOADED)),
                ]
            );
        }

        #[rstest]
        #[case::none(None)]
        #[case::deleted_id(Some("m-deleted"))]
        #[case::empty_id(Some(""))]
        fn mark_nothing_when_no_listed_model_loaded(#[case] loaded: Option<&str>) {
            let snap = ContentSnapshot {
                current_model_id: loaded.map(str::to_owned),
                ..snapshot()
            };

            assert!(
                model_entries(&snap)
                    .iter()
                    .all(|e| !e.current && e.hint.is_none())
            );
        }
    }

    mod hotkey_entries {
        use super::*;

        #[test]
        fn offer_id_under_name_without_marker() {
            assert_eq!(
                rows_of(&hotkey_entries(&snapshot())),
                [
                    row("h-wave", "Wave", false, None),
                    row("h-spin", "Spin", false, None),
                ]
            );
        }
    }

    mod expression_entries {
        use super::*;

        #[test]
        fn mark_active_expressions_current() {
            assert_eq!(
                rows_of(&expression_entries(&snapshot())),
                [
                    row("blush.exp3.json", "Blush", true, Some(HINT_ACTIVE)),
                    row("wink.exp3.json", "Wink", false, None),
                    row("tears.exp3.json", "Tears", true, Some(HINT_ACTIVE)),
                ]
            );
        }
    }

    mod item_lists {
        use super::*;

        #[test]
        fn files_hint_scene_files_without_marking_current() {
            assert_eq!(
                rows_of(&item_lists(&item_list_response()).files),
                [
                    row("hat.png", "hat.png", false, Some(HINT_LOADED)),
                    row("confetti.gif", "confetti.gif", false, None),
                    row("cake.png", "cake.png", false, None),
                    row("sign.png", "sign.png", false, Some(HINT_LOADED)),
                ]
            );
        }

        #[test]
        fn instances_offer_id_under_file_name() {
            assert_eq!(
                rows_of(&item_lists(&item_list_response()).instances),
                [
                    row("i-01", "hat.png", false, None),
                    row("i-02", "sign.png", false, None),
                    row("i-03", "i-03", false, None),
                ]
            );
        }

        #[rstest]
        #[case::empty_object(json!({}))]
        #[case::count_only(json!({ "itemsInSceneCount": 0 }))]
        #[case::wrong_types(json!({ "availableItemFiles": null, "itemInstancesInScene": "none" }))]
        fn are_empty_without_arrays(#[case] data: Value) {
            assert_eq!(item_lists(&data), ItemLists::default());
        }
    }

    mod listing_failure {
        use super::*;

        #[rstest]
        #[case::not_connected(VTubeError::NotConnected, CollectionFailure::NotConnected)]
        #[case::connect(
            VTubeError::Connect {
                message: crate::vocabulary::messages::connect_refused(),
                detail: "connection refused".to_owned(),
            },
            CollectionFailure::NotConnected
        )]
        #[case::api_disabled(VTubeError::ApiDisabled, CollectionFailure::NotConnected)]
        #[case::token_denied(VTubeError::TokenDenied, CollectionFailure::Unauthorized)]
        #[case::token_timeout(VTubeError::TokenTimeout, CollectionFailure::Unauthorized)]
        #[case::token_rejected(VTubeError::TokenRejected, CollectionFailure::Unauthorized)]
        #[case::timeout(VTubeError::Timeout, CollectionFailure::Transport)]
        #[case::request(
            VTubeError::Request { message: "socket reset".to_owned() },
            CollectionFailure::Transport
        )]
        #[case::rejected(
            VTubeError::Rejected { error_id: 8, message: "no model loaded".to_owned() },
            CollectionFailure::Transport
        )]
        #[case::json(
            VTubeError::Json(serde_json::from_str::<Value>("{").unwrap_err()),
            CollectionFailure::Transport
        )]
        fn maps_vtube_error(#[case] error: VTubeError, #[case] expected: CollectionFailure) {
            assert_eq!(listing_failure(&error), expected);
        }
    }

    async fn connected_client() -> (VTubeClient, mpsc::UnboundedReceiver<PendingRequest>) {
        let client = stopped_client().await;
        let (tx, rx) = mpsc::unbounded_channel();
        *client.req_tx.try_lock().unwrap() = tx;
        client.state.store(ConnectionState::Connected);
        (client, rx)
    }

    async fn resolve(client: &VTubeClient, list: &str) -> CollectionOutcome<Vec<OptionEntry>> {
        client
            .resolve(&OptionListId::new(list), &BTreeMap::new())
            .await
    }

    fn select_keys(field: &forge_registry::FormField, out: &mut Vec<&'static str>) {
        match field {
            forge_registry::FormField::DynamicSelect { options_key, .. } => out.push(options_key),
            forge_registry::FormField::Optional { inner, .. } => select_keys(inner, out),
            _ => {}
        }
    }

    fn answer_item_lists(
        mut requests: mpsc::UnboundedReceiver<PendingRequest>,
        reply: Value,
    ) -> mpsc::UnboundedReceiver<Value> {
        let (seen_tx, seen) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(request) = requests.recv().await {
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the receiver may already be gone"
                )]
                let _ = seen_tx.send(serde_json::from_str(&request.payload).unwrap());
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "the receiver may already be gone"
                )]
                let _ = request.respond_to.send(reply.clone());
            }
        });
        seen
    }

    async fn bumped(revisions: &mut CollectionRevisions) -> bool {
        tokio::time::timeout(HANG_GUARD, revisions.changed())
            .await
            .is_ok_and(|wait| wait == RevisionWait::Changed)
    }

    mod resolve {
        use super::*;

        #[tokio::test]
        async fn returns_not_connected_for_every_declared_list_when_disconnected() {
            let client = stopped_client().await;
            for list in client.option_lists() {
                assert_eq!(
                    client.resolve(&list.id, &BTreeMap::new()).await,
                    Err(CollectionFailure::NotConnected),
                    "{}",
                    list.id.as_str()
                );
            }
        }

        #[rstest]
        #[case::models(MODEL_LIST)]
        #[case::hotkeys(HOTKEY_LIST)]
        #[case::expressions(EXPRESSION_LIST)]
        #[case::model_ids(MODEL_IDS)]
        #[case::hotkey_ids(HOTKEY_IDS)]
        #[case::expression_files(EXPRESSION_FILES)]
        #[tokio::test]
        async fn ignores_stale_mirror_when_disconnected(#[case] list: &str) {
            let client = stopped_client().await;
            *client.content.state.write().unwrap() = snapshot();

            assert_eq!(
                resolve(&client, list).await,
                Err(CollectionFailure::NotConnected)
            );
        }

        #[rstest]
        #[case::unknown_vtube_list("vtube.items")]
        #[case::uppercase("VTUBE.MODELS")]
        #[case::trailing_space("vtube.models ")]
        #[case::foreign_list("obs.scenes")]
        #[case::empty("")]
        #[tokio::test]
        async fn returns_not_eligible_for_undeclared_list(#[case] list: &str) {
            let (client, _requests) = connected_client().await;

            assert_eq!(
                resolve(&client, list).await,
                Err(CollectionFailure::NotEligible)
            );
        }

        #[rstest]
        #[case::models(MODEL_LIST, model_entries)]
        #[case::hotkeys(HOTKEY_LIST, hotkey_entries)]
        #[case::expressions(EXPRESSION_LIST, expression_entries)]
        #[case::model_ids(MODEL_IDS, model_entries)]
        #[case::hotkey_ids(HOTKEY_IDS, hotkey_entries)]
        #[case::expression_files(EXPRESSION_FILES, expression_entries)]
        #[tokio::test]
        async fn serves_mirror_list_from_snapshot_when_connected(
            #[case] list: &str,
            #[case] entries: fn(&ContentSnapshot) -> Vec<OptionEntry>,
        ) {
            let (client, _requests) = connected_client().await;
            *client.content.state.write().unwrap() = snapshot();

            assert_eq!(resolve(&client, list).await, Ok(entries(&snapshot())));
        }

        #[rstest]
        #[case::files(ITEM_FILE_LIST)]
        #[case::instances(ITEM_INSTANCE_LIST)]
        #[tokio::test]
        async fn asks_for_files_with_instances_in_item_list_request(#[case] list: &str) {
            let (client, requests) = connected_client().await;
            let mut seen = answer_item_lists(requests, item_list_response());

            resolve(&client, list).await.unwrap();

            let request = seen.recv().await.unwrap();
            assert_eq!(
                (&request["messageType"], &request["data"]),
                (
                    &json!("ItemListRequest"),
                    &json!({
                        "includeAvailableSpots": false,
                        "includeItemInstancesInScene": true,
                        "includeAvailableItemFiles": true,
                    })
                )
            );
        }

        #[rstest]
        #[case::files(ITEM_FILE_LIST)]
        #[case::instances(ITEM_INSTANCE_LIST)]
        #[tokio::test]
        async fn sends_one_request_per_item_list(#[case] list: &str) {
            let (client, requests) = connected_client().await;
            let mut seen = answer_item_lists(requests, item_list_response());

            resolve(&client, list).await.unwrap();
            drop(client);

            seen.recv().await.unwrap();
            assert!(seen.recv().await.is_none());
        }

        #[tokio::test]
        async fn feeds_files_with_instances_from_one_response() {
            let (client, requests) = connected_client().await;
            let _seen = answer_item_lists(requests, item_list_response());
            let values = |entries: Vec<OptionEntry>| -> Vec<String> {
                entries.into_iter().map(|e| e.value).collect()
            };

            let files = values(resolve(&client, ITEM_FILE_LIST).await.unwrap());
            let instances = values(resolve(&client, ITEM_INSTANCE_LIST).await.unwrap());

            assert_eq!(
                (files, instances),
                (
                    vec![
                        "hat.png".to_owned(),
                        "confetti.gif".to_owned(),
                        "cake.png".to_owned(),
                        "sign.png".to_owned(),
                    ],
                    vec!["i-01".to_owned(), "i-02".to_owned(), "i-03".to_owned()],
                )
            );
        }

        #[rstest]
        #[case::files(ITEM_FILE_LIST)]
        #[case::instances(ITEM_INSTANCE_LIST)]
        #[tokio::test]
        async fn returns_transport_when_item_list_rejected(#[case] list: &str) {
            let (client, requests) = connected_client().await;
            let _seen = answer_item_lists(
                requests,
                json!({ "errorID": 8, "message": "item list unavailable" }),
            );

            assert_eq!(
                resolve(&client, list).await,
                Err(CollectionFailure::Transport)
            );
        }

        #[rstest]
        #[case::files(ITEM_FILE_LIST)]
        #[case::instances(ITEM_INSTANCE_LIST)]
        #[tokio::test]
        async fn returns_not_connected_when_request_channel_closed(#[case] list: &str) {
            let (client, requests) = connected_client().await;
            drop(requests);

            assert_eq!(
                resolve(&client, list).await,
                Err(CollectionFailure::NotConnected)
            );
        }
    }

    mod option_lists {
        use super::*;

        #[tokio::test]
        async fn serve_every_picker_declared_in_forms() {
            let mut sub_actions = forge_registry::SubActionRegistry::new();
            crate::register_vtube_sub_actions(&mut sub_actions, crate::SwitchableVTubeSink::new())
                .unwrap();
            let mut triggers = forge_registry::TriggerRegistry::new();
            crate::register_vtube_triggers(&mut triggers).unwrap();
            let mut declared = Vec::new();
            for runner in sub_actions.all() {
                for field in runner.config_fields() {
                    select_keys(&field, &mut declared);
                }
            }
            for descriptor in triggers.all() {
                for field in descriptor.config_fields() {
                    select_keys(&field, &mut declared);
                }
            }
            let served = stopped_client().await.option_lists();

            assert!(!declared.is_empty());
            for key in declared {
                assert!(served.iter().any(|list| list.id.as_str() == key), "{key}");
            }
        }
    }

    mod option_revision {
        use super::*;

        async fn connected_session() -> (
            VTubeClient,
            CollectionRevisions,
            crate::client::tests::PeerTx,
        ) {
            let mut fake = FakeVts::bind().await;
            let client = fake.connect(&CapturingPublisher::shared(), &stored_token_creds());
            let mut revisions = client.revisions();
            let (peer, _) = fake.logged_in_conn().await.answer_all_except(|_| false);
            assert!(
                bumped(&mut revisions).await,
                "connect never moved the revision"
            );
            (client, revisions, peer)
        }

        #[tokio::test]
        async fn moves_on_connect() {
            let mut fake = FakeVts::bind().await;
            let client = fake.connect(&CapturingPublisher::shared(), &stored_token_creds());
            let mut revisions = client.revisions();
            let _peer = fake.logged_in_conn().await.answer_all_except(|_| false);

            assert!(bumped(&mut revisions).await);
        }

        #[tokio::test]
        async fn moves_on_item_added() {
            let (_client, mut revisions, peer) = connected_session().await;

            peer.event(
                "ItemEvent",
                json!({
                    "itemEventType": "Added",
                    "itemInstanceID": "i-09",
                    "itemFileName": "hat.png",
                    "itemPosition": { "x": 0.0, "y": 0.0 }
                }),
            );

            assert!(bumped(&mut revisions).await);
        }

        #[tokio::test]
        async fn moves_on_session_loss() {
            let (_client, mut revisions, peer) = connected_session().await;

            peer.close();

            assert!(bumped(&mut revisions).await);
        }
    }
}
