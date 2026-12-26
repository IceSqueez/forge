mod actions;
mod app_paths;
mod async_bridge;
mod awake_state;
mod brand_mark;
mod clipboard;
mod error;
mod instance_lock;
mod integration_names;
mod interface_zoom;
mod load_notice;
mod locale_fragment;
mod navigable_list;
mod navigation;
mod navigation_guard;
mod presentation;
mod repo_failure;
mod screen_shortcuts;
mod start_failure;
mod stay_awake;
mod step_field_copy;
mod system_notices;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
mod transfer_port;
mod unsaved_work;
mod user_text;
mod window_chrome;
mod window_presence;
mod zoom_control;

pub use actions::{
    FocusContent, GoActions, GoChat, GoHome, GoSettings, GoTriggers, GoTwitch, LIST_CONTEXT,
    ListActivate, ListOpenMenu, ListSelectNext, ListSelectPrev, NewAction, Quit, ResetZoom,
    RunFocused, SHELL_CONTEXT, SHORTCUTS, STEP_DRAG_CONTEXT, SaveFocused, ShortcutEntry,
    StepDragCancel, ToggleEventFeed, ToggleLiveChat, ZoomIn, ZoomOut, canonical_chord, chord_caps,
    chord_is_bindable, effective_chord, platform_default_aliases, platform_default_chord,
    reapply_key_bindings, register_key_bindings, shortcut_entry,
};
pub use app_paths::app_paths;
pub use async_bridge::{
    BridgeFlow, Debounced, DialogFilter, ErrorSink, EventBatch, Generation, KeyedSnapshotWriters,
    Loadable, RuntimeGone, SLIDER_PERSIST_DEBOUNCE, SnapshotWriter, WriteOutcome, attach_to_window,
    detached, drain_events, drain_subscription, on_runtime, open_external, open_path, optimistic,
    pick_file, pick_file_in, pick_folder, recv_event_batch, report_failure, run_async,
    run_async_entity, run_blocking, save_file,
};
pub use awake_state::{AwakeIndicator, AwakeState, AwakeTone};
pub use brand_mark::brand_mark;
pub use clipboard::copy_to_clipboard;
pub use error::DesktopError;
pub use instance_lock::{InstanceLock, LockOutcome, acquire_instance_lock};
pub use integration_names::{
    install_integration_declarations, integration_name, platform_display_name,
};
pub use interface_zoom::{INTERFACE_ZOOM, follow_interface_zoom};
pub use load_notice::{LoadNotice, NoticeWidth, load_notice};
pub use locale_fragment::locale_fragment;
pub use navigable_list::{
    ListCursor, ListStep, NavigableList, cursor_ring, forward_root_focus_to_list, list_keys,
    navigable_list, stepped_index,
};
pub use navigation::{
    NavRequested, Navigator, Screen, ScreenArgError, SettingsSection, TtsSection,
};
pub use navigation_guard::{LeaveTarget, NavigationGuard};
pub use presentation::{
    ANONYMOUS_DONOR_KEY, LanguageSinks, LocaleState, active_names_language, apply_display_formats,
    apply_language, catalog_language, date_names_language, install_presentation, seed_presentation,
};
pub use repo_failure::{
    FailureWording, ITEM_GONE, OPERATION_FAILED, REPO_MESSAGES, RepoFailure, VALUE_REJECTED,
};
pub use screen_shortcuts::{
    ScreenShortcuts, ScreenShortcutsHandle, ToggleReturn, toggle_destination,
};
pub use start_failure::{StartRemedy, start_failure_text, start_failure_tooltip};
pub use stay_awake::{
    ENABLED_BY_DEFAULT, HOLD_REASON_KEY, STAY_AWAKE, StayAwakeSetting, start_stay_awake,
};
pub use step_field_copy::{LABEL_PREFIX, OPTIONAL_PREFIX, scoped_copy, short_label};
pub use system_notices::{FallbackLog, NoticeText, show_off_thread, start_system_notices};
pub use transfer_port::{TransferPort, TransferRequest, TransferStatus};
pub use unsaved_work::{UnsavedWork, UnsavedWorkHandle};
pub use user_text::{ResolvedText, resolve_message, resolve_user_text, user_text_string};
pub use window_chrome::{
    APPLIES_LIVE, INTEGRATED_BY_DEFAULT, INTEGRATED_TITLEBAR, TITLEBAR_HEIGHT, TitlebarChoice,
    apply_titlebar_choice, forge_titlebar_shown, forge_window_controls_shown,
    repaint_on_decoration_change, requested_decorations, titlebar_height,
};
pub use window_presence::{PresenceGate, track_window_presence};
pub use zoom_control::{
    ZoomStep, choose_interface_zoom, current_zoom, install_zoom_control, step_interface_zoom,
    zoom_indicator_view,
};
