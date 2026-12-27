pub(crate) mod messages;
pub(crate) mod remote_sink;
pub(crate) mod targeted;

use std::fmt;

use async_trait::async_trait;
use forge_types::RemoteClipId;

use crate::error::AudioError;

const WAVE_MEDIA_TYPE: &str = "audio/wav";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RemoteDestinationId(String);

impl RemoteDestinationId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RemoteDestinationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PlaybackCorrelation(String);

impl PlaybackCorrelation {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClipMediaType {
    Wave,
}

impl ClipMediaType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wave => WAVE_MEDIA_TYPE,
        }
    }
}

impl fmt::Display for ClipMediaType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub struct RemoteClip {
    pub bytes: Vec<u8>,
    pub media_type: ClipMediaType,
    pub duration_ms: u64,
    pub correlation: Option<PlaybackCorrelation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RemoteCommand {
    Stop,
    Pause,
    Resume,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteDelivery {
    pub clip_id: RemoteClipId,
    pub live_players: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteVerdict {
    Played,
    Refused { reason: RemoteFailure },
    Unknown { reason: RemoteFailure },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteFailure {
    PageRefused(String),
    ClipNotOffered,
    NotDelivered,
    NotPending,
    NeverFetched,
    NoVerdict,
    Withdrawn,
    ServerStopped,
}

impl fmt::Display for RemoteFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PageRefused(reason) => write!(f, "the page refused the clip: {reason}"),
            Self::ClipNotOffered => f.write_str("the server did not take the clip"),
            Self::NotDelivered => f.write_str("the clip did not reach the overlay"),
            Self::NotPending => f.write_str("the clip is no longer waiting on a verdict"),
            Self::NeverFetched => f.write_str("the page never asked for the clip"),
            Self::NoVerdict => f.write_str("the page never reported whether it played the clip"),
            Self::Withdrawn => f.write_str("the clip was withdrawn before it settled"),
            Self::ServerStopped => f.write_str("the server stopped before the clip settled"),
        }
    }
}

#[async_trait]
pub trait RemoteAudioDestination: Send + Sync {
    async fn deliver(
        &self,
        destination: &RemoteDestinationId,
        clip: RemoteClip,
    ) -> Result<RemoteDelivery, AudioError>;

    async fn control(
        &self,
        destination: &RemoteDestinationId,
        clip_id: &RemoteClipId,
        command: RemoteCommand,
    ) -> Result<(), AudioError>;

    async fn verdict(&self, clip_id: &RemoteClipId) -> Result<RemoteVerdict, AudioError>;
}

#[cfg(test)]
mod tests {
    use forge_types::REDACTION_STAMP;
    use rstest::rstest;

    use super::*;

    const CAPABILITY: &str = "clip-cap-7Hq2ZtVn9Lx4";

    fn clip_id_debug() -> String {
        format!("{:?}", RemoteClipId::new(CAPABILITY))
    }

    fn delivery_debug() -> String {
        let delivery = RemoteDelivery {
            clip_id: RemoteClipId::new(CAPABILITY),
            live_players: 1,
        };
        format!("{delivery:?}")
    }

    #[rstest]
    #[case::clip_id(clip_id_debug)]
    #[case::delivery(delivery_debug)]
    fn debug_rendering_withholds_capability(#[case] render: fn() -> String) {
        let rendering = render();

        assert!(
            !rendering.contains(CAPABILITY) && rendering.contains(REDACTION_STAMP),
            "{rendering} leaks the capability or lacks the redaction stamp"
        );
    }
}
