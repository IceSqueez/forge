use super::event_kinds;

pub const CONNECTION_CONNECTED: &str = event_kinds::CONNECTION_CONNECTED;
pub(crate) const CONNECTION_DISCONNECTED: &str = event_kinds::CONNECTION_DISCONNECTED;
pub const CONNECTION_AUTH_FAILED: &str = event_kinds::CONNECTION_AUTH_FAILED;

pub const SCENE_CHANGED: &str = event_kinds::SCENE_CHANGED;
pub(crate) const SCENE_PREVIEW_CHANGED: &str = event_kinds::SCENE_PREVIEW_CHANGED;
pub(crate) const SCENE_LIST_CHANGED: &str = event_kinds::SCENE_LIST_CHANGED;
pub(crate) const SCENE_CREATED: &str = event_kinds::SCENE_CREATED;
pub(crate) const SCENE_REMOVED: &str = event_kinds::SCENE_REMOVED;
pub(crate) const SCENE_RENAMED: &str = event_kinds::SCENE_RENAMED;

pub(crate) const SOURCE_INPUT_CREATED: &str = event_kinds::SOURCE_INPUT_CREATED;
pub(crate) const SOURCE_INPUT_REMOVED: &str = event_kinds::SOURCE_INPUT_REMOVED;
pub(crate) const SOURCE_INPUT_RENAMED: &str = event_kinds::SOURCE_INPUT_RENAMED;
pub(crate) const SOURCE_SCENE_ITEM_CREATED: &str = event_kinds::SOURCE_SCENE_ITEM_CREATED;
pub(crate) const SOURCE_SCENE_ITEM_REMOVED: &str = event_kinds::SOURCE_SCENE_ITEM_REMOVED;
pub(crate) const SOURCE_LOCK_CHANGED: &str = event_kinds::SOURCE_LOCK_CHANGED;
pub(crate) const SOURCE_VISIBILITY_CHANGED: &str = event_kinds::SOURCE_VISIBILITY_CHANGED;

pub(crate) const FILTER_CREATED: &str = event_kinds::FILTER_CREATED;
pub(crate) const FILTER_REMOVED: &str = event_kinds::FILTER_REMOVED;
pub(crate) const FILTER_ENABLED_CHANGED: &str = event_kinds::FILTER_ENABLED_CHANGED;

pub(crate) const RECORDING_STARTING: &str = event_kinds::RECORDING_STARTING;
pub const RECORDING_STARTED: &str = event_kinds::RECORDING_STARTED;
pub(crate) const RECORDING_STOPPING: &str = event_kinds::RECORDING_STOPPING;
pub(crate) const RECORDING_STOPPED: &str = event_kinds::RECORDING_STOPPED;
pub(crate) const RECORDING_PAUSED: &str = event_kinds::RECORDING_PAUSED;
pub(crate) const RECORDING_RESUMED: &str = event_kinds::RECORDING_RESUMED;
pub(crate) const RECORDING_FILE_CHANGED: &str = event_kinds::RECORDING_FILE_CHANGED;
pub(crate) const RECORDING_STATUS_CHANGED: &str = "obs.recording.status_changed";

pub(crate) const STREAMING_STARTING: &str = event_kinds::STREAMING_STARTING;
pub const STREAMING_STARTED: &str = event_kinds::STREAMING_STARTED;
pub(crate) const STREAMING_STOPPING: &str = event_kinds::STREAMING_STOPPING;
pub(crate) const STREAMING_STOPPED: &str = event_kinds::STREAMING_STOPPED;
pub(crate) const STREAMING_STATUS_CHANGED: &str = "obs.streaming.status_changed";

pub(crate) const COLLECTION_CHANGED: &str = event_kinds::COLLECTION_CHANGED;
pub(crate) const COLLECTION_CHANGING: &str = event_kinds::COLLECTION_CHANGING;
pub(crate) const COLLECTION_LIST_CHANGED: &str = event_kinds::COLLECTION_LIST_CHANGED;

pub(crate) const PROFILE_CURRENT_CHANGED: &str = event_kinds::PROFILE_CURRENT_CHANGED;
pub(crate) const PROFILE_LIST_CHANGED: &str = event_kinds::PROFILE_LIST_CHANGED;

pub const AUDIO_SOURCE_MUTE_CHANGED: &str = event_kinds::AUDIO_SOURCE_MUTE_CHANGED;
pub(crate) const AUDIO_SOURCE_VOLUME_CHANGED: &str = event_kinds::AUDIO_SOURCE_VOLUME_CHANGED;
pub(crate) const AUDIO_SOURCE_BALANCE_CHANGED: &str = event_kinds::AUDIO_SOURCE_BALANCE_CHANGED;
pub(crate) const AUDIO_SOURCE_SYNC_OFFSET_CHANGED: &str =
    event_kinds::AUDIO_SOURCE_SYNC_OFFSET_CHANGED;

pub(crate) const STUDIO_ENABLED: &str = event_kinds::STUDIO_ENABLED;
pub(crate) const STUDIO_DISABLED: &str = event_kinds::STUDIO_DISABLED;

pub(crate) const TRANSITION_STARTED: &str = event_kinds::TRANSITION_STARTED;
pub(crate) const TRANSITION_ENDED: &str = event_kinds::TRANSITION_ENDED;
pub(crate) const TRANSITION_VIDEO_ENDED: &str = event_kinds::TRANSITION_VIDEO_ENDED;

pub(crate) const VIRTUALCAM_STARTED: &str = event_kinds::VIRTUALCAM_STARTED;
pub(crate) const VIRTUALCAM_STOPPED: &str = event_kinds::VIRTUALCAM_STOPPED;
pub(crate) const VIRTUALCAM_STATUS_CHANGED: &str = "obs.virtualcam.status_changed";
