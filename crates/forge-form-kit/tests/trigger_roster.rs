mod every_registered_trigger_kind {
    use forge_conformance::every_registered_trigger;
    use forge_form_kit::{TriggerPlatform, build_kind_groups};

    #[test]
    fn is_pickable_in_kind_picker() {
        let registry = every_registered_trigger();

        let (_, picks) = build_kind_groups(&registry, &forge_components::FORGE_DEFAULT);

        let unreachable: Vec<&str> = registry
            .all()
            .map(|descriptor| descriptor.id())
            .filter(|id| !picks.values().any(|picked| picked == id))
            .collect();
        assert_eq!(unreachable, Vec::<&str>::new());
    }

    #[test]
    fn has_source_chip() {
        let registry = every_registered_trigger();

        let chipless: Vec<&str> = registry
            .all()
            .map(|descriptor| descriptor.id())
            .filter(|kind_id| TriggerPlatform::from_kind_id(kind_id, &registry).is_none())
            .collect();

        assert!(chipless.is_empty(), "kinds without a chip: {chipless:?}");
    }

    #[test]
    fn carries_search_text_as_card_keywords() {
        let registry = every_registered_trigger();

        let (groups, _) = build_kind_groups(&registry, &forge_components::FORGE_DEFAULT);

        let carried: std::collections::HashMap<String, String> = groups
            .iter()
            .flat_map(|group| group.items.iter())
            .map(|item| (item.id.to_string(), item.keywords.to_string()))
            .collect();
        let mismatched: Vec<&str> = registry
            .all()
            .filter(|descriptor| {
                carried
                    .get(&format!("kind-{}", descriptor.id()))
                    .map(String::as_str)
                    != Some(descriptor.search_text())
            })
            .map(|descriptor| descriptor.id())
            .collect();
        assert_eq!(mismatched, Vec::<&str>::new());
    }
}
