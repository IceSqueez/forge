use forge_form_kit::{TriggerPlatform, build_kind_groups};

#[test]
fn every_registered_trigger_kind_can_be_picked_when_creating_a_trigger() {
    let mut registry = forge_registry::TriggerRegistry::new();
    forge_engine::register_core_triggers(&mut registry).unwrap();
    forge_platform_twitch::register_twitch_triggers(&mut registry).unwrap();
    forge_platform_kick::register_kick_triggers(&mut registry).unwrap();
    forge_platform_youtube::register_youtube_triggers(&mut registry).unwrap();
    forge_obs::register_obs_triggers(&mut registry).unwrap();
    forge_vtube::register_vtube_triggers(&mut registry).unwrap();
    forge_midi::register_midi_triggers(&mut registry).unwrap();
    forge_monobank::register_monobank_triggers(&mut registry).unwrap();

    let (_, picks) = build_kind_groups(&registry, &forge_components::FORGE_DEFAULT);

    let unreachable: Vec<&str> = registry
        .all()
        .map(|descriptor| descriptor.id())
        .filter(|id| !picks.values().any(|picked| picked == id))
        .collect();
    assert_eq!(unreachable, Vec::<&str>::new());
}

#[test]
fn every_registered_trigger_kind_has_a_source_chip() {
    let mut registry = forge_registry::TriggerRegistry::new();
    forge_engine::register_core_triggers(&mut registry).unwrap();
    forge_platform_twitch::register_twitch_triggers(&mut registry).unwrap();
    forge_obs::register_obs_triggers(&mut registry).unwrap();
    forge_vtube::register_vtube_triggers(&mut registry).unwrap();
    forge_midi::register_midi_triggers(&mut registry).unwrap();
    forge_hotkey::register_hotkey_triggers(&mut registry).unwrap();
    forge_platform_youtube::register_youtube_triggers(&mut registry).unwrap();
    forge_platform_kick::register_kick_triggers(&mut registry).unwrap();
    forge_monobank::register_monobank_triggers(&mut registry).unwrap();

    let chipless: Vec<&str> = registry
        .all()
        .map(|descriptor| descriptor.id())
        .filter(|kind_id| TriggerPlatform::from_kind_id(kind_id, &registry).is_none())
        .collect();

    assert!(chipless.is_empty(), "kinds without a chip: {chipless:?}");
}
