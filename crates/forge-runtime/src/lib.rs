mod donations;
mod message_catalog;
mod overlays;
mod runtime_builder;
pub mod settings;
mod speech;
mod sub_action_runners;
#[cfg(test)]
mod test_support;

pub use donations::{
    DonationAudience, DonationIngest, DonationOverlayAudience, register_donation_sub_actions,
};
pub use message_catalog::CORE_MESSAGE_CATALOGS;
pub use overlays::chat_avatars::{
    ChatAvatars, KNOWN_AVATARS_CAPACITY, KnownAvatar, WAITING_AVATARS_CAPACITY,
};
pub use overlays::chat_emotes::ChatEmotes;
pub use overlays::chat_removal_feed::{removal_of, spawn_chat_removal_feed};
pub use overlays::error::OverlayDeliveryError;
pub use overlays::latest::LATEST_VALUES;
pub use overlays::latest::{LatestValues, register_latest_sub_actions, spawn_latest_projector};
pub use overlays::latest_overlay_feed::LATEST_OVERLAYS;
pub use overlays::latest_overlay_feed::spawn_latest_overlay_feed;
pub use overlays::overlay_definition_revision::OverlayDefinitionChanges;
pub use overlays::overlay_media::OverlayMediaLibrary;
pub use overlays::overlay_samples::{OverlaySampleSource, OverlaySamples};
pub use overlays::overlay_send::{
    CONTENT_SCHEMA_KEY, OVERLAY_SEND_KIND_ID, OVERLAY_TARGET_KEY, OverlaySendTarget, feeds_overlay,
    overlay_send_targets,
};
pub use overlays::overlay_service::{
    MaterializePass, OVERLAY_NAME_KEY, OVERLAY_SPEECH_FAILED_KIND, OverlayConnectFanout,
    OverlayConnectListener, OverlayDelivery, OverlayDispatch, OverlayFrameSink, OverlayPage,
    OverlayReceivers, OverlayServiceHandle, OverlayServiceParts, SPEECH_FAILURE_ERROR_KEY,
    SPEECH_FAILURE_MESSAGE_KEY, TestFire,
};
pub use overlays::overlay_shows::{
    SHOW_CEILING, SHOW_QUEUE_CAPACITY, SHOW_SPEECH_START_WAIT, ShowDepthWatch, ShowEnd, ShowTicket,
};
pub use runtime_builder::{FrozenRuntime, RuntimeWiring, RuntimeWiringParts};
pub use speech::audio_runners::register_speech_sub_actions;
pub use speech::engine_voice_ref::EngineVoiceRef;
pub use speech::speak_dispatcher::{
    ShowSpeaker, ShowSpeech, SpeakDispatcher, SpeakQueueControl, SpeakingViewer, SpeechOrigin,
    SpeechPorts, SpeechRequest, SpeechStartSignal, SpeechVoice, VoiceAliasWriter, VoiceDescriptor,
};
pub use sub_action_runners::global_mutation::RuntimeScriptGlobals;
pub use sub_action_runners::script_catalog::{ScriptApiDeps, ScriptCatalog, ScriptCatalogError};
pub use sub_action_runners::step_settings::CORE_HTTP_ALLOW_LOCAL;
pub use sub_action_runners::{register_core_sub_actions, register_scheduled_run_sub_actions};

pub use donations::CatchUpWaker;
pub use overlays::overlay_service::OVERLAY_TEST_FIRE_KIND;
pub use overlays::overlay_service::OverlaySendOptions;
pub use overlays::overlay_wiring::{
    OverlayFeed, OverlayWiringError, OverlayWiringOutcome, OverlayWiringPlan, OverlayWiringPreview,
    OverlayWiringRecords, OverlayWiringRefusal, OverlayWiringRequest, OverlayWiringService,
    PlannedAction, PlannedTrigger, WiringTarget, suggest_overlay_content,
};
pub use runtime_builder::ScheduledRunsWorker;
pub use speech::audio_runners::{
    ALIAS_OPTIONS_KEY, ENGINE_OPTIONS_KEY, SpeakRunner, VOICE_OPTIONS_PREFIX,
};
pub use sub_action_runners::CoreSubActionDeps;
pub use sub_action_runners::script_catalog::LoadedScript;
pub use sub_action_runners::{
    CANCEL_SCHEDULED_KIND_ID, CHAT_SEND_KIND_ID, CHAT_TARGET_OPTIONS_KEY, ChatSendMessageRunner,
    ClipboardPort, CoreActionCancelRunner, CoreActionRunRunner, CoreActionStateRunner,
    CoreArgsSetRunner, CoreFileDeleteRunner, CoreFileListRunner, CoreFileReadRunner,
    CoreFileWriteRunner, CoreLogicBreakLoopRunner, CoreLogicContinueLoopRunner,
    CoreLogicIfThenElseRunner, CoreLogicLoopRunner, CoreLogicStopRunner, CoreLogicSwitchCaseRunner,
    CoreLogicWaitRunner, CoreLogicWaitUntilRunner, CoreMathEvaluateRunner, CoreStringConcatRunner,
    CoreStringFormatRunner, CoreStringLengthRunner, CoreStringLowercaseRunner,
    CoreStringRegexMatchRunner, CoreStringReplaceRunner, CoreStringSplitRunner,
    CoreStringSubstringRunner, CoreStringTitlecaseRunner, CoreStringTrimRunner,
    CoreStringUppercaseRunner, CoreTimeFormatRunner, CoreTimeNowRunner, CoreTimeParseRunner,
    CoreTriggerStateRunner, CoreUsersGetVarRunner, CoreUsersIncrementVarRunner,
    CoreUsersSetVarRunner, DesktopNotice, FILE_READ_KIND_ID, GLOBAL_INCREMENT_KIND_ID,
    GLOBAL_SET_KIND_ID, GLOBAL_VALUE_KEY, NotifyPort, NotifyUrgency, OsPortError, OsPorts,
    RANDOM_INT_KIND_ID, SCHEDULE_ACTION_KIND_ID, ScriptRunInlineRunner, ServerBroadcastRunner,
    UrlOpenPort, WAIT_KIND_ID, WAIT_MS_KEY,
};
pub use sub_action_runners::{
    DEFAULT_CHAIN_KEY, ELSE_CHAIN_KEY, LOOP_BODY_KEY, MAX_FOREACH_ITERATIONS,
    MAX_RECORDED_ITERATIONS, THEN_CHAIN_KEY,
};
