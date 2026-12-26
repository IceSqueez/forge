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

## Settings → Appearance pane

settings_appearance_theme_label = Theme
settings_theme_active = ACTIVE
settings_appearance_density_label = Interface density
settings_appearance_density_subtitle = How much breathing room the interface gets - applies instantly
settings_appearance_density_compact = Compact
settings_appearance_density_compact_hint = Tighter spacing, more rows on screen
settings_appearance_density_cozy = Cozy
settings_appearance_density_cozy_hint = Balanced spacing (default)
settings_appearance_density_spacious = Spacious
settings_appearance_density_spacious_hint = Extra breathing room between elements
settings_theme_persist_failed = Failed to save theme
settings_density_persist_failed = Failed to save interface density
settings_appearance_scale_label = Interface scale
settings_appearance_scale_hint = Makes text and controls bigger or smaller on this computer - applies instantly
settings_appearance_scale_reset = Reset to 100%
settings_check_updates_failed = Could not open the releases page
settings_appearance_fonts_label = Fonts
settings_appearance_theme_hint = How Forge should look
settings_appearance_accent_label = Accent color
settings_appearance_accent_hint = Primary highlight across the UI
settings_accent_persist_failed = Failed to save accent color
settings_titlebar_label = Integrated title bar
settings_titlebar_hint_live = forge draws its own title bar and window controls. Turn off to use the system title bar
settings_titlebar_hint_restart = forge draws its own title bar and window controls. Applies after restart
settings_titlebar_restart_pending = Restart forge to apply the title bar change
settings_titlebar_persist_failed = Failed to save the title bar setting
settings_appearance_font_interface = INTERFACE
settings_appearance_font_monospace = MONOSPACE
settings_appearance_font_search = Search installed fonts
settings_appearance_font_default_body = Default (Inter)
settings_appearance_font_default_mono = Default (JetBrains Mono)
settings_appearance_font_persist_failed = Failed to save font
settings_theme_desc_violet_dark = Violet · dark
settings_theme_desc_storm = Storm
settings_theme_desc_light_mode = Light mode

## Settings → Language pane

settings_language_subtitle = Choose how Forge talks to you
settings_region_region = Region
settings_region_date_format = Date format
settings_region_time_format = Time format
settings_region_first_day = First day of week
settings_region_default = Region default ({ $value })
settings_region_persist_failed = Could not save the region setting
message_catalog_conflict = Some built-in text could not be loaded: { $problems }

## Settings → navigation sidebar

settings_page_title = Settings
settings_nav_group_preferences = PREFERENCES
settings_nav_group_engine = ENGINE
settings_nav_group_about = ABOUT
settings_nav_appearance = Appearance
settings_nav_general = General
settings_stay_awake_label = Stay awake while forge is running
settings_stay_awake_hint = Keeps the display and the system from sleeping while forge runs
settings_stay_awake_persist_failed = Could not apply the stay-awake setting
settings_nav_language_region = Language & region
settings_nav_shortcuts = Shortcuts
settings_nav_notifications = Notifications
settings_notifications_subtitle = What Forge tells you about
settings_notifications_action_failure_label = Show desktop toasts on errors
settings_notifications_action_failure_hint = OS-native notification on action failure
settings_notifications_connection_loss_label = Beep on disconnect
settings_notifications_connection_loss_hint = System sound when a platform/app loses connection
settings_notifications_scheduled_backup_failure_label = Notify when a scheduled backup fails
settings_notifications_scheduled_backup_failure_hint = OS-native notification on the first failure of a scheduled backup
settings_notifications_persist_failed = Could not save the notification setting
settings_persist_failed = Could not save the setting. It will revert on restart.
settings_nav_audio = Audio

## Settings → Diagnostics pane

