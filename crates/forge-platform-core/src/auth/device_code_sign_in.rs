use std::future::Future;
use std::pin::Pin;
use std::time::SystemTime;

use async_trait::async_trait;
use forge_types::MessageRef;

use super::poll_cadence::PollCadence;
use crate::error::PlatformError;

pub type SignInCancelled = Pin<Box<dyn Future<Output = ()> + Send>>;

#[derive(Debug, Clone)]
pub struct DeviceCodePrompt {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_at: SystemTime,
    pub poll_cadence: PollCadence,
    pub requested_scopes: &'static [&'static str],
}

#[async_trait]
pub trait DeviceCodeAttempt: Send {
    async fn start(&mut self) -> Result<DeviceCodePrompt, PlatformError>;

    /// Stores the granted credential before it returns; ends with `DeviceAuthEnded(Cancelled)` once `cancelled` resolves.
    async fn complete(self: Box<Self>, cancelled: SignInCancelled) -> Result<(), PlatformError>;
}

#[derive(Debug, Clone)]
pub struct DeviceCodeEndTexts {
    pub denied: MessageRef,
    pub unsafe_link: MessageRef,
}

pub trait DeviceCodeSignIn: Send + Sync {
    fn attempt(&self) -> Box<dyn DeviceCodeAttempt>;

    fn end_texts(&self) -> DeviceCodeEndTexts;
}
