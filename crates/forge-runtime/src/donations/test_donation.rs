use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::{
    TEST_DONATION_AMOUNT, TEST_DONATION_AMOUNT_KEY, TEST_DONATION_CURRENCY,
    TEST_DONATION_CURRENCY_KEY, TEST_DONATION_DONOR, TEST_DONATION_DONOR_KEY,
    TEST_DONATION_MESSAGE, TEST_DONATION_MESSAGE_KEY, TEST_DONATION_PROVIDER_KEY,
    TEST_DONATION_SUB_ACTION,
};
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, DONATION_PROVIDER_OPTIONS_KEY, DynamicSelectField,
    Interpolation, RegistryError, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRegistry, SubActionRunner, TextEditor, TextField, TypedField,
};
use forge_types::{
    ArgStack, CurrencyCode, Donation, DonationOrigin, Donor, IntegrationId, MoneyAmount,
    SubActionConfig, SubActionOutcome, SubActionTelemetry,
};
use time::OffsetDateTime;

use crate::donations::DonationIngest;
use crate::donations::donation_messages;

const TEST_DONATION_ID_PREFIX: &str = "test-";

const PROVIDER: DynamicSelectField<String> = DynamicSelectField::new(
    TEST_DONATION_PROVIDER_KEY,
    "Donation service",
    DONATION_PROVIDER_OPTIONS_KEY,
);

const DONOR: TextField = TextField {
    key: TEST_DONATION_DONOR_KEY,
    label: "Donor name",
    editor: TextEditor::Line { placeholder: "" },
    default: TEST_DONATION_DONOR,
    required: false,
};

const AMOUNT: TextField = TextField {
    key: TEST_DONATION_AMOUNT_KEY,
    label: "Amount",
    editor: TextEditor::Line { placeholder: "" },
    default: TEST_DONATION_AMOUNT,
    required: true,
};

const CURRENCY: TextField = TextField {
    key: TEST_DONATION_CURRENCY_KEY,
    label: "Currency",
    editor: TextEditor::Line { placeholder: "" },
    default: TEST_DONATION_CURRENCY,
    required: true,
};

const MESSAGE: TextField = TextField {
    key: TEST_DONATION_MESSAGE_KEY,
    label: "Message",
    editor: TextEditor::Area,
    default: TEST_DONATION_MESSAGE,
    required: false,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&PROVIDER, &DONOR, &AMOUNT, &CURRENCY, &MESSAGE]);

fn money(amount: &str, currency: &str) -> Result<MoneyAmount, ConfigProblem> {
    let currency = CurrencyCode::parse(currency).map_err(|_| {
        ConfigProblem::field(
            TEST_DONATION_CURRENCY_KEY,
            ConfigReason::Coded(donation_messages::currency_invalid()),
        )
    })?;
    MoneyAmount::parse_decimal(amount.trim(), currency).map_err(|_| {
        ConfigProblem::field(
            TEST_DONATION_AMOUNT_KEY,
            ConfigReason::Coded(donation_messages::amount_invalid()),
        )
    })
}

struct TestDonation {
    provider: String,
    donor: String,
    amount: MoneyAmount,
    message: String,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<TestDonation, ConfigProblem> {
    Ok(TestDonation {
        provider: PROVIDER.read(config, args)?,
        donor: DONOR.read(config, args)?,
        amount: money(&AMOUNT.read(config, args)?, &CURRENCY.read(config, args)?)?,
        message: MESSAGE.read(config, args)?,
    })
}

pub(crate) struct TestDonationRunner {
    ingest: Arc<DonationIngest>,
}

impl TestDonationRunner {
    pub(crate) fn new(ingest: Arc<DonationIngest>) -> Self {
        Self { ingest }
    }

