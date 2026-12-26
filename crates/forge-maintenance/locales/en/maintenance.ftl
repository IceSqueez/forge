## Home - hero section
pack_export_title = Export pack
pack_export_subtitle = Share actions with everything they need
pack_export_search_placeholder = Filter actions
pack_export_actions_label = Actions
pack_export_selected_count = { $count } selected
pack_export_writing = Writing the pack file...
pack_export_loading = Loading actions...
pack_export_load_failed = Could not load actions: { $error }
pack_export_no_actions = No actions to export yet
pack_export_no_matches = No actions match the filter
pack_export_name_label = Name
pack_export_name_placeholder = Pack name
pack_export_name_required = Required
pack_export_author_label = Author
pack_export_author_placeholder = Optional
pack_export_description_label = Description
pack_export_description_placeholder = Optional
pack_export_summary_label = Pack contents
pack_export_summary_empty = Pick at least one action
pack_export_summary_resolving = Collecting dependencies...
pack_export_summary_failed = Could not collect dependencies: { $error }
pack_export_kind_actions = Actions
pack_export_kind_triggers = Triggers
pack_export_kind_queues = Queues
pack_export_kind_scripts = Scripts
pack_export_kind_globals = Globals
pack_export_kind_clips = Sound clips
pack_export_kind_overlays = Overlays
pack_export_kind_media = Media files
pack_export_integrations_label = Required integrations
pack_export_integrations_none = None
pack_export_unresolved = References to missing items: { $count }
pack_export_names_not_followed = Names inside scripts and text fields are not followed, so the pack may miss what they refer to
pack_export_confirm_btn = Export
pack_export_dialog_filter = forge packs
pack_export_done = Pack saved to { $path }
pack_export_failed = Pack export failed: { $error }
pack_import_title = Import pack
pack_import_subtitle = Review what the pack adds before anything is written
pack_import_apply_to_all = Apply to all
pack_import_items_label = Pack items
pack_import_item_count = { $count } items
pack_import_empty = This pack has no items
pack_import_pack_label = Pack
pack_import_author = by { $author }
pack_import_author_unknown = Author not given
pack_import_conflict_none = new
pack_import_conflict_id = same id
pack_import_conflict_name = same name
pack_import_conflict_archived = archived
pack_import_resolution_skip = Skip
pack_import_resolution_replace = Replace
pack_import_resolution_keep_both = Keep both
pack_import_warnings_label = Warnings
pack_import_warning_integration = Needs { $integration }, which this forge does not have
pack_import_warning_unknown_kind = Uses "{ $kind }", which this forge does not know
pack_import_warning_unresolved = Refers to { $namespace } "{ $value }", which the pack does not carry
pack_import_warning_external = Refers to { $namespace } "{ $value }" outside the pack
pack_import_warning_clip_silent = Sound clip "{ $clip }" comes without its sound file
pack_import_runs_code_notice = This pack contains content that runs code, sends data out or acts on your accounts. Review it before you import:
pack_import_runs_script = Script "{ $name }"
pack_import_runs_http = HTTP step in action "{ $action }"
pack_import_runs_script_step = Script step in action "{ $action }"
pack_import_runs_step = "{ $step }" step in action "{ $action }"
pack_import_runs_overlay = Overlay "{ $overlay }": { $file }
pack_import_limit_names = Names inside scripts and text fields are not followed, so they may refer to things this pack does not carry
pack_import_snapshot_note = Some items replace existing ones, so a safety backup of your data is taken first
pack_import_confirm_btn = Import
pack_import_applying = Importing...
pack_import_done = Pack imported: { $written } written, { $skipped } skipped
pack_import_done_restart = Pack imported: { $written } written, { $skipped } skipped. Restart forge to apply the rest
pack_import_reveal_snapshot = Show backup
pack_import_stale = forge data changed since the preview was built. Review the updated preview and import again
pack_import_failed = Nothing was imported: { $error }
pack_import_rollback_incomplete = The import failed and could not be fully undone: { $error }. Restore the safety backup from { $folder }
pack_import_rollback_incomplete_no_snapshot = The import failed and could not be fully undone: { $error }
setup_export_title = Export setup
setup_export_subtitle = Move your configuration to another machine
setup_export_carries = A setup carries your whole configuration: actions, triggers, queues, scripts, globals, sound clips, overlays, media, speech settings, voice aliases, hotkeys and settings.
setup_export_never_logins = It never carries logins. Connect your accounts again on the new machine.
setup_export_never_history = It never carries history: events, runs, chat, viewers, donations and bans stay here.
setup_export_never_machine = It never carries machine-specific settings such as audio devices, folders, window placement, the network server and HTTP trust. Set them again on the new machine.
setup_export_continue = Choose file...
setup_export_dialog_filter = forge setups
setup_export_done = Setup saved to { $path }
setup_export_failed = Setup export failed: { $error }
setup_confirm_title = Import this setup?
setup_confirm_subtitle = Your configuration will be replaced by the setup
setup_confirm_part_voice_aliases = Voice aliases
setup_confirm_part_filter_rules = Speech filter rules
setup_confirm_part_clip_hotkeys = Clip hotkeys
setup_confirm_part_settings = Settings
setup_confirm_replaces = ALL current configuration is replaced. Items that are not in the setup are removed.
setup_confirm_keeps = Logins, history and machine-specific settings stay as they are on this machine.
setup_confirm_snapshot = A safety backup of your current data is taken first.
setup_confirm_runs_code_notice = This setup contains content that runs code with your connected accounts. Review it before you import:
setup_confirm_btn = Replace configuration
setup_confirm_btn_busy = Importing...
setup_import_failed = Nothing was changed: { $error }
setup_import_done = Setup imported
setup_import_done_restart = Setup imported. Restart forge to apply all of it
setup_import_restart = Restart
setup_import_cleanup_failed = Setup imported, but { $count } leftover files could not be removed. See the log for details
setup_import_settings_skipped = { $count } settings were not imported: { $undeclared } unknown, { $machine_local } kept on this machine, { $undecodable } with an unreadable value. See the log for details
setup_import_rollback_incomplete = The setup import failed and could not be fully undone: { $error }. Restore the safety backup { $snapshot }
home_import_dialog_filter = forge files
common_import_failed = Import failed: { $error }

