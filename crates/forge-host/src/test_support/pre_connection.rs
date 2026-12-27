use std::sync::Arc;

use forge_platform_core::{
    ConnectFailureSource, DeviceCodeSignIn, IntegrationAccountRoles, IntegrationSetup,
};
use forge_types::IntegrationId;

use crate::pre_connection::PreConnectionPorts;

#[derive(Default)]
pub struct PreConnectionStandIns {
    ports: PreConnectionPorts,
}

impl PreConnectionStandIns {
    #[must_use]
    pub fn device_code_sign_in(
        mut self,
        id: IntegrationId,
        sign_in: Arc<dyn DeviceCodeSignIn>,
    ) -> Self {
        self.ports.register_device_code_sign_in(id, sign_in);
        self
    }

    #[must_use]
    pub fn connect_failures(
        mut self,
        id: IntegrationId,
        source: Arc<dyn ConnectFailureSource>,
    ) -> Self {
        self.ports.register_connect_failures(id, source);
        self
    }

    #[must_use]
    pub fn setup(mut self, id: IntegrationId, setup: Arc<dyn IntegrationSetup>) -> Self {
        self.ports.register_setup(id, setup);
        self
    }

    #[must_use]
    pub fn account_roles(
        mut self,
        id: IntegrationId,
        roles: Arc<dyn IntegrationAccountRoles>,
    ) -> Self {
        self.ports.register_account_roles(id, roles);
        self
    }

    #[must_use]
    pub fn ports(self) -> PreConnectionPorts {
        self.ports
    }
}
