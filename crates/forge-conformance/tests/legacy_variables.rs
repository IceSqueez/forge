use forge_conformance::every_registered_trigger;
use forge_registry::{
    ActorRole, ActorSlot, CanonicalCount, CanonicalVariable, TriggerKindDescriptor,
    TriggerVariable, VariableStanding,
};

fn legacy_twins(
    descriptor: &dyn TriggerKindDescriptor,
) -> Vec<(TriggerVariable, CanonicalVariable)> {
    forge_registry::declared_variables(descriptor)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|variable| {
            let canonical = variable.standing.superseded_by()?;
            Some((variable, canonical))
        })
        .collect()
}

fn twin_its_name_describes(legacy: &str) -> Option<CanonicalVariable> {
    let role = [
        ("moderator", ActorRole::Moderator),
        ("gifter", ActorRole::Gifter),
        ("recipient", ActorRole::Recipient),
    ]
    .into_iter()
    .find(|(word, _)| legacy.contains(word))
    .map_or(ActorRole::Principal, |(_, role)| role);
    let actor = |slot| Some(CanonicalVariable::actor(role, slot));
    let ends = |suffixes: &[&str]| suffixes.iter().any(|suffix| legacy.ends_with(suffix));
    if ends(&["tier", "level_name"]) {
        Some(CanonicalVariable::SubTier)
    } else if ends(&["display_name"]) {
        actor(ActorSlot::Name)
    } else if ends(&["login", "username"]) {
        actor(ActorSlot::Login)
    } else if ends(&["message_id"]) {
        Some(CanonicalVariable::MessageId)
    } else if ends(&["id"]) {
        actor(ActorSlot::Id)
    } else if ends(&["bits"]) {
        Some(CanonicalVariable::Count(CanonicalCount::BitsAmount))
    } else if ends(&["viewer_count"]) {
        Some(CanonicalVariable::Count(CanonicalCount::ViewerCount))
    } else if ends(&["count"]) {
        Some(CanonicalVariable::Count(CanonicalCount::GiftCount))
    } else if ends(&["month", "months"]) {
        Some(CanonicalVariable::Count(
            CanonicalCount::SubCumulativeMonths,
        ))
    } else if ends(&["content", "input", "text", "message"]) {
        Some(CanonicalVariable::MessageText)
    } else {
        None
    }
}

#[test]
fn share_kind_and_hint_with_canonical_twin() {
    for descriptor in every_registered_trigger().all() {
        let declarations = forge_registry::declared_variables(descriptor).unwrap_or_default();
        for (legacy, canonical) in legacy_twins(descriptor) {
            let twin = declarations
                .iter()
                .find(|variable| variable.standing == VariableStanding::Canonical(canonical));
            assert_eq!(
                twin.map(|twin| (twin.declared.kind, twin.declared.synthesis.clone())),
                Some((legacy.declared.kind, legacy.declared.synthesis.clone())),
                "'{}' legacy '{}' defers to '{}'",
                descriptor.id(),
                legacy.declared.name,
                canonical.name()
            );
        }
    }
}

#[test]
fn defer_to_canonical_named_by_suffix() {
    for descriptor in every_registered_trigger().all() {
        for (legacy, canonical) in legacy_twins(descriptor) {
            assert_eq!(
                twin_its_name_describes(&legacy.declared.name),
                Some(canonical),
                "'{}' legacy '{}'",
                descriptor.id(),
                legacy.declared.name
            );
        }
    }
}