## Settings → Diagnostics pane
settings_diagnostics_export_preview_includes = It contains the Forge version, your OS and architecture, which integrations are installed and whether they are connected, your settings, the last { $runs } action runs, and the log itself.
settings_diagnostics_export_preview_excludes = It withholds access tokens and keys, account and channel names, endpoints and file paths, and chat messages. Withheld values read as { $stamp } - that is deliberate, not a truncated read.
settings_diagnostics_export_preview_lengths = Settings and action runs carry lengths and kinds instead of values, so nothing that was typed can be read back out of them.
settings_diagnostics_export_preview_script = { $count } lines in this file were written by the log step in your own actions and scripts. Forge did not choose that text - it sits in its own section so you can read it.
settings_diagnostics_export_preview_script_none = No lines in this file came from the log step in your own actions and scripts.
settings_diagnostics_export_preview_trace = Trace logging was active: this file contains { $count } full command lines, including everything viewers typed as arguments to your commands. Read them before you publish it.
settings_diagnostics_export_preview_trace_none = The log level is trace. No command has matched yet, but at trace every matched command is written to the log in full, including everything viewers type as arguments.
settings_diagnostics_export_preview_size = About { $size } KB.
settings_diagnostics_export_preview_elided = { $size } KB of older log lines did not fit the size limit and were left out; the newest lines were kept.

## Settings → About pane
crash_notice = forge closed unexpectedly last time.
crash_notice_report = Report
crash_notice_dismiss = Dismiss
problem_report_title = Report a problem
problem_report_crash_title = Report the crash
problem_report_lead = forge saves a diagnostic bundle to a folder and opens a new GitHub issue in your browser with your forge version and system info filled in. Nothing is sent until you submit the issue yourself.
problem_report_crash_lead = forge saves the crash details and a diagnostic bundle to a folder and opens a new GitHub issue in your browser with the crash summary filled in. Nothing is sent until you submit the issue yourself.
problem_report_files_note = The folder opens when you continue - drag its files into the issue. About the diagnostic bundle in it:
problem_report_issue_note = The issue page opens with this text filled in:
problem_report_confirm = Save files and open GitHub
problem_report_saved = Report files saved. Drag them from the opened folder into the GitHub issue.
problem_report_prepare_failed = Could not prepare the report: { $error }
problem_report_save_failed = Could not save the report files: { $error }

