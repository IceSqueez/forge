use std::sync::Arc;

use forge_platform_core::{BuiltinHealth, BuiltinStatus};
use forge_types::IntegrationId;

#[derive(Clone)]
pub struct DonationService {
    status: Arc<dyn BuiltinStatus>,
    health: Arc<dyn BuiltinHealth>,
}

impl DonationService {
    pub(crate) fn of<P>(provider: Arc<P>) -> Self
    where
        P: BuiltinStatus + BuiltinHealth + 'static,
    {
        Self {
            status: provider.clone(),
            health: provider,
        }
    }

    pub fn id(&self) -> &IntegrationId {
        self.status.id()
    }

    pub fn status(&self) -> Arc<dyn BuiltinStatus> {
        Arc::clone(&self.status)
    }

    pub fn health(&self) -> Arc<dyn BuiltinHealth> {
        Arc::clone(&self.health)
    }
}

#[derive(Clone, Default)]
pub struct DonationServices {
    services: Vec<DonationService>,
}

impl DonationServices {
    pub(crate) fn register(&mut self, service: DonationService) {
        self.services.push(service);
    }

    pub fn all(&self) -> &[DonationService] {
        &self.services
    }
}
