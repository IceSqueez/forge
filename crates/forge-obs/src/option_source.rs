use forge_types::MessageCode;
use std::collections::{BTreeMap, HashSet};

use async_trait::async_trait;
use forge_platform_core::{
    BuiltinOptionSource, CollectionFailure, CollectionOutcome, CollectionRevisions, OptionEntry,
    OptionHint, OptionListId, OptionListMetadata, QuickActionFieldValue, SectionIcon,
};

use crate::catalog::{ObsCatalog, icon_for_kind};
use crate::client::ObsClient;
use crate::error::ObsError;
use crate::vocabulary::messages;
use crate::vocabulary::option_lists::{
    INPUT_LIST, PROFILE_LIST, SCENE_COLLECTION_LIST, SCENE_LIST, SOURCE_LIST, TRANSITION_LIST,
};
use crate::vocabulary::picker_keys::{
    AUDIO_INPUT_NAMES, AUDIO_INPUTS, INPUT_NAMES, SCENE_NAMES, SOURCE_NAMES,
};

pub(crate) const SCENE_FIELD: &str = crate::vocabulary::config_keys::SCENE;

const HINT_LIVE: &str = "option_hint_live";
const HINT_ACTIVE: &str = "option_hint_active";
const HINT_VISIBLE: &str = "option_hint_visible";
const HINT_HIDDEN: &str = "option_hint_hidden";

const SCENE_ICON: &str = "layout";
const LIVE_SCENE_ICON: &str = "eye";
const INPUT_ICON: &str = "volume";
const TRANSITION_ICON: &str = "transition-right";
const PROFILE_ICON: &str = "user-cog";
const SCENE_COLLECTION_ICON: &str = "layout-2";

fn listing_failure(error: &ObsError) -> CollectionFailure {
    match error {
        ObsError::NotConnected | ObsError::Connect(_) | ObsError::NotStored => {
            CollectionFailure::NotConnected
        }
        ObsError::Authentication => CollectionFailure::Unauthorized,
        ObsError::Timeout
        | ObsError::Storage(_)
        | ObsError::Protocol(_)
        | ObsError::Payload(_)
        | ObsError::StudioModeInactive
        | ObsError::Request { .. } => CollectionFailure::Transport,
    }
}

fn named_entries(names: Vec<String>, current: Option<&str>, icon: &str) -> Vec<OptionEntry> {
    names
        .into_iter()
        .map(|name| {
            let is_current = current == Some(name.as_str());
            let entry = OptionEntry::new(name.clone(), name).with_icon(SectionIcon::new(icon));
            if is_current {
                entry.with_hint(OptionHint::new(HINT_ACTIVE)).as_current()
            } else {
                entry
            }
        })
        .collect()
}

pub(crate) fn scene_entries(catalog: &ObsCatalog) -> Vec<OptionEntry> {
    let current = catalog.current_scene.as_deref();
    catalog
        .scenes
        .iter()
        .map(|scene| {
            let entry = OptionEntry::new(scene.clone(), scene.clone());
            if current == Some(scene.as_str()) {
                entry
                    .with_icon(SectionIcon::new(LIVE_SCENE_ICON))
                    .with_hint(OptionHint::new(HINT_LIVE))
                    .as_current()
            } else {
                entry.with_icon(SectionIcon::new(SCENE_ICON))
            }
        })
        .collect()
}

fn requested_scene(depends_on_values: &BTreeMap<String, QuickActionFieldValue>) -> Option<&str> {
    match depends_on_values.get(SCENE_FIELD) {
        Some(QuickActionFieldValue::Text(scene)) if !scene.is_empty() => Some(scene.as_str()),
        _ => None,
    }
}

