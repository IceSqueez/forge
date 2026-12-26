## Boot - splash and data-open failure screens

boot_starting = Starting...
boot_finishing_restore = Finishing the restore...
boot_upgrade_title = Update required
boot_upgrade_body = Your forge data uses schema version { $found }, newer than this build's version { $expected }. Update forge to the latest release to open it.
boot_upgrade_reassure = Your data is safe and untouched.
boot_retry = Retry
boot_failure_title = Couldn't open your data
boot_failure_cause = The data folder is unreachable or another program is holding the database. Check the disk, close anything using the forge data folder, then retry.
boot_failure_details = Details:
boot_failure_reassure = Your data is safe. If this keeps happening, please report it.
boot_pre_baseline_title = Open your data in an earlier version first
boot_pre_baseline_body = This data folder was last used by a forge older than { $release } (database schema version { $found }). Open it once in forge { $release } first, then start this version again.
boot_pre_baseline_reassure = Nothing was changed. Your data is untouched.
boot_pre_baseline_open_folder = Open data folder
boot_pre_baseline_quit = Quit

## Common actions shared across all screens

common_cancel = Cancel
common_copy = Copy

## Navigation - screen labels (breadcrumb + sidebar)

nav_script_editor = Scripts

## Navigation - sidebar section headers

nav_section_audience = AUDIENCE
nav_section_automation = AUTOMATION

## Navigation - sidebar item labels

nav_item_home = Home
nav_item_chat = Chat
nav_item_actions = Actions
nav_item_triggers = Triggers
nav_item_queues = Queues
nav_item_event_feed = Event feed
nav_item_globals = Globals
nav_item_soundboard = Soundboard
nav_item_tts = Text-to-Speech
nav_item_overlays = Overlays
nav_item_ws_server = WebSocket server
nav_item_settings = Settings

## Home - event loss card and footer badge

event_loss_footer_badge = { $count } dropped
footer_connected = { $connected }/{ $total } connected
footer_uptime = { $uptime } uptime
event_loss_tooltip_title = Events lost since start
event_loss_tooltip_row = { $consumer } ({ $tier }) - { $detail }
stay_awake_footer_label = Awake

## Settings → Language pane

message_catalog_conflict = Some built-in text could not be loaded: { $problems }

## Settings → navigation sidebar

settings_persist_failed = Could not save the setting. It will revert on restart.

## Update notification

app_menu_quit = Quit forge

## Settings → Storage pane

common_reveal_in_folder = Reveal
restore_boot_applied = Backup restored. Your previous data was kept in { $path }
restore_boot_rolled_back = The restore was not applied and your data was left as it was: { $reason }
restore_boot_deferred = A restore is still pending and was not applied: { $reason }
restore_rollback_interrupted = it was interrupted
restore_rollback_staging_missing = the prepared backup files were missing
restore_rollback_marker_unreadable = its bookkeeping file was unreadable
restore_deferral_update = an update is being installed first. It will be applied on a later start.
restore_deferral_instance_lock = another forge may be running. Close every forge window and start it again.
credentials_key_loss_toast =
    { $count ->
        [one] The credentials key was missing - { $count } saved login can't be read. Sign in again on the Platforms screens.
       *[other] The credentials key was missing - { $count } saved logins can't be read. Sign in again on the Platforms screens.
    }

## Settings → Queues pane

## Settings → Shortcuts pane

settings_shortcuts_unbound = Not bound
settings_shortcuts_load_failed = Could not load your saved shortcuts, so editing is off to protect them: { $reason }
settings_shortcuts_error_needs_modifier = Combine the key with Ctrl, Alt or Meta, or pick an F-key - plain keys would interfere with typing.

## Actions - footer

## Actions - ESC hint

## Actions - sub-action config sections

## Actions - trigger picker (side-sheet)

## Actions - trigger category display names (section headers)

## Actions - trigger kind labels

## Actions - trigger kind summaries

## Action editor - breadcrumb / tree pane / detail pane

actions_var_picker_open = Variable
actions_var_picker_search = Search variables
actions_var_picker_empty = No variables are available at this step
actions_var_picker_no_format = No format

## Action editor - run history

action_editor_run_history_outcome_failed = Failed

## Action editor - sub-action / trigger pickers

picker_favorites = Favorites
picker_favorites_empty = Star items to pin them here for quick access

## Action editor - sub-action card titles

action_editor_kind_sub_action = Step

## Triggers registry - page header / filters

triggers_search_placeholder = Search triggers...
triggers_filter_hotkey = Hotkey

## Triggers registry - rename dialog

## Actions and triggers lists - bulk selection

bulk_selected_count = { $count } selected
bulk_enable_selected = Enable { $count } selected
bulk_disable_selected = Disable { $count } selected
bulk_delete_selected = Delete { $count } selected
bulk_clear = Clear

## Actions modals - placeholder literals

actions_name_placeholder = My automation

## TTS Filters - pipeline settings

