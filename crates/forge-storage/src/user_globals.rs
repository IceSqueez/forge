use std::fmt;

use async_trait::async_trait;
use forge_types::{PlatformId, Redacted, Variant};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::StorageError;
use crate::globals::type_mismatch;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserGlobalEntry {
    pub broadcaster_id: String,
    pub platform: Option<PlatformId>,
    pub user_id: String,
    pub name: String,
    pub value: Variant,
    #[serde(with = "time::serde::rfc3339")]
    pub last_modified: OffsetDateTime,
}

#[derive(Clone, PartialEq, Eq)]
pub enum UserGlobalViewer {
    Platform {
        platform: PlatformId,
        viewer_id: String,
    },
    Login(String),
}

impl fmt::Debug for UserGlobalViewer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Platform { platform, .. } => f
                .debug_struct("Platform")
                .field("platform", platform)
                .field("viewer_id", &Redacted)
                .finish(),
            Self::Login(_) => f.debug_tuple("Login").field(&Redacted).finish(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserGlobalKey {
    pub broadcaster_id: String,
    pub viewer: UserGlobalViewer,
    pub name: String,
}

impl UserGlobalKey {
    pub fn for_viewer(
        broadcaster_id: &str,
        platform: PlatformId,
        viewer_id: &str,
        name: &str,
    ) -> Self {
        Self {
            broadcaster_id: broadcaster_id.to_owned(),
            viewer: UserGlobalViewer::Platform {
                platform,
                viewer_id: viewer_id.to_owned(),
            },
            name: name.to_owned(),
        }
    }

    pub fn for_login(broadcaster_id: &str, login: &str, name: &str) -> Self {
        Self {
            broadcaster_id: broadcaster_id.to_owned(),
            viewer: UserGlobalViewer::Login(login.to_owned()),
            name: name.to_owned(),
        }
    }
}

#[cfg_attr(feature = "test-support", mockall::automock)]
#[async_trait]
pub trait UserGlobalsRepo: Send + Sync {
    async fn get(&self, key: &UserGlobalKey) -> Result<Option<Variant>, StorageError>;

    async fn set(&self, key: &UserGlobalKey, value: Variant) -> Result<(), StorageError>;

    async fn delete(&self, key: &UserGlobalKey) -> Result<bool, StorageError>;

    async fn list_for_user(
        &self,
        broadcaster_id: &str,
        user_id: &str,
    ) -> Result<Vec<UserGlobalEntry>, StorageError>;

    async fn list_for_broadcaster(
        &self,
        broadcaster_id: &str,
    ) -> Result<Vec<UserGlobalEntry>, StorageError>;

    async fn incr(&self, key: &UserGlobalKey, amount: i64) -> Result<Variant, StorageError>;

    async fn find_viewer(
        &self,
        login: &str,
        platform: Option<PlatformId>,
    ) -> Result<Option<(PlatformId, String)>, StorageError>;

    async fn adopt_login(
        &self,
        platform: PlatformId,
        viewer_id: &str,
        login: &str,
    ) -> Result<u64, StorageError>;
}

pub fn incremented(
    name: &str,
    current: Option<Variant>,
    amount: i64,
) -> Result<Variant, StorageError> {
    match current {
        None => Ok(Variant::Int(amount)),
        Some(Variant::Int(value)) => Ok(Variant::Int(value.saturating_add(amount))),
        Some(Variant::Float(value)) => Variant::float(value + amount as f64)
            .map_err(|_| type_mismatch(name, &Variant::Float(value))),
        Some(other) => Err(type_mismatch(name, &other)),
    }
}