settings_diagnostics_section_title = Logs & diagnostics
settings_diagnostics_subtitle = Tail Forge runtime logs and export for support
settings_diagnostics_open_log_dir = Open logs folder
settings_diagnostics_export_bundle = Export diagnostic bundle
settings_diagnostics_clear_logs = Clear logs
settings_diagnostics_tail_empty = No log lines captured yet.
settings_diagnostics_tail_paused = New lines are paused while text is selected. Click the log to resume.
settings_diagnostics_clear_confirm_title = Clear logs?
settings_diagnostics_clear_confirm_body = Archived log files are deleted and today's log is emptied. This cannot be undone.
settings_diagnostics_clear_confirm_action = Clear logs
settings_diagnostics_cleared = Logs cleared
settings_diagnostics_clear_failed = Could not clear logs: { $error }
settings_diagnostics_exported = Diagnostic bundle saved to { $path }
settings_diagnostics_export_failed = Could not export diagnostic bundle: { $error }
settings_diagnostics_export_filter_text = Text
settings_diagnostics_level_label = Log level
settings_diagnostics_level_hint = Applies right away, no restart. Debug and trace grow the log fast on a busy stream.
settings_diagnostics_level_env_locked = The RUST_LOG environment variable is in charge for this run, so the level cannot be changed here.
settings_diagnostics_level_env_hatch = Logging starts at the default level until settings load, so the first moments of a launch are never captured at a raised level. To catch a startup bug, launch Forge with RUST_LOG=debug (or trace) set in the environment.
settings_diagnostics_level_targets = A trace reproduction stays readable if you raise one component instead of everything: RUST_LOG=info,forge::event=debug for the event trail, forge::trigger=debug for why a trigger did or did not fire, forge::command=trace for the full matched command line including what viewers typed.
settings_diagnostics_level_apply_failed = Could not switch the log level for this run.
settings_diagnostics_export_preview_title = Read this before you export
settings_diagnostics_export_preview_lead = This file is built to be attached to a public issue. Open it and read it before you post it anywhere.
settings_diagnostics_export_preview_confirm = Choose a file and export
settings_diagnostics_level_trace = Trace
settings_diagnostics_level_debug = Debug
settings_diagnostics_level_info = Info
settings_diagnostics_level_warn = Warn
settings_diagnostics_level_error = Error

## Settings → About pane

settings_about_title = About
settings_about_system_title = System info
settings_about_system_hint = Paste this into a bug report. It never includes host or user names, paths or network addresses.
settings_about_collecting = Collecting system info...
settings_about_unknown = unknown
settings_about_field_forge = forge
settings_about_field_build = Build
settings_about_field_os = OS
settings_about_field_kernel = Kernel
settings_about_field_cpu = CPU
settings_about_field_memory = Memory
settings_about_field_gpu = GPU
settings_about_field_gpu_backend = GPU backend
settings_about_field_displays = Displays
settings_about_field_audio_outputs = Audio outputs
settings_about_field_data_dir = Data folder size
settings_about_value_build_dev = dev
settings_about_value_build_release = release
settings_about_value_build_release_install = release, { $install }
settings_about_value_install_mac_bundle = macOS app bundle
settings_about_value_install_windows_user = Windows installer (per-user)
settings_about_value_install_windows_portable = Windows portable
settings_about_value_install_appimage = AppImage
settings_about_value_install_development = development build
settings_about_value_install_unsupported = unsupported platform
settings_about_value_install_unknown = unknown location
settings_about_value_install_mac_translocated = macOS app (translocated)
settings_about_value_install_read_only = read-only location
settings_about_value_install_windows_machine = Windows installer (all users)
settings_about_value_install_system_package = system package
settings_about_value_cpu_cores = { $model }, { $count } logical cores
settings_about_value_displays_scaled = { $displays } (window scale { $scale })
settings_about_value_audio_none = none
settings_about_value_audio_devices = { $count ->
    [one] { $count } device; forge uses: { $speech }
   *[other] { $count } devices; forge uses: { $speech }
}
settings_about_value_system_default = system default
settings_about_value_system_default_device = system default ({ $device })
settings_about_value_chosen_missing = { $fallback } - chosen device not connected
settings_about_report_problem = Report a problem
settings_version_license = Open-source · MIT OR Apache-2.0
settings_version_check_updates = Check for updates
settings_version_checking = Checking for updates...
settings_version_up_to_date = forge is up to date - checked at { $time }
settings_version_update_found = Update found - v{ $version }
settings_version_update_downloading = Update found - v{ $version }, downloading
settings_version_update_progress = Downloading v{ $version } - { $amount }
settings_version_check_failed = Could not check for updates
settings_version_open_releases = Open releases page

