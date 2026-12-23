mod chat;
mod donations;
mod engine;
mod event_flow;
mod integrations;
mod message_catalog;
mod overlays;
mod runtime_builder;
pub mod settings;
mod speech;
mod sub_action_runners;
#[cfg(test)]
mod test_support;

pub use chat::chat_history_persistence::{
    ChatHistoryRetentionHandle, spawn_chat_history_persistence,
};
pub use chat::chat_send_router::spawn_chat_send_router;
pub use chat::first_chat_ledger::FirstChatLedger;
pub use chat::follow_knowledge::{
    FollowKnowledgeChanges, FollowKnowledgeHandle, FollowKnowledgeParts, spawn_follow_knowledge,
};
pub use chat::live_viewers::{
    LiveViewerAggregatorHandle, LiveViewerCount, spawn_live_viewer_aggregator,
};
pub use chat::stream_live::spawn_stream_live_signal;
pub use chat::twitch_emote_lexicon::{TwitchEmoteLexicon, spawn_twitch_emote_learning};
pub use chat::viewer_tracker::spawn_viewer_tracker;
pub use donations::{
    DonationAudience, DonationIngest, DonationOverlayAudience, register_donation_sub_actions,
};
pub use engine::action_cancel::ActionCancelRegistry;
pub use engine::action_engine::{
    ActionEngineHandle, ActionEngineParts, ExecutionRequest, PendingQuickAction,
    spawn_action_engine,
};
pub use engine::catalog::Catalog;
pub use engine::chain::{ChainEngine, ChainRun};
pub use engine::condition::ConditionGate;
pub use engine::engine_tunables::EngineTunables;
pub use engine::error::EngineError;
pub use engine::queue_depth::{
    QueueDepth, QueueDepthWatch, QueueDepths, QueueRunning, RunningAction,
};
pub use engine::queue_scheduler::{
    MAX_PENDING_PER_QUEUE, MembershipOutcome, QueueAdmission, QueueIntake, QueueMode,
    QueueModeChanged, QueueProcessing, QueueRuntimeState, QueueScheduler, QueueSchedulerHandle,
    SchedulerRequest,
};
pub use engine::run_watch::{RunCanceller, RunCompletion, RunEnd, WatchedRun};
pub use engine::scheduled_runs::{
    CatchUpSettle, HandOff, ScheduleDue, ScheduleRequest, ScheduledRunsHandle, ScheduledRunsParts,
    SchedulingContext, WaitingForQueueWatch, WaitingRuns, spawn_scheduled_runs,
};
pub use engine::timer_scheduler::{TimerSchedulerHandle, spawn_timer_scheduler};
pub use engine::trigger_evaluator::{
    COMMAND_LINE_TARGET, TriggerEvaluatorHandle, spawn_trigger_evaluator,
};
pub use engine::triggers::register_core_triggers;
pub use event_flow::bus::{EventBus, EventBusConfig, EventHistory, EventStamp};
pub use event_flow::bus_tunables::BusTunables;
pub use event_flow::date_names::DateNamesHandle;
pub use event_flow::delivery::{
    CHAT_HISTORY, EVENT_LOG, EVENT_TRAIL, FOLLOW_KNOWLEDGE, LATEST_OVERLAYS, LATEST_VALUES,
    RUN_HISTORY, TRIGGER_EVALUATOR, UNNAMED_OBSERVER, VIEWER_TRACKER,
};
pub use event_flow::delivery_loss::{ConsumerLoss, DeliveryTier, LossCount, LossWatch};
pub use event_flow::error::BusError;
pub use event_flow::event_log_bridge::spawn_event_log_bridge;
#[cfg(any(test, feature = "test-support"))]
pub use event_flow::null_event_log::NullEventLogRepo;
pub use event_flow::task_group::TaskGroup;
pub use integrations::integration_gate::IntegrationGate;
pub use integrations::integration_start_error::{IntegrationStartError, StartFailureCategory};
pub use integrations::integration_supervisor::{
    IntegrationFactory, IntegrationObjects, IntegrationSlot, IntegrationSupervisor, LifecycleState,
    LifecycleStates, RunningIntegration,
};
pub use integrations::lifecycle_messages::LIFECYCLE_MESSAGES;
pub use integrations::notification_policy::notification_settings::{
    ACTION_FAILURE_OS_NOTICE, CONNECTION_LOSS_SOUND,
};
pub use integrations::notification_policy::{
    ActionFailureNotice, NotificationIntent, NotificationIntents, NotificationPolicyHandle,
    NotificationPreferences, spawn_notification_policy,
};
pub use message_catalog::CORE_MESSAGES;
pub use overlays::chat_avatars::{
    ChatAvatars, KNOWN_AVATARS_CAPACITY, KnownAvatar, WAITING_AVATARS_CAPACITY,
};
pub use overlays::chat_emotes::ChatEmotes;
pub use overlays::chat_removal_feed::{removal_of, spawn_chat_removal_feed};
pub use overlays::error::OverlayDeliveryError;
pub use overlays::latest::{LatestValues, register_latest_sub_actions, spawn_latest_projector};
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
pub use sub_action_runners::step_messages::script_input_failure;
pub use sub_action_runners::step_settings::CORE_HTTP_ALLOW_LOCAL;
pub use sub_action_runners::{register_core_sub_actions, register_scheduled_run_sub_actions};

pub use chat::stream_live::LiveSource;
pub use chat::stream_live::StreamLiveHandle;
pub use chat::stream_live::StreamLiveState;
pub use donations::CatchUpWaker;
pub use engine::action_authoring::{ActionDetail, ActionSummary, ActionsService};
pub use engine::action_engine::QuickActionOrigin;
pub use engine::catalog::CatalogBinding;
pub use engine::catalog::CatalogSnapshot;
pub use engine::chain::ChainScope;
pub use engine::dashboard::{DashboardStats, compute_stats};
pub use engine::queue_scheduler::ClearMode;
pub use engine::queue_scheduler::QueueSchedulerStart;
pub use engine::queue_service::{QueueApplyError, QueueService};
pub use engine::scheduled_runs::ScheduleIntent;
pub use engine::scheduled_runs::ScheduledPlacement;
pub use engine::scheduled_runs::ScriptScheduling;
pub use engine::scheduled_runs::{
    CATCH_UP_SETTLE_LIMIT, MAX_LATE_TOLERANCE, MAX_PENDING_SCHEDULED_RUNS,
    MAX_PENDING_SCHEDULED_RUNS_PER_ACTION, MAX_SCHEDULE_DELAY, MAX_SCHEDULE_KEY_CHARS,
    MAX_SCHEDULED_ARGS_BYTES, MIN_LATE_TOLERANCE, MIN_SCHEDULE_DELAY, SCHEDULED_AT_VARIABLE,
    SCHEDULED_DUE_AT_VARIABLE, SCHEDULED_KEY_VARIABLE, SCHEDULED_LATE_SECONDS_VARIABLE,
    SCHEDULED_RUN_DUE_KIND, WALL_CLOCK_RECHECK,
};
pub use engine::triggers::{
    DONATION_PROVIDER_OPTIONS_KEY, DonationReceivedDescriptor, TIMER_TICK_KIND, TimerSchedule,
    TimerTickDescriptor, timer_every_message,
};
pub use integrations::integration_supervisor::LifecycleWatch;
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
