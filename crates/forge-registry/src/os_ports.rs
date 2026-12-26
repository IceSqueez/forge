use std::sync::Arc;

use crate::{ConfigChoice, RegistryError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifyUrgency {
    Low,
    Normal,
    Critical,
}

impl ConfigChoice for NotifyUrgency {
    const ALL: &'static [Self] = &[Self::Low, Self::Normal, Self::Critical];
    const WIRE_NAMES: &'static [&'static str] = &["low", "normal", "critical"];

    fn wire_name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::Critical => "critical",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopNotice {
    pub title: String,
    pub body: String,
    pub urgency: NotifyUrgency,
    pub icon_path: Option<String>,
    pub timeout_ms: u32,
}

pub trait NotifyPort: Send + Sync {
    fn show(&self, notice: DesktopNotice) -> Result<(), RegistryError>;
}

pub trait ClipboardPort: Send + Sync {
    fn copy(&self, text: String) -> Result<(), RegistryError>;
    fn read(&self) -> Result<String, RegistryError>;
}

pub trait UrlOpenPort: Send + Sync {
    fn open(&self, url: String) -> Result<(), RegistryError>;
}

#[derive(Clone)]
pub struct OsPorts {
    pub notify: Arc<dyn NotifyPort>,
    pub clipboard: Arc<dyn ClipboardPort>,
    pub url_open: Arc<dyn UrlOpenPort>,
}

#[cfg(any(test, feature = "test-support"))]
mod unavailable {
    use std::sync::Arc;

    use super::{ClipboardPort, DesktopNotice, NotifyPort, OsPorts, UrlOpenPort};
    use crate::RegistryError;

    struct NoDesktop;

    fn refused() -> RegistryError {
        RegistryError::OsServiceUnavailable("no desktop in this harness".to_owned())
    }

    impl NotifyPort for NoDesktop {
        fn show(&self, _notice: DesktopNotice) -> Result<(), RegistryError> {
            Err(refused())
        }
    }

    impl ClipboardPort for NoDesktop {
        fn copy(&self, _text: String) -> Result<(), RegistryError> {
            Err(refused())
        }

        fn read(&self) -> Result<String, RegistryError> {
            Err(refused())
        }
    }

    impl UrlOpenPort for NoDesktop {
        fn open(&self, _url: String) -> Result<(), RegistryError> {
            Err(refused())
        }
    }

    impl OsPorts {
        pub fn unavailable() -> Self {
            let port = Arc::new(NoDesktop);
            Self {
                notify: Arc::clone(&port) as Arc<dyn NotifyPort>,
                clipboard: Arc::clone(&port) as Arc<dyn ClipboardPort>,
                url_open: port,
            }
        }
    }
}