## Update notification

app_menu_quit = Quit forge

## Settings → Storage pane

settings_storage_section_title = Storage & backups
settings_storage_db_path_label = Database
settings_storage_backup_label = Backup
settings_storage_backup_btn = Backup now
settings_storage_backup_hint = Saves the whole data folder - database, credentials key, media, overlays, voices and assets - as one passphrase-encrypted file in the backups folder.
settings_storage_backup_btn_busy = Backing up...
common_reveal_in_folder = Reveal
settings_storage_restore_btn = Restore...
settings_storage_restore_btn_busy = Preparing...
settings_storage_backup_scheduled_hint = Writes a scheduled backup now with the schedule's contents and passphrase key - no passphrase is asked.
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
settings_storage_per_viewer_limit_label = Chat history per viewer
settings_storage_per_viewer_limit_hint = How many of each viewer's latest chat messages to keep in the database.
settings_storage_per_viewer_limit_custom = Custom
settings_storage_per_viewer_limit_unlimited = Unlimited
settings_storage_per_viewer_limit_unlimited_hint = { $days ->
    [one] No count limit - messages older than { $days } day are still deleted.
   *[other] No count limit - messages older than { $days } days are still deleted.
}
settings_storage_display_limit_label = Chat history shown on open
settings_storage_display_limit_hint = How many recent messages the chat shows; older ones drop off. Takes effect after a restart.
settings_storage_retention_label = Event log retention
settings_storage_retention_hint = How many days of event log history to keep in the database - { $min } to { $max }.
settings_storage_history_retention_label = Action history retention
settings_storage_history_retention_hint = How many days of action run history to keep in the database - { $min } to { $max }.
settings_storage_platform_data_notice = { $days ->
    [one] Data from Twitch, YouTube and Kick is kept for at most { $days } day, whatever the limits above are set to.
   *[other] Data from Twitch, YouTube and Kick is kept for at most { $days } days, whatever the limits above are set to.
}

## Settings → Queues pane

## Settings → Shortcuts pane

settings_shortcuts_subtitle = These shortcuts work only while the forge window is focused. System-wide combinations live under Hotkeys.
settings_shortcuts_unbound = Not bound
settings_shortcuts_load_failed = Could not load your saved shortcuts, so editing is off to protect them: { $reason }
settings_shortcuts_capture_prompt = Press a shortcut... Esc to cancel
settings_shortcuts_rebind = Change
settings_shortcuts_reset = Reset
settings_shortcuts_reset_all = Reset all to defaults
settings_shortcuts_fixed_section = Fixed keys
settings_shortcuts_fixed_enter = Confirm a form or dialog
settings_shortcuts_fixed_escape = Close a modal or cancel capture
settings_shortcuts_fixed_note = These keys are built in and cannot be rebound.
settings_hold_ceiling_section = Global hotkeys
settings_hold_ceiling_label = Close a stuck hold after
settings_hold_ceiling_placeholder = seconds
settings_hold_ceiling_unit = seconds
settings_hold_ceiling_off = Never closed automatically
settings_hold_ceiling_hint = When the system swallows a key release, the held hotkey releases itself after this long. Off leaves a hold open until a release arrives.
settings_hold_ceiling_invalid = Enter a whole number of seconds between { $min } and { $max }.
settings_shortcuts_error_needs_modifier = Combine the key with Ctrl, Alt or Meta, or pick an F-key - plain keys would interfere with typing.
settings_shortcuts_conflict_title = Shortcut already assigned
settings_shortcuts_conflict_body = { $chord } is currently assigned to “{ $owner }”. Reassign it? The previous shortcut becomes unbound.
settings_shortcuts_conflict_steal = Reassign

