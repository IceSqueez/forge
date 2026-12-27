use forge_storage::DataProvider;
use std::collections::BTreeMap;

use forge_types::{SubActionStep, Variant};

use crate::common;
use common::{action_named, default_queue_id, setup};

#[tokio::test]
async fn save_round_trips_action_with_sub_actions() {
    let backend = setup().await;
    let queue_id = default_queue_id(&backend).await;
    let mut action = action_named("with_sub", queue_id);
    action.sub_actions = vec![SubActionStep {
        kind_id: "core.log.write".to_owned(),
        config: BTreeMap::from([
            ("level".to_owned(), Variant::String("info".to_owned())),
            ("message".to_owned(), Variant::String("hello".to_owned())),
        ]),
        enabled: true,
        continue_on_error: false,
        condition: None,
        label: None,
    }];
    backend.action_repo().save(&action).await.expect("save");

    let got = backend.action_repo().get(action.id).await.expect("get");

    assert_eq!(got, Some(action));
}