## Update notification
update_toast_available = forge { $version } is available
update_toast_open_action = Download
update_toast_downloading = Downloading forge { $version } - { $amount }
update_download_percent = { $percent }%
update_toast_ready = forge { $version } is ready. It installs when you quit.
update_toast_restart_action = Restart to update
update_toast_preparing = Preparing the update to forge { $version }...
update_toast_waiting_for_transfer = Waiting for the running backup or transfer to finish - forge { $version } installs when it does. Close again to quit without updating.
update_toast_restarting = Restarting to install forge { $version }
update_toast_download_failed = forge { $version } could not be downloaded.
update_toast_unverified = forge { $version } could not be verified, so it was not installed.
update_toast_handoff_failed = forge { $version } could not be prepared for install.
update_toast_retry_action = Retry
system_notice_backup_failed_title = Scheduled backup failed
system_notice_backup_failed_body = forge could not write a scheduled backup: { $reason }.
system_notice_backup_failed_open = Open settings
update_leftover_install = Another forge is installed for all users. Uninstall it so only one copy uses your data.
update_leftover_open_action = Open installed apps
update_report_updated = forge updated to { $version }
update_report_rolled_back = forge { $failed } { $reason }. Back on { $restored }.
update_report_rolled_back_data_restored = forge { $failed } { $reason }. Back on { $restored }, data restored.
update_report_rolled_back_data_failed = forge { $failed } { $reason }. Back on { $restored }, data not restored.
update_report_rollback_failed = forge { $failed } { $reason } and could not be undone. Reinstall forge.
update_report_installer_still_lists = Windows may list { $failed } under Installed apps until the next update.
update_report_not_applied = forge { $version } not installed: { $reason }.
update_reason_crashed = crashed on start
update_reason_no_health_signal = did not start in time
update_reason_launch_failed = could not be started
update_reason_parent_still_running = forge did not close in time
update_reason_installer_failed = the installer reported an error
update_reason_installer_timed_out = the installer did not finish in time
update_reason_malformed_payload = the downloaded update was damaged
update_reason_file_operation = forge files could not be replaced
update_reason_interrupted = the update was interrupted