## Settings → WebSocket pane

settings_ws_title = WebSocket server
settings_ws_subtitle = Configure how overlays and third-party tools connect to Forge.
settings_ws_enable_label = Enable server
settings_ws_enable_description = Starts on app launch, hosts overlays, accepts WS clients
settings_ws_bind_section_title = Bind address
settings_ws_bind_section_subtitle = Which interface the server listens on
settings_ws_bind_localhost_title = Localhost only
settings_ws_bind_localhost_description = Only apps on this machine can connect. Browser sources in OBS and local Stream Deck plugins work normally. Safe default.
settings_ws_bind_lan_title = All interfaces (LAN)
settings_ws_bind_lan_description = Lets other devices on your network (phone, tablet, second PC) connect to Forge. Exposes the server to anyone on the same Wi-Fi or LAN.
settings_ws_badge_recommended = Recommended
settings_ws_badge_requires_confirmation = Requires confirmation
settings_ws_origins_section_title = Additional allowed origins
settings_ws_origins_subtitle = One per line. A page Forge serves itself is accepted automatically, including a browser source pointed at your machine's IP. Needed only for a page served from somewhere else - another host, or a domain name that reaches Forge through a proxy. Without a match the WebSocket handshake is rejected.
settings_ws_origins_unreadable = The saved list of extra allowed origins cannot be read, so the server accepts only the pages it serves itself. Editing is locked so the saved list is not overwritten.
settings_ws_load_failed = Could not load the WebSocket server settings: { $reason }
settings_ws_origins_placeholder = http://192.168.1.5:8081
settings_ws_origins_apply_btn = Apply
settings_ws_origins_invalid = Not a valid origin (scheme + host, optional port):
settings_ws_port_section_title = Port
settings_ws_port_subtitle = Default 8081 · range 1024-65535
settings_ws_token_section_title = Bearer token
settings_ws_token_clients_send = Clients send this in
settings_ws_auth_section_title = Authentication
settings_ws_auth_section_subtitle = Which clients need to authenticate
settings_ws_auth_require_ws_label = Require token for WebSocket clients
settings_ws_auth_require_ws_sublabel = Read-only clients need the bearer token too. Always enforced on a LAN bind, even with this off
settings_ws_auth_require_http_label = Require token for HTTP overlay files
settings_ws_auth_require_http_sublabel = Overlay URLs carry the overlay token as their first path segment: /overlays/<token>/...
settings_ws_overlay_token_title = Overlay token
settings_ws_overlay_token_subtitle = Read-only - lets a browser source load overlay files and nothing else
settings_ws_overlay_token_regen_title = Regenerate the overlay token?
settings_ws_overlay_token_regen_message = Every overlay URL changes and the old ones stop loading right away. Re-copy each overlay URL into its OBS browser source.
settings_ws_overlay_token_restore_failed = Regenerate failed and the previous overlay token could not be restored. The new token is now active - re-copy every overlay URL into its OBS browser source.
settings_ws_auth_cors_label = Allow CORS from any origin
settings_ws_auth_cors_sublabel = Disable to restrict to overlay browser sources only
settings_ws_overlay_section_title = Overlay host root
settings_ws_overlay_folder_prefix = Folder served at
settings_ws_browse_btn = Browse
settings_ws_lan_modal_title = Expose Forge to your network?
settings_ws_lan_phrase = expose to LAN
settings_ws_lan_modal_explanation = You're switching from 127.0.0.1 (localhost only) to 0.0.0.0 (all network interfaces). Other devices on your LAN - and anyone on the same Wi-Fi - will be able to reach the Forge server.
settings_ws_lan_modal_confirm_label = Expose to LAN
settings_ws_lan_bullet_phone = Phone / tablet / second PC can connect to overlays and the WS API
settings_ws_lan_bullet_token_warning = Anyone on your network can read all events and send chat messages if they know your bearer token
settings_ws_lan_bullet_public_wifi = If you're on public Wi-Fi (café, conference, hotel), do not enable this
settings_ws_lan_bullet_firewall = Your firewall must also allow the configured port for this to work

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

