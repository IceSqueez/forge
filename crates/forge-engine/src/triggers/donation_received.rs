use forge_events::{
    DONATION_PROVIDER_CONFIG_KEY, DONATION_RECEIVED_KIND, DonationReceived, Event, EventSource,
    TypedEvent,
};
use forge_registry::{
    ActorIdentity, ActorRole, EventFilter, FormField, KindPlatformContract, LoginSlot,
    SourcedActor, TriggerCatalogEntry, TriggerCategory, TriggerKindDescriptor, TriggerVariables,
};
use forge_registry::{ChatEventKind, DONATION_PROVIDER_OPTIONS_KEY};
use forge_types::{DeclaredVariable, TriggerConfig, UserText, Variant, VariantKind};

use crate::engine_messages;

pub struct DonationReceivedDescriptor;

impl TriggerCatalogEntry for DonationReceivedDescriptor {
    fn category(&self) -> TriggerCategory {
        TriggerCategory::Donations
    }

    fn label(&self) -> &str {
        "Donation received"
    }

    fn summary(&self) -> &str {
        "Fires when a donation arrives through a connected donation service"
    }

    fn search_text(&self) -> &str {
        "donation donate tip money amount currency support donor"
    }

    fn icon_name(&self) -> &str {
        "currency-dollar"
    }
}

impl TriggerKindDescriptor for DonationReceivedDescriptor {
    fn id(&self) -> &str {
        DONATION_RECEIVED_KIND
    }

    fn chat_event(&self) -> Option<ChatEventKind> {
        Some(ChatEventKind::Donation)
    }

    fn platform_contract(&self) -> KindPlatformContract {
        KindPlatformContract::Universal
    }

    fn service_filter_field(&self) -> Option<&'static str> {
        Some(DONATION_PROVIDER_CONFIG_KEY)
    }

    fn config_fields(&self) -> Vec<FormField> {
        vec![FormField::Optional {
            key: DONATION_PROVIDER_CONFIG_KEY,
            label: "Donation service (leave empty to match any)",
            inner: Box::new(FormField::DynamicSelect {
                key: DONATION_PROVIDER_CONFIG_KEY,
                label: "Donation service",
                options_key: DONATION_PROVIDER_OPTIONS_KEY,
            }),
        }]
    }

    fn condition_display(&self, config: &TriggerConfig) -> UserText {
        configured_provider(config).map_or_else(
            || engine_messages::CONDITION_ANY_DONATION_SERVICE.into(),
            |provider| engine_messages::condition_donation_service(provider).into(),
        )
    }

    fn event_filter(&self) -> EventFilter {
        EventFilter {
            source: Some(EventSource::Donation),
            kind_prefix: Some(DONATION_RECEIVED_KIND.to_owned()),
        }
    }

    fn matches_trigger(&self, config: &TriggerConfig, event: &Event) -> bool {
        let Some(donation) = DonationReceived::from_event(event) else {
            return false;
        };
        configured_provider(config).is_none_or(|provider| provider == donation.provider.as_str())
    }

    fn variables(&self) -> Option<TriggerVariables> {
        Some(
            TriggerVariables::new()
                .sourced_actor(ActorRole::Principal, LoginSlot::PlatformHasNone, donor)
                .message_text(|event| {
                    DonationReceived::from_event(event)
                        .and_then(|donation| donation.message)
                        .unwrap_or_default()
                })
                .money(|event| {
                    DonationReceived::from_event(event).map(|donation| donation.amount())
                })
                .event_specific(
                    declared("donation_provider", VariantKind::String),
                    |event| {
                        Variant::String(
                            DonationReceived::from_event(event)
                                .map(|donation| donation.provider.as_str().to_owned())
                                .unwrap_or_default(),
                        )
                    },
                )
                .event_specific(declared("donation_id", VariantKind::String), |event| {
                    Variant::String(
                        DonationReceived::from_event(event)
                            .map(|donation| donation.donation_id)
                            .unwrap_or_default(),
                    )
                })
                .event_specific(declared("donor_visibility", VariantKind::String), |event| {
                    Variant::String(
                        DonationReceived::from_event(event)
                            .map(|donation| donation.donor_visibility.as_str().to_owned())
                            .unwrap_or_default(),
                    )
                })
                .event_specific(declared("donation_is_test", VariantKind::Bool), |event| {
                    Variant::Bool(
                        DonationReceived::from_event(event)
                            .is_some_and(|donation| donation.is_test),
                    )
                })
                .event_specific(declared("donated_at", VariantKind::Datetime), |event| {
                    Variant::Datetime(
                        DonationReceived::from_event(event)
                            .map_or(event.timestamp, |donation| donation.occurred_at),
                    )
                }),
        )
    }
}

fn configured_provider(config: &TriggerConfig) -> Option<&str> {
    config
        .get(DONATION_PROVIDER_CONFIG_KEY)
        .and_then(Variant::as_str)
        .map(str::trim)
        .filter(|provider| !provider.is_empty())
}