pub(crate) fn source_entries(
    catalog: &ObsCatalog,
    requested: Option<&str>,
) -> CollectionOutcome<Vec<OptionEntry>> {
    let unknown_scene = |message: MessageCode| CollectionFailure::InvalidInput {
        field: Some(SCENE_FIELD.to_owned()),
        message: message.into(),
    };
    let scene = requested
        .or(catalog.current_scene.as_deref())
        .ok_or_else(|| unknown_scene(messages::NO_SCENE_TO_LIST))?;
    if !catalog.scenes.iter().any(|known| known == scene) {
        return Err(unknown_scene(messages::SCENE_NOT_IN_OBS));
    }
    Ok(catalog
        .sources
        .get(scene)
        .map(|infos| {
            infos
                .iter()
                .map(|info| {
                    OptionEntry::new(info.name.clone(), info.name.clone())
                        .with_icon(icon_for_kind(info.kind.as_deref()))
                        .with_hint(OptionHint::new(if info.visible {
                            HINT_VISIBLE
                        } else {
                            HINT_HIDDEN
                        }))
                })
                .collect()
        })
        .unwrap_or_default())
}

pub(crate) fn input_entries(catalog: &ObsCatalog) -> Vec<OptionEntry> {
    named_entries(catalog.audio_inputs.clone(), None, INPUT_ICON)
}

fn name_entries<'a>(names: impl Iterator<Item = &'a String>) -> Vec<OptionEntry> {
    let mut seen = HashSet::new();
    names
        .filter(|name| seen.insert(name.as_str()))
        .map(|name| OptionEntry::new(name.clone(), name.clone()))
        .collect()
}

fn scene_item_names(catalog: &ObsCatalog) -> impl Iterator<Item = &String> {
    catalog
        .scenes
        .iter()
        .filter_map(|scene| catalog.sources.get(scene))
        .flatten()
        .map(|item| &item.name)
}

pub(crate) fn scene_name_entries(catalog: &ObsCatalog) -> Vec<OptionEntry> {
    name_entries(catalog.scenes.iter())
}

pub(crate) fn source_name_entries(catalog: &ObsCatalog) -> Vec<OptionEntry> {
    name_entries(scene_item_names(catalog))
}

pub(crate) fn audio_input_name_entries(catalog: &ObsCatalog) -> Vec<OptionEntry> {
    name_entries(catalog.audio_inputs.iter())
}

pub(crate) fn input_name_entries(catalog: &ObsCatalog) -> Vec<OptionEntry> {
    let inputs = scene_item_names(catalog)
        .filter(|name| !catalog.scenes.contains(name))
        .chain(catalog.audio_inputs.iter());
    name_entries(inputs)
}

impl ObsClient {
    fn read_catalog<T>(&self, read: impl FnOnce(&ObsCatalog) -> T) -> CollectionOutcome<T> {
        if !self.connection_state().is_connected() {
            return Err(CollectionFailure::NotConnected);
        }
        Ok(self.mirror.read(read))
    }

    async fn transition_entries(&self) -> Result<Vec<OptionEntry>, ObsError> {
        let session = self.active_session().await?;
        let list = session
            .request("GetSceneTransitionList", session.obs().transitions().list())
            .await?;
        let current = list.current_scene_transition.map(|id| id.name);
        let names = list.transitions.into_iter().map(|t| t.id.name).collect();
        Ok(named_entries(names, current.as_deref(), TRANSITION_ICON))
    }

    async fn profile_entries(&self) -> Result<Vec<OptionEntry>, ObsError> {
        let session = self.active_session().await?;
        let list = session
            .request("GetProfileList", session.obs().profiles().list())
            .await?;
        Ok(named_entries(
            list.profiles,
            Some(list.current.as_str()),
            PROFILE_ICON,
        ))
    }

    async fn scene_collection_entries(&self) -> Result<Vec<OptionEntry>, ObsError> {
        let session = self.active_session().await?;
        let list = session
            .request(
                "GetSceneCollectionList",
                session.obs().scene_collections().list(),
            )
            .await?;
        Ok(named_entries(
            list.collections,
            Some(list.current.as_str()),
            SCENE_COLLECTION_ICON,
        ))
    }
}

