use forge_host::integration_catalog::declarations;
use forge_platform_core::IntegrationCategory;

use crate::option_choices::ChoiceOption;

pub fn donation_provider_options() -> Vec<ChoiceOption> {
    declarations()
        .into_iter()
        .filter(|declaration| declaration.category == IntegrationCategory::DONATIONS)
        .map(|declaration| ChoiceOption::new(declaration.id.as_str(), declaration.brand_name))
        .collect()
}
