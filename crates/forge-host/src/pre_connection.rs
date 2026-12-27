use std::collections::HashMap;
use std::sync::Arc;

use forge_platform_core::{
    ConnectFailureSource, DeviceCodeSignIn, IntegrationAccountRoles, IntegrationSetup,
    LoopbackSignIn,
};
use forge_types::{IntegrationId, MessageRef};

#[derive(Clone, Default)]
pub struct PreConnectionPorts {
    device_code_sign_ins: HashMap<IntegrationId, Arc<dyn DeviceCodeSignIn>>,
    loopback_sign_ins: HashMap<IntegrationId, Arc<dyn LoopbackSignIn>>,
    connect_failures: HashMap<IntegrationId, Arc<dyn ConnectFailureSource>>,
    setups: HashMap<IntegrationId, Arc<dyn IntegrationSetup>>,
    account_roles: HashMap<IntegrationId, Arc<dyn IntegrationAccountRoles>>,
}

impl PreConnectionPorts {
    pub(crate) fn register_device_code_sign_in(
        &mut self,
        id: IntegrationId,
        sign_in: Arc<dyn DeviceCodeSignIn>,
    ) {
        self.device_code_sign_ins.insert(id, sign_in);
    }

    pub(crate) fn register_loopback_sign_in(
        &mut self,
        id: IntegrationId,
        sign_in: Arc<dyn LoopbackSignIn>,
    ) {
        self.loopback_sign_ins.insert(id, sign_in);
    }

    pub(crate) fn register_connect_failures(
        &mut self,
        id: IntegrationId,
        source: Arc<dyn ConnectFailureSource>,
    ) {
        self.connect_failures.insert(id, source);
    }

    pub(crate) fn register_setup(&mut self, id: IntegrationId, setup: Arc<dyn IntegrationSetup>) {
        self.setups.insert(id, setup);
    }

    pub(crate) fn register_account_roles(
        &mut self,
        id: IntegrationId,
        roles: Arc<dyn IntegrationAccountRoles>,
    ) {
        self.account_roles.insert(id, roles);
    }

    pub fn device_code_sign_in(&self, id: &IntegrationId) -> Option<Arc<dyn DeviceCodeSignIn>> {
        self.device_code_sign_ins.get(id).cloned()
    }

    pub fn loopback_sign_in(&self, id: &IntegrationId) -> Option<Arc<dyn LoopbackSignIn>> {
        self.loopback_sign_ins.get(id).cloned()
    }

    pub fn connect_failure(&self, id: &IntegrationId) -> Option<MessageRef> {
        self.connect_failures.get(id)?.last_connect_failure()
    }

    pub fn setup(&self, id: &IntegrationId) -> Option<Arc<dyn IntegrationSetup>> {
        self.setups.get(id).cloned()
    }

    pub fn account_roles(&self, id: &IntegrationId) -> Option<Arc<dyn IntegrationAccountRoles>> {
        self.account_roles.get(id).cloned()
    }
}