## Settings → Scripting pane

settings_scripting_title = Scripting & HTTP
settings_scripting_engine_section = Engine limits
settings_scripting_op_limit_label = Op-count limit
settings_scripting_op_limit_hint = Range 1 000 - 10 000 000 (default 100 000)
settings_scripting_engine_timeout_label = Timeout (ms)
settings_scripting_engine_timeout_hint = Range 50 - 10 000 (default 500)
settings_scripting_http_section = HTTP sandbox
settings_scripting_allowed_domains_label = Allowed domains
settings_scripting_allowed_domains_hint = Requests to unlisted domains are blocked. Wildcards: *.example.com
settings_scripting_domain_invalid = Enter a host name such as api.example.com or *.example.com
settings_scripting_domains_placeholder = e.g. api.example.com
settings_scripting_max_calls_label = Max calls per script
settings_scripting_max_calls_hint = Range 1 - 100 (default 10)
settings_scripting_http_timeout_label = Request timeout (ms)
settings_scripting_http_timeout_hint = Range 100 - 30 000 (default 5 000)
settings_scripting_max_response_label = Max response size (KiB)
settings_scripting_max_response_hint = Range 1 - 10 240 (default 1 024 KiB = 1 MiB)
settings_scripting_allow_local_label = Allow localhost / private IPs
settings_scripting_allow_local_description = Disables SSRF protections. Only enable for local development.
settings_scripting_core_allow_local_label = Allow localhost / private IPs
settings_scripting_core_allow_local_description = Disables SSRF protections for the HTTP request action. Only enable for local development.
settings_scripting_ssrf_warning = WARNING - disables SSRF protections. Only enable for local development.
settings_scripting_http_action_section = HTTP action
settings_scripting_range_error = Allowed: { $min } - { $max }
settings_scripting_persist_failed = Could not save the Scripting & HTTP setting. It will revert on restart.
settings_scripting_domains_load_failed = Could not load the allowed domains: { $reason }
settings_scripting_domains_save_failed = Could not save the allowed domains: { $reason }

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

widget_confirm_type_prefix = Type
widget_confirm_type_suffix = to confirm:
widget_confirm_esc_to_cancel = to cancel

## Widget - date time picker

## Widget - save indicator

## Widget - server bearer token

## Widget - server bind card

## Widget - picker modal

widget_picker_search_placeholder = Search...
widget_picker_no_results = No results.

## Widget - output device picker

widget_device_default_suffix = (default)
widget_device_default_label = { $name } { widget_device_default_suffix }
widget_device_test = Test

## Widget - console (script output)

## Settings - audio output

settings_audio_scanning = Scanning devices...
settings_audio_title = Output
settings_audio_output_devices = Output device
settings_audio_test_playing = Playing...
settings_audio_test_error = Test tone error: { $error }
settings_audio_persist_error = Failed to save device selection: { $error }

## Settings - audio routing