## Settings → Storage pane
settings_storage_transfer_busy_hint = Another export, import or restore is in progress. Finish or cancel it first.
settings_storage_backup_done = Backup saved to { $path }
settings_storage_backup_failed = Backup failed: { $error }
settings_storage_passphrase_title = Encrypt backup
settings_storage_passphrase_subtitle = A new passphrase is asked for every backup
settings_storage_passphrase_warning = forge never stores this passphrase. If you forget it, nobody can recover it and this backup becomes unusable.
settings_storage_passphrase_label = Passphrase
settings_storage_passphrase_placeholder = Enter a passphrase
settings_storage_passphrase_hint = At least { $min } characters
settings_storage_passphrase_too_short = Use at least { $min } characters
settings_storage_passphrase_confirm_label = Confirm passphrase
settings_storage_passphrase_confirm_placeholder = Enter it again
settings_storage_passphrase_mismatch = Passphrases do not match
settings_storage_passphrase_confirm_btn = Create backup
backup_schedule_label = Backup schedule
backup_schedule_change_btn = Change passphrase
backup_schedule_run_done = Backup saved to the backup folder
backup_schedule_status_off = Off - last backup: { $last }
backup_schedule_status_paused = Paused while a restore is pending
backup_schedule_status_running = Backing up now...
backup_schedule_status_scheduled = Last backup: { $last } - next at { $next }
backup_schedule_status_last = Last backup: { $last }
backup_schedule_status_failing = { $attempts ->
    [one] Failing since { $since }: { $reason }
   *[other] Failing since { $since }, { $attempts } attempts: { $reason }
}
backup_schedule_failure_destination_missing = the backup folder is missing
backup_schedule_failure_destination_not_writable = the backup folder is not writable
backup_schedule_failure_disk_full = the disk is full
backup_schedule_failure_inside_scope = the backup folder is inside the data folder
backup_schedule_failure_key_missing = the schedule passphrase key is missing
backup_schedule_failure_key_unreadable = the stored schedule passphrase key is damaged, set the passphrase again
backup_schedule_failure_key_outdated = the backup key uses a retired key type, renew it with "Renew key" in the backup schedule settings
backup_schedule_failure_snapshot_failed = the backup could not be written
backup_schedule_failure_state_not_saved = the backup was written but its state could not be saved
backup_schedule_failure_interrupted = the backup was interrupted
backup_schedule_storage_used_label = Storage used
backup_schedule_storage_used_hint = Size on disk of each part of the data folder.
backup_schedule_storage_used_unknown = -
backup_schedule_storage_used_database = Database
backup_schedule_storage_used_media = Media
backup_schedule_storage_used_voices = Voices
backup_schedule_storage_used_overlays = Overlay files
backup_schedule_storage_used_assets = Action files
backup_schedule_storage_used_logs = Logs
backup_schedule_storage_used_backups = Backups
backup_schedule_storage_used_destination = Backup folder
backup_schedule_interval_label = Interval
backup_schedule_interval_hint = Minutes between scheduled backups, { $min }-{ $max }.
backup_schedule_keep_newest_label = Backup retention
backup_schedule_keep_newest_hint = How many of the newest scheduled backups to keep, { $min }-{ $max }.
backup_schedule_keep_daily_label = Daily backups
backup_schedule_keep_daily_hint = Also keep one scheduled backup per day for this many days, { $min }-{ $max }; 0 turns this off.
backup_schedule_range_error = Enter a whole number from { $min } to { $max }
backup_schedule_unit_minutes = { $count ->
    [one] minute
   *[other] minutes
}
backup_schedule_unit_backups = { $count ->
    [one] backup
   *[other] backups
}
backup_schedule_unit_days = { $count ->
    [one] day
   *[other] days
}
backup_schedule_contents_label = Contents
backup_schedule_contents_hint = Unchecked parts are left out of scheduled backups; restoring one keeps them as they are on this machine.
backup_schedule_category_database = Database and credentials key
backup_schedule_category_database_reason = always included
backup_schedule_category_media = Media
backup_schedule_category_voices = Voices
backup_schedule_category_overlays = Overlay files
backup_schedule_category_assets = Action files
backup_schedule_folder_label = Backup folder
backup_schedule_folder_hint = Scheduled backups are written here. Only the default folder is created when missing.
backup_schedule_folder_choose = Choose...
backup_schedule_folder_reset = Use default
backup_schedule_persist_failed_reason = Could not save the backup schedule setting: { $reason }
backup_schedule_load_failed = Could not load the backup schedule settings, so editing is off to protect them: { $reason }
backup_schedule_key_failed = Could not set the schedule passphrase: { $error }
backup_schedule_setup_title = Protect scheduled backups
backup_schedule_setup_subtitle = Asked once - scheduled backups then run on their own
backup_schedule_setup_warning = forge forgets this passphrase and keeps only a locked restore key. Restoring a scheduled backup asks for it; if you forget it, nobody can recover those backups.
backup_schedule_setup_confirm_btn = Turn on schedule
backup_schedule_change_title = Change schedule passphrase
backup_schedule_change_subtitle = New scheduled backups use the new passphrase
backup_schedule_change_warning = Backups made before this change still open only with the old passphrase. Keep it while you still need those backups.
backup_schedule_change_confirm_btn = Change passphrase
backup_schedule_change_current_label = Current passphrase
backup_schedule_change_current_placeholder = Enter the current passphrase
backup_schedule_change_new_label = New passphrase
backup_schedule_change_wrong_current = The current passphrase is not correct
backup_schedule_change_done = Schedule passphrase changed
backup_schedule_renew_btn = Renew key
backup_schedule_renew_notice = Renew the backup key. Scheduled backups cannot run until you confirm the schedule passphrase once.
backup_schedule_renew_title = Renew the backup key
backup_schedule_renew_subtitle = Scheduled backups now use a stronger key type
backup_schedule_renew_warning = Your passphrase stays the same. Earlier scheduled backups still open with it.
backup_schedule_renew_confirm_btn = Renew
backup_schedule_renew_done = Backup key renewed
safety_copies_label = Safety copies
safety_copies_hint = Copies forge makes on its own before a Restore, a pack or setup import and an update, so you can go back.
safety_copies_mode_keep_newest = Keep the newest
safety_copies_mode_delete_after_days = Delete after
safety_copies_mode_never = Never delete
safety_copies_unit_copies = { $count ->
    [one] copy
   *[other] copies
}
safety_copies_unit_days = { $count ->
    [one] day
   *[other] days
}
safety_copies_usage_label = Stored safety copies
safety_copies_usage = { $count ->
    [one] { $count } copy - { $size }
   *[other] { $count } copies - { $size }
}
safety_copies_usage_unknown = -
safety_copies_clean_up_btn = Clean up now
safety_copies_clean_up_btn_busy = Cleaning up...
safety_copies_clean_up_confirm_title = Delete all safety copies?
safety_copies_clean_up_confirm_body = Every safety copy in the data folder is deleted, except ones still needed by an update in progress or an unfinished restore. Your backups are not touched. You will not be able to go back to the state before an earlier Restore, import or update.
safety_copies_clean_up_confirm_action = Delete safety copies
safety_copies_saved = Safety copy setting saved
safety_copies_nothing_to_remove = There are no safety copies to delete - copies still needed by an update in progress or an unfinished restore are kept
safety_copies_freed = { $count ->
    [one] Deleted { $count } safety copy - freed { $size }
   *[other] Deleted { $count } safety copies - freed { $size }
}
safety_copies_not_deleted = { $count ->
    [one] Could not delete a safety copy ({ $name }): { $reason }
   *[other] Could not delete { $count } safety copies, first { $name }: { $reason }
}
safety_copies_change_deferred = Setting saved - a backup or transfer is running, so safety copies will be trimmed the next time forge starts.
safety_copies_clean_up_deferred = A backup or restore is running - try again when it finishes.
safety_copies_change_failed = Could not apply the safety copy setting: { $error }
safety_copies_clean_up_failed = Could not clean up safety copies: { $error }
restore_dialog_filter = forge backups
restore_passphrase_title = Unlock backup
restore_passphrase_subtitle = Enter the passphrase this backup was created with
restore_passphrase_label = Passphrase
restore_passphrase_placeholder = Backup passphrase
restore_passphrase_hint = Nothing changes until the backup is unlocked and you confirm the restore.
restore_passphrase_submit = Unlock
restore_passphrase_submit_busy = Unlocking...
restore_confirm_title = Restore this backup?
restore_confirm_subtitle = All current data will be replaced by the backup
restore_confirm_created = Created
restore_confirm_forge_version = forge version
restore_confirm_schema = Database schema
restore_confirm_snapshot_kept = Your current data is kept as a pre-restore snapshot in the backups folder.
restore_confirm_closes = forge will close now and start again by itself to finish the restore.
restore_confirm_relogin = Accounts may ask you to log in again if their logins were refreshed after this backup was made.
restore_confirm_one_machine = Never run the same restored logins on two machines at once - it breaks the login chain on both.
restore_confirm_btn = Restore and restart
restore_confirm_btn_busy = Scheduling...
restore_confirm_subtitle_scoped = The parts this backup holds will be replaced
restore_confirm_scope_replaced = Replaced from the backup: { $parts }
restore_confirm_scope_kept = Not in this backup, left as they are: { $parts }
restore_close_cancelled = Restore cancelled - your current data was not changed.
restore_close_yielded_to_update = An update is being installed, so the restore was cancelled. Restart to finish the update, then restore.
restore_close_cancel_failed = Restore cancelled, but its files could not be cleaned up: { $error }
restore_problem_not_a_bundle = This file is not a forge backup.
restore_problem_unknown_kind = This file holds a kind of forge data this version does not know.
restore_problem_newer_format = This backup was made in bundle format { $found }; this forge reads up to format { $supported }. Update forge first.
restore_problem_newer_schema = This backup holds database schema { $found }; this forge supports up to schema { $supported }. Update forge first.
restore_problem_schema_too_old = This backup's database (legacy schema { $found }) is too old to restore; open it once with forge { $release } first.
restore_problem_unrecognized_database = This backup's database is not one forge can open.
restore_problem_unknown_encryption = This backup is encrypted in a way this forge does not know. Update forge first.
restore_problem_passphrase_required = This backup is encrypted. Enter its passphrase to restore it.
restore_problem_passphrase_too_short = The passphrase must be at least { $min } characters.
restore_problem_wrong_passphrase = Wrong passphrase
restore_problem_damaged = The file is damaged or incomplete and cannot be restored.
restore_problem_missing_key = This backup holds logins but not the key that decrypts them, so it cannot be restored.
restore_problem_update_in_progress = An update is ready or being installed. Restart forge to finish the update, then restore.
restore_problem_already_pending = A restore is already waiting for the next start.
restore_problem_unavailable = Restore cannot be scheduled right now. Try again in a moment.
restore_problem_failed = Something went wrong: { $error }
restore_problem_kind_mismatch = This file is a forge { $found }, not a { $expected }.
restore_problem_newer_documents = This file uses document format { $found }; this forge reads up to format { $supported }. Update forge first.
restore_problem_retired_documents = This file was exported by an older forge in document format { $found }; this forge reads only format { $supported }. Export it again from a current forge.
bundle_kind_full = full backup
bundle_kind_pack = pack
bundle_kind_setup = setup
import_busy_pack_title = Reading pack
import_busy_pack_detail = Checking the pack against your forge data.
import_busy_setup_title = Reading setup
import_busy_setup_detail = Unpacking the setup to show what it replaces.
import_busy_restore_title = Reading backup
import_busy_restore_detail = Checking the backup before it can be restored.
import_busy_already = Another import is still running. Wait for it to finish, then try again.
transfer_busy_already = Another backup, export, import or restore is still running. Wait for it to finish, then try again.