## Voice Aliases - delete confirm

tts_aliases_viewer_taken = This viewer already has a voice alias - edit that one instead.
common_delete = Delete
common_undo = Undo

## Voice Aliases - preview

## Soundboard - header / modal

soundboard_error_source_missing = The source file for { $name } is gone.
soundboard_error_clip_gone = That sound is no longer in the soundboard.
soundboard_import_unsupported = { $file } is not a sound format forge can play.
soundboard_import_type_mismatch = { $file } has the extension { $named } but its content is { $detected }.
soundboard_import_too_large = { $file } is { $size }, over the { $limit } limit for sounds.

## Soundboard - device load error

## Soundboard - audio player error

## Soundboard - feedback

## Queues - built-in queue descriptions

## TTS engines - unknown engine fallback

## Platforms overview

## Platforms - feature chips

## OBS panel

## Server screen

server_not_running = Not running
server_btn_restart = Restart
server_btn_restarting = Restarting...
server_btn_regenerate = Regenerate

## VTube Studio platform detail

## Stream apps overview

## Script Editor - page / toolbar

script_editor_breadcrumb_automation = Automation
script_editor_discard_title = Discard unsaved changes?
script_editor_discard_body = This script has unsaved edits. Continue and lose them, or stay to keep editing.
script_editor_discard_confirm = Discard
script_editor_discard_cancel = Keep editing
script_editor_discard_esc_hint = to keep editing

## Script Editor - run modal

script_editor_health = { $ok }/{ $total } healthy

## Action telemetry - stat column headers

## Action editor - validation errors

## Integration detail - OBS / quick-action

option_hint_visible = visible
option_hint_loaded = loaded
option_hint_active = active
option_hint_locked = locked

## Widget - chat row

## Widget - server file list

## Widget - server confirm modal

widget_confirm_esc_to_cancel = to cancel

## Widget - date time picker

## Widget - save indicator

## Widget - server bearer token

## Widget - server bind card

## Widget - picker modal

widget_picker_search_placeholder = Search...
widget_picker_no_results = No results.

## Widget - console (script output)

## Widget - layout chrome

## Widget - volume slider

## Locale-aware formatting - month abbreviations (en)

## Locale-aware formatting - relative time

## Storage error screen

## Hotkeys - bindings

hotkeys_capture_prompt = Press the key combination...

## Overlays - toasts + delete

overlays_icon_importing = Importing the image into the library...
config_form_choice_any = Any
config_form_choice_custom = use typed value

## Overlays - event wiring

nav_item_integrations = Integrations
integration_category_streaming = Streaming
integration_category_streaming_blurb = Chat and events from the platforms you stream on
integration_category_donations = Donations
integration_category_donations_blurb = Support from your viewers through donation services
integration_category_apps = Apps
integration_category_apps_blurb = Desktop apps Forge controls over a local WebSocket
integration_category_community = Community
integration_category_community_blurb = Post to your community outside the stream
integration_category_audio = Audio
integration_category_audio_blurb = Speech and sound, built into Forge
integration_category_controls = Controls
integration_category_controls_blurb = Physical and system inputs that fire triggers
integration_category_tools = Tools
integration_category_tools_blurb = Browser sources and the local API, built into Forge
integration_twitch_description = Chat, EventSub, channel points, bits, raids
integration_youtube_description = Live chat, super chats, memberships
integration_kick_description = Chat, subs, channel events
integration_donatello_description = Donations through the Donatello panel API
integration_monobank_description = Top-ups of a monobank jar
integration_obs_description = Scenes, sources, audio, recording
integration_vtube_description = Model hotkeys, expressions, items
integration_discord_description = Go-live posts and event mirrors via webhooks
integration_midi_description = Notes, CC and faders from controllers
integration_hotkey_description = OS-wide shortcuts, even when Forge is hidden
integration_core_tts_description = Voices, aliases, speak queue
integration_core_soundboard_description = Clips from pads, hotkeys, actions
integration_core_overlays_description = Browser sources for alerts and widgets
integration_core_server_description = Local API for overlays and tools
integration_kick_disclaimer_short = Chat via unofficial WebSocket - may break
integration_kick_disclaimer = Chat is read through Kick's unofficial WebSocket and may break without notice.
integration_activity_discord = { $count ->
    [one] { $count } webhook ready
   *[other] { $count } webhooks ready
}
integration_activity_midi = { $count ->
    [one] { $count } device
   *[other] { $count } devices
}
integration_activity_hotkey = { $count ->
    [one] { $count } binding
   *[other] { $count } bindings
}
integration_disable_reason = integration disabled

## Shell - leaving a screen with unsaved changes
shell_unsaved_leave_title = Leave with unsaved changes?
shell_unsaved_leave_body = This screen has edits that were never saved. Save them before leaving, discard them, or stay to keep editing.
shell_unsaved_leave_cancel = Keep editing
shell_unsaved_leave_save = Save and leave
shell_unsaved_leave_discard = Discard
