mod account_roles;
mod builtin_sections;
mod collection_form;
mod collection_links;
mod collection_list;
mod collection_manager;
mod collection_text;
mod connect_flow;
mod detail_route;
mod donation_services;
mod health_text;
mod integration_detail;
mod integration_disable_modal;
mod integration_quick_action_modal;
mod integration_quick_actions;
mod integrations_hub;
mod locale_fragment;
mod notice_line;
mod platforms;
mod quick_action_controls;
mod setup_page;
mod setup_progress;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use detail_route::{DetailRoute, is_detail_of};
pub use donation_services::mirror_donation_connectivity;
pub use integration_detail::{
    DetailServices, IntegrationClientRetired, IntegrationDetail, IntegrationSignedOut,
};
pub use integrations_hub::{HubLaunch, IntegrationsHubView};
pub use locale_fragment::locale_fragment;
pub use platforms::{PlatformConnectivity, mirror_status_connectivity};
pub use setup_page::{SetupCommitted, SetupPage};