    fn announce(&self, read: TestDonation, ctx: &RunContext<'_>) -> SubActionOutcome {
        let message = read.message.trim();
        let donation = Donation {
            provider: IntegrationId::new(&read.provider),
            donation_id: format!("{TEST_DONATION_ID_PREFIX}{}", ctx.parent_event_id),
            donor: Donor::named(&read.donor),
            message: (!message.is_empty()).then(|| message.to_owned()),
            amount: read.amount,
            occurred_at: OffsetDateTime::now_utc(),
            origin: DonationOrigin::Test,
        };
        if self
            .ingest
            .announce_test(&donation, Some(ctx.parent_event_id))
        {
            SubActionOutcome::Success
        } else {
            SubActionOutcome::Failed(donation_messages::test_donation_not_announced().into())
        }
    }
}

impl StepCatalogEntry for TestDonationRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Logic
    }
    fn label(&self) -> &str {
        "Send test donation"
    }
    fn summary(&self) -> &str {
        "Announce a fake donation that fires donation triggers marked as a test"
    }
    fn search_text(&self) -> &str {
        "test donation donate tip fake simulate money alert"
    }
    fn icon_name(&self) -> &str {
        "coin"
    }
}

#[async_trait]
impl SubActionRunner for TestDonationRunner {
    fn id(&self) -> &str {
        TEST_DONATION_SUB_ACTION
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        match (
            AMOUNT.peek(config, interpolation)?,
            CURRENCY.peek(config, interpolation)?,
        ) {
            (Some(amount), Some(currency)) => money(&amount, &currency).map(|_| ()),
            _ => Ok(()),
        }
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, TEST_DONATION_SUB_ACTION);
        let outcome = match read_config(config, ctx.arg_stack) {
            Ok(read) => self.announce(read, ctx),
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        (timer.finish(outcome), None)
    }
}

