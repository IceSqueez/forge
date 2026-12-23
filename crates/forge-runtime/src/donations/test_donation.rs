use std::sync::Arc;

use async_trait::async_trait;
use forge_platform_core::{
    TEST_DONATION_AMOUNT, TEST_DONATION_AMOUNT_KEY, TEST_DONATION_CURRENCY,
    TEST_DONATION_CURRENCY_KEY, TEST_DONATION_DONOR, TEST_DONATION_DONOR_KEY,
    TEST_DONATION_MESSAGE, TEST_DONATION_MESSAGE_KEY, TEST_DONATION_PROVIDER_KEY,
    TEST_DONATION_SUB_ACTION,
};
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, DynamicSelectField, Interpolation, RegistryError,
    RunContext, StepCatalogEntry, StepTimer, SubActionCategory, SubActionRegistry, SubActionRunner,
    TextEditor, TextField, TypedField,
};
use forge_types::{
    ArgStack, CurrencyCode, Donation, DonationOrigin, Donor, IntegrationId, MoneyAmount,
    SubActionConfig, SubActionOutcome, SubActionTelemetry,
};
use time::OffsetDateTime;

use crate::core_messages;
use crate::donations::DonationIngest;
use crate::engine::triggers::DONATION_PROVIDER_OPTIONS_KEY;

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
            ConfigReason::Coded(core_messages::currency_invalid()),
        )
    })?;
    MoneyAmount::parse_decimal(amount.trim(), currency).map_err(|_| {
        ConfigProblem::field(
            TEST_DONATION_AMOUNT_KEY,
            ConfigReason::Coded(core_messages::amount_invalid()),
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
            SubActionOutcome::Failed(core_messages::test_donation_not_announced().into())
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