settings_audio_routing_title = Routing
settings_audio_routing_loading = Reading routing settings
settings_audio_routing_speech_label = Speech plays on
settings_audio_routing_speech_hint = Where synthesized speech is heard.
settings_audio_routing_clips_label = Sound clips play on
settings_audio_routing_clips_hint = Where soundboard clips are heard.
settings_audio_route_local = Local device
settings_audio_route_overlay = Audio overlay
settings_audio_route_both = Both
settings_audio_routing_destination = Audio overlay
settings_audio_routing_destination_none = None
settings_audio_routing_no_overlays = Create an overlay on the Overlays screen first.
settings_audio_routing_test = Test on overlay
settings_audio_routing_testing = Playing
settings_audio_routing_test_error = Overlay test failed: { $error }
settings_audio_routing_persist_error = Failed to save routing: { $error }
settings_audio_routing_in_effect = In effect now
settings_audio_routing_in_effect_fallback = { $route } - { $reason }
settings_audio_routing_fallback_unchosen = no audio overlay is chosen
settings_audio_routing_fallback_server_off = the server that carries overlay audio is not running
settings_audio_routing_fallback_unreadable = the chosen audio overlay could not be looked up
settings_audio_routing_fallback_missing = the chosen audio overlay no longer exists
settings_audio_routing_pages_none = No page connected
settings_audio_routing_pages_connected =
    { $count ->
        [one] { $count } page connected
       *[other] { $count } pages connected
    }
settings_audio_routing_pages_duplicate = Every connected page plays the same audio, so the clip is heard { $count } times on stream.

## Settings - voice gate

settings_voice_gate_title = Voice gate
settings_voice_gate_enable_label = Hold speech while you talk
settings_voice_gate_enable_hint = Pauses the speak queue whenever your microphone picks up sound above the threshold.
settings_voice_gate_input_devices = Input device
settings_voice_gate_scanning = Scanning devices...
settings_voice_gate_threshold_label = Threshold
settings_voice_gate_threshold_hint = Peak input level that counts as speech. The meter shows the live level.
settings_voice_gate_hold_label = Hold
settings_voice_gate_hold_hint = How long the queue stays held after you stop talking, in milliseconds.
settings_voice_gate_hold_placeholder = 800
settings_voice_gate_hold_range = Allowed: { $min }-{ $max } ms
settings_voice_gate_state_off = Off
settings_voice_gate_state_inactive = Listening - no speech detected
settings_voice_gate_state_active = Speech detected - queue held
settings_voice_gate_state_unavailable = Microphone unavailable: { $error }
settings_voice_gate_retry = Retry
settings_voice_gate_persist_error = Failed to save voice gate settings: { $error }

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

## Step and trigger names and descriptions

boot_warnings_toast =
    { $count ->
        [one] forge started with { $count } problem. Some features may not work.
       *[other] forge started with { $count } problems. Some features may not work.
    }
boot_warnings_open = Show details
boot_warnings_card_intro = These parts failed during the last start. Restart forge, and send a diagnostic bundle if the problem stays.
boot_warning_scripts = Scripts could not be loaded. Script steps will fail until the next successful start.
boot_warning_core_sub_actions = Built-in action steps were not registered. Actions that use them will fail.
boot_warning_scheduled_run_sub_actions = Scheduled-run steps were not registered.
boot_warning_donation_sub_actions = Donation steps were not registered.
boot_warning_latest_value_sub_actions = Latest-value steps were not registered.
boot_warning_core_triggers = Built-in triggers were not registered. Actions that rely on them will not fire.
boot_warning_soundboard_sub_actions = Soundboard steps were not registered.
boot_warning_speech_sub_actions = Speech steps are unavailable. Actions that speak will fail.
boot_warning_trigger_defaults = Some trigger defaults could not be saved.
boot_warning_queues = Queues could not be loaded. forge started with no queues, so queued actions will not run.
boot_warning_overlay_types = Some overlay types were not registered.
boot_warning_bot_accounts = Bot accounts could not be loaded. Bot messages may be spoken or counted as viewers.
boot_warning_voice_gate = Voice gate settings could not be loaded. The voice gate stays off.
boot_warning_voice_aliases = Voice aliases could not be loaded. Default voices are used.
boot_warning_server_bind_address = The WebSocket server stayed off because its saved bind address is not a valid IP address. Fix it in Settings > WebSocket.
settings_language_persist_failed = Failed to save language

## Shared load notice

settings_storage_limits_loading = Loading storage limits...
settings_diagnostics_level_loading = Loading the log level...