pub fn register_donation_sub_actions(
    registry: &mut SubActionRegistry,
    ingest: Arc<DonationIngest>,
) -> Result<(), RegistryError> {
    registry.register(Box::new(TestDonationRunner::new(ingest)))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use forge_events::{DonationReceived, EventPublisher, TypedEvent};
    use forge_platform_core::{test_donation_quick_action, test_donation_step};
    use forge_storage::MockDonationRepo;
    use forge_types::{EventId, Shared};

    use super::*;

    use forge_events::test_support::CapturingPublisher;
    use forge_types::Variant;

    const PLACEHOLDER: &str = "Anonymous donor";

    fn rig() -> (TestDonationRunner, Arc<CapturingPublisher>) {
        let recorder = Arc::new(CapturingPublisher::default());
        let ingest = DonationIngest::new(
            Arc::new(MockDonationRepo::new()),
            Arc::clone(&recorder) as Arc<dyn EventPublisher>,
            Shared::new(PLACEHOLDER.to_owned()),
        );
        (TestDonationRunner::new(Arc::new(ingest)), recorder)
    }

    fn config(entries: &[(&str, &str)]) -> SubActionConfig {
        let mut config = test_donation_step(&IntegrationId::new("donatello")).config;
        for (key, value) in entries {
            config.insert((*key).to_owned(), Variant::String((*value).to_owned()));
        }
        config
    }

    async fn run(
        runner: &TestDonationRunner,
        config: &SubActionConfig,
        parent: EventId,
    ) -> SubActionOutcome {
        let stack = ArgStack::new();
        let publisher = CapturingPublisher::default();
        let ctx = RunContext::leaf(&stack, 0, parent, &publisher);
        runner.execute(config, &ctx).await.0.outcome
    }

    fn announced(recorder: &CapturingPublisher) -> Vec<DonationReceived> {
        recorder
            .events()
            .iter()
            .map(|event| DonationReceived::from_event(event).unwrap())
            .collect()
    }

    mod test_donation_runner {
        use rstest::rstest;

        use super::*;

        #[tokio::test]
        async fn succeeds_with_valid_config() {
            let (runner, _recorder) = rig();

            let outcome = run(
                &runner,
                &config(&[(TEST_DONATION_AMOUNT_KEY, "12.50")]),
                EventId::new(),
            )
            .await;

            assert!(matches!(outcome, SubActionOutcome::Success));
        }

        #[tokio::test]
        async fn announces_test_flag_with_configured_amount() {
            let (runner, recorder) = rig();

            run(
                &runner,
                &config(&[(TEST_DONATION_AMOUNT_KEY, "12.50")]),
                EventId::new(),
            )
            .await;

            let announced: Vec<(bool, u64)> = announced(&recorder)
                .iter()
                .map(|received| (received.is_test, received.amount_micros))
                .collect();
            assert_eq!(announced, [(true, 12_500_000)]);
        }

        #[tokio::test]
        async fn announcement_caused_by_run() {
            let (runner, recorder) = rig();
            let parent = EventId::new();

            run(&runner, &config(&[]), parent).await;

            let causes: Vec<Option<EventId>> = recorder
                .events()
                .iter()
                .map(|event| event.caused_by)
                .collect();
            assert_eq!(causes, [Some(parent)]);
        }

        #[rstest]
        #[case::non_numeric_amount(&[(TEST_DONATION_AMOUNT_KEY, "abc")])]
        #[case::negative_amount(&[(TEST_DONATION_AMOUNT_KEY, "-5")])]
        #[case::empty_amount(&[(TEST_DONATION_AMOUNT_KEY, "")])]
        #[case::short_currency(&[(TEST_DONATION_CURRENCY_KEY, "UA")])]
        #[case::empty_provider(&[(TEST_DONATION_PROVIDER_KEY, "")])]
        #[case::blank_provider(&[(TEST_DONATION_PROVIDER_KEY, "   ")])]
        #[tokio::test]
        async fn fails_when_input_unusable(#[case] entries: &[(&str, &str)]) {
            let (runner, _recorder) = rig();

            let outcome = run(&runner, &config(entries), EventId::new()).await;

            assert!(
                matches!(outcome, SubActionOutcome::Failed(_)),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::non_numeric_amount(&[(TEST_DONATION_AMOUNT_KEY, "abc")])]
        #[case::negative_amount(&[(TEST_DONATION_AMOUNT_KEY, "-5")])]
        #[case::empty_amount(&[(TEST_DONATION_AMOUNT_KEY, "")])]
        #[case::short_currency(&[(TEST_DONATION_CURRENCY_KEY, "UA")])]
        #[case::empty_provider(&[(TEST_DONATION_PROVIDER_KEY, "")])]
        #[case::blank_provider(&[(TEST_DONATION_PROVIDER_KEY, "   ")])]
        #[tokio::test]
        async fn announces_nothing_when_input_unusable(#[case] entries: &[(&str, &str)]) {
            let (runner, recorder) = rig();

            run(&runner, &config(entries), EventId::new()).await;

            assert!(recorder.events().is_empty());
        }

        #[tokio::test]
        async fn blank_donor_uses_anonymous_placeholder() {
            let (runner, recorder) = rig();

            run(
                &runner,
                &config(&[(TEST_DONATION_DONOR_KEY, "  ")]),
                EventId::new(),
            )
            .await;

            let names: Vec<String> = announced(&recorder)
                .into_iter()
                .map(|received| received.donor_name)
                .collect();
            assert_eq!(names, [PLACEHOLDER]);
        }

        #[test]
        fn quick_action_template_is_default_config_aimed_at_provider() {
            let (runner, _) = rig();
            let provider = IntegrationId::new("monobank");
            let mut expected = runner.default_config();
            expected.insert(
                TEST_DONATION_PROVIDER_KEY.to_owned(),
                Variant::String(provider.as_str().to_owned()),
            );

            assert_eq!(test_donation_step(&provider).config, expected);
        }

        #[test]
        fn form_fields_match_config_keys() {
            let (runner, _) = rig();
            let config_keys: BTreeSet<String> = runner.default_config().into_keys().collect();
            let form_keys: BTreeSet<String> = runner
                .config_fields()
                .iter()
                .map(|field| field.key().to_owned())
                .collect();

            assert_eq!(form_keys, config_keys);
        }

        #[test]
        fn quick_action_fields_are_config_keys() {
            let (runner, _) = rig();
            let config_keys: BTreeSet<String> = runner.default_config().into_keys().collect();
            let quick_keys: BTreeSet<String> =
                test_donation_quick_action(&IntegrationId::new("donatello"))
                    .fields
                    .into_iter()
                    .map(|field| field.key)
                    .collect();

            assert!(quick_keys.is_subset(&config_keys), "{quick_keys:?}");
        }
    }
}