fn donor(event: &Event) -> SourcedActor {
    let donation = DonationReceived::from_event(event);
    SourcedActor {
        identity: ActorIdentity {
            id: String::new(),
            display_name: donation
                .as_ref()
                .map(|donation| donation.donor_name.clone())
                .unwrap_or_default(),
            login: None,
        },
        source: donation
            .map(|donation| donation.provider.as_str().to_owned())
            .unwrap_or_default(),
    }
}

fn declared(name: &str, kind: VariantKind) -> DeclaredVariable {
    DeclaredVariable {
        name: name.to_owned(),
        kind,
        synthesis: None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use forge_types::{CurrencyCode, Donation, DonationOrigin, Donor, IntegrationId, MoneyAmount};
    use rstest::rstest;
    use time::OffsetDateTime;

    use super::*;

    const PLACEHOLDER: &str = "Anonymous donor";

    fn occurred_at() -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(1_790_000_000).unwrap()
    }

    fn donation_event(provider: &'static str, origin: DonationOrigin) -> Event {
        let donation = Donation {
            provider: IntegrationId::from_static(provider),
            donation_id: "d-42".to_owned(),
            donor: Donor::Named("Alice".to_owned()),
            message: Some("keep it up".to_owned()),
            amount: MoneyAmount::from_micros(12_500_000, CurrencyCode::parse("UAH").unwrap()),
            occurred_at: occurred_at(),
            origin,
        };
        DonationReceived::announce(&donation, PLACEHOLDER)
            .unwrap()
            .into_event(EventSource::Donation, None)
    }

    fn provider_config(provider: Option<&str>) -> TriggerConfig {
        let mut config = TriggerConfig::new();
        if let Some(provider) = provider {
            config.insert(
                DONATION_PROVIDER_CONFIG_KEY.to_owned(),
                Variant::String(provider.to_owned()),
            );
        }
        config
    }

    fn strings(pairs: &[(&str, &str)]) -> BTreeMap<String, Variant> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), Variant::String((*value).to_owned())))
            .collect()
    }

    mod matches_trigger {
        use super::*;

        #[rstest]
        #[case::absent_filter(None, true)]
        #[case::empty_filter(Some(""), true)]
        #[case::blank_filter(Some("   "), true)]
        #[case::named_provider(Some("donatello"), true)]
        #[case::padded_named_provider(Some(" donatello "), true)]
        #[case::other_provider(Some("monobank"), false)]
        fn follows_provider_filter(#[case] configured: Option<&str>, #[case] matches: bool) {
            let event = donation_event("donatello", DonationOrigin::Live);

            assert_eq!(
                DonationReceivedDescriptor.matches_trigger(&provider_config(configured), &event),
                matches
            );
        }

        #[test]
        fn rejects_non_donation_kind_without_provider_filter() {
            let event = Event::new(
                EventSource::Donation,
                "donation.refunded",
                donation_event("donatello", DonationOrigin::Live).payload,
            );

            assert!(!DonationReceivedDescriptor.matches_trigger(&provider_config(None), &event));
        }
    }

    mod variables {
        use super::*;

        fn arg_snapshot(event: &Event) -> BTreeMap<String, Variant> {
            DonationReceivedDescriptor
                .variables()
                .unwrap()
                .arg_stack(event)
                .snapshot()
        }

        #[test]
        fn publishes_every_declared_variable_from_payload() {
            let event = donation_event("donatello", DonationOrigin::Test);

            let mut expected = strings(&[
                ("user_id", ""),
                ("user_name", "Alice"),
                ("user_platform", "donatello"),
                ("message_text", "keep it up"),
                ("currency", "UAH"),
                ("amount_formatted", "\u{20b4}12.50"),
                ("donation_provider", "donatello"),
                ("donation_id", "d-42"),
                ("donor_visibility", "named"),
            ]);
            expected.insert("amount_micros".to_owned(), Variant::Int(12_500_000));
            expected.insert("amount".to_owned(), Variant::Float(12.5));
            expected.insert("donation_is_test".to_owned(), Variant::Bool(true));
            expected.insert("donated_at".to_owned(), Variant::Datetime(occurred_at()));
            assert_eq!(arg_snapshot(&event), expected);
        }

        #[test]
        fn publishes_empty_values_with_event_time_for_corrupt_payload() {
            let event = Event::new(
                EventSource::Donation,
                DONATION_RECEIVED_KIND,
                serde_json::json!({ "provider": "donatello" }),
            );

            let mut expected = strings(&[
                ("user_id", ""),
                ("user_name", ""),
                ("user_platform", ""),
                ("message_text", ""),
                ("currency", ""),
                ("amount_formatted", ""),
                ("donation_provider", ""),
                ("donation_id", ""),
                ("donor_visibility", ""),
            ]);
            expected.insert("amount_micros".to_owned(), Variant::Int(0));
            expected.insert("amount".to_owned(), Variant::Float(0.0));
            expected.insert("donation_is_test".to_owned(), Variant::Bool(false));
            expected.insert("donated_at".to_owned(), Variant::Datetime(event.timestamp));
            assert_eq!(arg_snapshot(&event), expected);
        }
    }
}