#[async_trait]
impl BuiltinOptionSource for ObsClient {
    fn option_lists(&self) -> Vec<OptionListMetadata> {
        vec![
            OptionListMetadata::new(OptionListId::new(SCENE_LIST)),
            OptionListMetadata::new(OptionListId::new(SOURCE_LIST)).depending_on(SCENE_FIELD),
            OptionListMetadata::new(OptionListId::new(INPUT_LIST)),
            OptionListMetadata::new(OptionListId::new(TRANSITION_LIST)),
            OptionListMetadata::new(OptionListId::new(PROFILE_LIST)),
            OptionListMetadata::new(OptionListId::new(SCENE_COLLECTION_LIST)),
            OptionListMetadata::new(OptionListId::new(SCENE_NAMES)),
            OptionListMetadata::new(OptionListId::new(SOURCE_NAMES)),
            OptionListMetadata::new(OptionListId::new(INPUT_NAMES)),
            OptionListMetadata::new(OptionListId::new(AUDIO_INPUTS)),
            OptionListMetadata::new(OptionListId::new(AUDIO_INPUT_NAMES)),
        ]
    }

    fn revisions(&self) -> CollectionRevisions {
        self.catalog_revisions.options()
    }

    async fn resolve(
        &self,
        list: &OptionListId,
        depends_on_values: &BTreeMap<String, QuickActionFieldValue>,
    ) -> CollectionOutcome<Vec<OptionEntry>> {
        match list.as_str() {
            SCENE_LIST => self.read_catalog(scene_entries),
            SOURCE_LIST => self.read_catalog(|catalog| {
                source_entries(catalog, requested_scene(depends_on_values))
            })?,
            INPUT_LIST => self.read_catalog(input_entries),
            TRANSITION_LIST => self
                .transition_entries()
                .await
                .map_err(|e| listing_failure(&e)),
            PROFILE_LIST => self
                .profile_entries()
                .await
                .map_err(|e| listing_failure(&e)),
            SCENE_COLLECTION_LIST => self
                .scene_collection_entries()
                .await
                .map_err(|e| listing_failure(&e)),
            SCENE_NAMES => self.read_catalog(scene_name_entries),
            SOURCE_NAMES => self.read_catalog(source_name_entries),
            INPUT_NAMES => self.read_catalog(input_name_entries),
            AUDIO_INPUTS | AUDIO_INPUT_NAMES => self.read_catalog(audio_input_name_entries),
            _ => Err(CollectionFailure::NotEligible),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::source::SourceInfo;
    use rstest::rstest;

    fn item(name: &str, visible: bool, kind: Option<&str>) -> SourceInfo {
        SourceInfo {
            name: name.to_owned(),
            visible,
            locked: false,
            audio_db: None,
            kind: kind.map(str::to_owned),
        }
    }

    fn fixture() -> ObsCatalog {
        ObsCatalog {
            scenes: vec![
                "Starting".to_owned(),
                "Gameplay".to_owned(),
                "BRB".to_owned(),
            ],
            current_scene: Some("Gameplay".to_owned()),
            current_preview_scene: Some("BRB".to_owned()),
            sources: HashMap::from([
                (
                    "Gameplay".to_owned(),
                    vec![
                        item("Webcam", true, Some("v4l2_input")),
                        item("Game Capture", false, Some("monitor_capture")),
                        item("Alerts", true, Some("browser_source")),
                    ],
                ),
                (
                    "BRB".to_owned(),
                    vec![item("Logo", false, Some("image_source"))],
                ),
            ]),
            audio_inputs: vec!["Mic/Aux".to_owned(), "Desktop Audio".to_owned()],
            revision: 0,
        }
    }

    fn values(entries: &[OptionEntry]) -> Vec<&str> {
        entries.iter().map(|e| e.value.as_str()).collect()
    }

    fn hint_key(entry: &OptionEntry) -> Option<&'static str> {
        entry.hint.as_ref().map(|h| h.key)
    }

    fn stored_values(entries: &[OptionEntry]) -> Vec<(&str, &str)> {
        entries
            .iter()
            .map(|e| (e.value.as_str(), e.label.as_str()))
            .collect()
    }

    fn studio() -> ObsCatalog {
        ObsCatalog {
            scenes: vec!["Main".to_owned(), "Intro".to_owned(), "Empty".to_owned()],
            sources: HashMap::from([
                (
                    "Main".to_owned(),
                    vec![
                        item("Camera", true, None),
                        item("Intro", true, None),
                        item("Mic", true, None),
                    ],
                ),
                (
                    "Intro".to_owned(),
                    vec![item("Camera", false, None), item("Logo", true, None)],
                ),
                ("Deleted".to_owned(), vec![item("Stale", true, None)]),
            ]),
            audio_inputs: vec!["Mic".to_owned(), "Desktop Audio".to_owned()],
            ..fixture()
        }
    }

    async fn disconnected() -> ObsClient {
        crate::client::tests::stopped_client().await
    }

    fn select_keys(field: &forge_registry::FormField, out: &mut Vec<&'static str>) {
        match field {
            forge_registry::FormField::DynamicSelect { options_key, .. } => out.push(options_key),
            forge_registry::FormField::Optional { inner, .. } => select_keys(inner, out),
            _ => {}
        }
    }

    mod editor_lists {
        use super::*;

        #[rstest]
        #[case::scene_names(scene_name_entries, vec!["Main", "Intro", "Empty"])]
        #[case::source_names(source_name_entries, vec!["Camera", "Intro", "Mic", "Logo"])]
        #[case::audio_input_names(audio_input_name_entries, vec!["Mic", "Desktop Audio"])]
        #[case::input_names(input_name_entries, vec!["Camera", "Mic", "Logo", "Desktop Audio"])]
        fn offer_unique_names_in_first_seen_order(
            #[case] list: fn(&ObsCatalog) -> Vec<OptionEntry>,
            #[case] expected: Vec<&str>,
        ) {
            assert_eq!(values(&list(&studio())), expected);
        }

        #[test]
        fn store_and_show_obs_name() {
            assert_eq!(
                stored_values(&audio_input_name_entries(&studio())),
                [("Mic", "Mic"), ("Desktop Audio", "Desktop Audio")]
            );
        }

        #[tokio::test]
        async fn declare_no_dependency() {
            let editor_keys = [
                SCENE_NAMES,
                SOURCE_NAMES,
                INPUT_NAMES,
                AUDIO_INPUTS,
                AUDIO_INPUT_NAMES,
            ];
            let declared: Vec<OptionListMetadata> = disconnected()
                .await
                .option_lists()
                .into_iter()
                .filter(|list| editor_keys.contains(&list.id.as_str()))
                .collect();

            assert_eq!(declared.len(), editor_keys.len());
            assert!(declared.iter().all(|list| list.depends_on.is_empty()));
        }
    }

    #[tokio::test]
    async fn option_lists_serve_every_declared_picker() {
        let mut sub_actions = forge_registry::SubActionRegistry::new();
        crate::register_obs_sub_actions(&mut sub_actions, crate::SwitchableObsSink::new()).unwrap();
        let mut triggers = forge_registry::TriggerRegistry::new();
        crate::register_obs_triggers(&mut triggers).unwrap();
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
        let served = disconnected().await.option_lists();

        assert!(!declared.is_empty());
        for key in declared {
            assert!(served.iter().any(|list| list.id.as_str() == key), "{key}");
        }
    }

    mod scene_entries {
        use super::*;

        #[test]
        fn keep_obs_order() {
            assert_eq!(
                values(&scene_entries(&fixture())),
                ["Starting", "Gameplay", "BRB"]
            );
        }

        #[test]
        fn mark_only_program_scene_current_with_live_hint() {
            for entry in scene_entries(&fixture()) {
                let live = entry.value == "Gameplay";
                assert_eq!(entry.current, live, "{}: current marker", entry.value);
                assert_eq!(
                    hint_key(&entry),
                    live.then_some(HINT_LIVE),
                    "{}: live hint",
                    entry.value
                );
            }
        }

        #[test]
        fn give_program_scene_distinct_icon() {
            let entries = scene_entries(&fixture());
            let live = entries.iter().find(|e| e.current).unwrap();
            for other in entries.iter().filter(|e| !e.current) {
                assert_ne!(
                    other.icon, live.icon,
                    "{} shares the live icon",
                    other.value
                );
            }
        }

        #[test]
        fn mark_nothing_current_when_no_program_scene() {
            let catalog = ObsCatalog {
                current_scene: None,
                ..fixture()
            };
            assert!(scene_entries(&catalog).iter().all(|e| !e.current));
        }
    }

    mod source_entries {
        use super::*;

        #[test]
        fn list_requested_scene_in_obs_order() {
            let entries = source_entries(&fixture(), Some("Gameplay")).unwrap();
            assert_eq!(values(&entries), ["Webcam", "Game Capture", "Alerts"]);
        }

        #[test]
        fn hint_item_visibility() {
            let entries = source_entries(&fixture(), Some("Gameplay")).unwrap();
            let hints: Vec<(&str, Option<&str>)> = entries
                .iter()
                .map(|e| (e.value.as_str(), hint_key(e)))
                .collect();
            assert_eq!(
                hints,
                [
                    ("Webcam", Some(HINT_VISIBLE)),
                    ("Game Capture", Some(HINT_HIDDEN)),
                    ("Alerts", Some(HINT_VISIBLE)),
                ]
            );
        }

        #[test]
        fn use_catalog_icon_per_input_kind() {
            let catalog = fixture();
            let entries = source_entries(&catalog, Some("Gameplay")).unwrap();
            for (entry, info) in entries.iter().zip(&catalog.sources["Gameplay"]) {
                assert_eq!(
                    entry.icon,
                    Some(icon_for_kind(info.kind.as_deref())),
                    "{}",
                    entry.value
                );
            }
        }

        #[test]
        fn mark_no_item_current() {
            let entries = source_entries(&fixture(), Some("Gameplay")).unwrap();
            assert!(entries.iter().all(|e| !e.current));
        }

        #[test]
        fn list_program_scene_when_none_requested() {
            let catalog = fixture();
            assert_eq!(
                source_entries(&catalog, None).unwrap(),
                source_entries(&catalog, Some("Gameplay")).unwrap()
            );
        }

        #[test]
        fn return_empty_when_scene_has_no_items() {
            assert!(
                source_entries(&fixture(), Some("Starting"))
                    .unwrap()
                    .is_empty()
            );
        }

        #[rstest]
        #[case::unknown_scene(fixture(), Some("Deleted Scene"), messages::SCENE_NOT_IN_OBS)]
        #[case::case_mismatch(fixture(), Some("gameplay"), messages::SCENE_NOT_IN_OBS)]
        #[case::no_program_scene(
            ObsCatalog { current_scene: None, ..fixture() },
            None,
            messages::NO_SCENE_TO_LIST
        )]
        fn fail_on_scene_field_without_echoing_name(
            #[case] catalog: ObsCatalog,
            #[case] requested: Option<&str>,
            #[case] code: MessageCode,
        ) {
            match source_entries(&catalog, requested) {
                Err(CollectionFailure::InvalidInput { field, message }) => {
                    assert_eq!(
                        (field.as_deref(), message.code(), message.args().count()),
                        (Some(SCENE_FIELD), &code, 0)
                    );
                }
                other => panic!("expected InvalidInput, got {other:?}"),
            }
        }
    }

    #[rstest]
    #[case::absent(Vec::new(), None)]
    #[case::empty_text(vec![(SCENE_FIELD, QuickActionFieldValue::Text(String::new()))], None)]
    #[case::text(vec![(SCENE_FIELD, QuickActionFieldValue::Text("BRB".to_owned()))], Some("BRB"))]
    #[case::toggle(vec![(SCENE_FIELD, QuickActionFieldValue::Toggle(true))], None)]
    #[case::other_field(vec![("source", QuickActionFieldValue::Text("BRB".to_owned()))], None)]
    fn requested_scene_reads_non_empty_scene_text(
        #[case] pairs: Vec<(&str, QuickActionFieldValue)>,
        #[case] expected: Option<&str>,
    ) {
        let values: BTreeMap<String, QuickActionFieldValue> =
            pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        assert_eq!(requested_scene(&values), expected);
    }

    #[test]
    fn input_entries_keep_obs_order_without_markers() {
        let entries = input_entries(&fixture());
        assert_eq!(values(&entries), ["Mic/Aux", "Desktop Audio"]);
        assert!(entries.iter().all(|e| !e.current && e.hint.is_none()));
    }

    mod named_entries {
        use super::*;

        #[test]
        fn mark_reported_current_name_active() {
            let names = vec!["Fade".to_owned(), "Cut".to_owned(), "Stinger".to_owned()];
            let entries = named_entries(names, Some("Cut"), TRANSITION_ICON);
            let marked: Vec<(&str, bool, Option<&str>)> = entries
                .iter()
                .map(|e| (e.value.as_str(), e.current, hint_key(e)))
                .collect();
            assert_eq!(
                marked,
                [
                    ("Fade", false, None),
                    ("Cut", true, Some(HINT_ACTIVE)),
                    ("Stinger", false, None),
                ]
            );
        }

        #[test]
        fn mark_nothing_when_current_name_is_unlisted() {
            let names = vec!["Default".to_owned(), "Collab".to_owned()];
            let entries = named_entries(names, Some("Removed"), PROFILE_ICON);
            assert!(entries.iter().all(|e| !e.current));
        }
    }

    #[rstest]
    #[case::not_connected(ObsError::NotConnected, CollectionFailure::NotConnected)]
    #[case::connect(ObsError::Connect("connection refused".to_owned()), CollectionFailure::NotConnected)]
    #[case::authentication(ObsError::Authentication, CollectionFailure::Unauthorized)]
    #[case::timeout(ObsError::Timeout, CollectionFailure::Transport)]
    #[case::protocol(ObsError::Protocol("unexpected frame".to_owned()), CollectionFailure::Transport)]
    #[case::studio_mode_inactive(ObsError::StudioModeInactive, CollectionFailure::Transport)]
    #[case::request(
        ObsError::Request {
            request_type: "GetProfileList".to_owned(),
            message: "internal".to_owned(),
        },
        CollectionFailure::Transport
    )]
    fn listing_failure_maps_obs_error(
        #[case] error: ObsError,
        #[case] expected: CollectionFailure,
    ) {
        assert_eq!(listing_failure(&error), expected);
    }

    mod resolve {
        use super::*;

        #[tokio::test]
        async fn returns_not_connected_for_every_list_when_disconnected() {
            let client = disconnected().await;
            let picked = BTreeMap::from([(
                SCENE_FIELD.to_owned(),
                QuickActionFieldValue::Text("Gameplay".to_owned()),
            )]);
            for list in client.option_lists() {
                for values in [BTreeMap::new(), picked.clone()] {
                    assert_eq!(
                        client.resolve(&list.id, &values).await,
                        Err(CollectionFailure::NotConnected),
                        "{}",
                        list.id.as_str()
                    );
                }
            }
        }

        #[rstest]
        #[case::scenes(SCENE_LIST)]
        #[case::sources(SOURCE_LIST)]
        #[case::inputs(INPUT_LIST)]
        #[tokio::test]
        async fn ignores_stale_mirror_when_disconnected(#[case] list: &str) {
            let client = disconnected().await;
            *client.mirror.write_for_test() = fixture();

            assert_eq!(
                client
                    .resolve(&OptionListId::new(list), &BTreeMap::new())
                    .await,
                Err(CollectionFailure::NotConnected)
            );
        }

        #[rstest]
        #[case::other_obs_list("obs.filters")]
        #[case::uppercase("OBS.SCENES")]
        #[case::trailing_space("obs.scenes ")]
        #[case::foreign_platform("twitch.rewards")]
        #[case::empty("")]
        #[tokio::test]
        async fn returns_not_eligible_for_undeclared_list(#[case] list: &str) {
            assert_eq!(
                disconnected()
                    .await
                    .resolve(&OptionListId::new(list), &BTreeMap::new())
                    .await,
                Err(CollectionFailure::NotEligible)
            );
        }
    }
}
