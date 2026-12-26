## Actions - page header / breadcrumb

actions_breadcrumb_automation = Automation
actions_breadcrumb_actions = Actions
actions_filter_all = All
actions_group_ungrouped = Ungrouped
actions_filter_chat = Chat
actions_filter_timers = Timers
actions_filter_points = Points
actions_search_placeholder = Search actions...
actions_stat_actions = actions
actions_stat_enabled = enabled
actions_stat_disabled = disabled
actions_empty = No actions yet

## Actions - detail panel

actions_detail_empty_title = No action selected
actions_detail_empty_hint = Select an action from the list to view its details.

## Actions - context menu

actions_menu_rename = Rename...
actions_menu_duplicate = Duplicate
actions_menu_enable = Enable
actions_menu_disable = Disable
actions_menu_delete = Delete...

## Actions - add-action modal

actions_modal_new_action_title = New action
actions_modal_edit_action_title = Edit action
actions_modal_section_name = NAME
actions_modal_section_group = GROUP
actions_modal_section_queue = QUEUE
actions_modal_section_description = DESCRIPTION
actions_modal_section_behavior = BEHAVIOR
actions_modal_enabled_label = Enabled
actions_modal_enabled_desc = Action runs when a trigger fires.
actions_modal_concurrent_label = Bypass queue limit
actions_modal_concurrent_desc = Runs right away, as if its queue allowed parallel runs. Its own steps still run in order.
actions_modal_bypass_label = Bypass queue pause
actions_modal_bypass_desc = Always run even if queue is paused.
actions_modal_random_pick_label = Random pick
actions_modal_random_pick_desc = Run ONE random step per trigger instead of all.
actions_modal_create_btn = Create action
actions_modal_save_btn = Save changes
actions_modal_cancel_btn = Cancel

## Actions - add-sub-action modal / step chips

actions_sub_no_config = This step has no settings.
actions_sub_select_placeholder = Select...
actions_sub_select_empty = No options available

## Action editor - breadcrumb / tree pane / detail pane

action_editor_loading = Loading action...
action_editor_no_description = No description
action_editor_test_run = Test run
action_editor_duplicate = Duplicate
action_editor_export = Export as pack...
action_editor_edit = Edit
action_editor_menu_delete = Delete action
action_editor_add_trigger = Add trigger
action_editor_add_step = Add step
action_editor_health_unknown_var = Uses %{ $name }%, which no trigger provides and no earlier step produces
action_editor_health_produced_later = Uses %{ $name }%, but it is only produced by a later step
action_editor_health_isolated_sibling = Uses %{ $name }%, produced by a sibling step that runs in isolation and does not share it
action_editor_health_some_triggers = Uses %{ $name }%, which only some of this action's triggers provide
action_editor_health_unverifiable_var = Uses %{ $name }%, which no declared trigger provides; a trigger of this action does not declare its variables, so this cannot be checked
action_editor_health_last_run_failed = Last run failed: { $message }
action_editor_health_disabled = Integration disabled
action_editor_health_integration_disabled = { $name } is disabled
action_editor_step_disabled_prefix = { $name } is disabled - this step fails with{" "}
action_editor_health_failed = Integration failed
action_editor_health_integration_failed = { $name } failed to start
action_editor_health_date_format_not_datetime = The step formats %{ $name }% as a date, but this variable is not a date and time, so the pattern is ignored and the value shows as is
action_editor_health_invalid_date_pattern = The date pattern in %{ $name }:{ $pattern }% is invalid: { $reason }
action_editor_health_invalid_step_config = Step settings are invalid: { $message }
action_editor_health_undecodable_step = Nested step { $position } cannot be read; it is kept as stored and skipped when the action runs
action_editor_step_failed_notice = { $name } failed to start - this step fails until it runs
action_editor_health_ok = Healthy: all references resolve, last run passed
action_editor_health_warn = Static warning
action_editor_health_error = Error
action_editor_overlay_order_warning = Overlay rows may arrive out of order
action_editor_overlay_order_warning_hint = This action feeds an order-sensitive overlay while its runs can overlap: its queue runs several actions at once or the action bypasses its queue limit. A queue with concurrency 1 and an action that keeps its queue limit preserve the order.
action_editor_branch_modal_hint = Edit this branch from the step list below
action_editor_branch_empty = No steps yet · click Add step to start
action_editor_no_steps = This action has no steps yet
action_editor_breadcrumb_steps = Steps
action_editor_branch_then = Then
action_editor_branch_else = Else
action_editor_branch_body = Body
action_editor_branch_default = Default
action_editor_branch_fallback = Branch
action_editor_branch_case = Case { $number }
action_editor_branch_chain = Chain
action_editor_add_case = Add case
action_editor_case_multi = multi-value match (read-only)
action_editor_case_match_placeholder = match value
action_editor_branch_cap = Max nesting depth reached · cannot nest deeper here
action_editor_no_triggers = No triggers · click Add trigger to start
action_editor_section_triggers_count = TRIGGERS · { $count }
action_editor_sub_actions_count = { $count ->
    [one] { $count } step
   *[other] { $count } steps
}
actions_sub_file_browse = Browse
actions_sub_files_root_label = Files folder
actions_sub_files_root_hint = File steps only use paths relative to this folder - absolute paths and ".." are refused.
actions_sub_files_root_open = Open folder
actions_sub_files_root_create_failed = Could not create the files folder: { $reason }
actions_sub_datetime_pick = Pick
actions_sub_datetime_now = Now
actions_sub_datetime_set = Set
action_editor_sub_count = { $count ->
    [one] { $count } step
   *[other] { $count } steps
}
action_editor_enabled = Enabled
action_editor_disabled = Disabled

## Action editor - execution stats

action_stat_last_fired = LAST FIRED
action_stat_runs_today = RUNS · TODAY
action_stat_avg_time = AVG TIME
action_stat_errors_7d = ERRORS · 7d
action_stat_avg_ms = { $count } ms
action_stat_avg_none = -
action_stat_execution = EXECUTION

## Action editor - run history

action_editor_run_history = Run history...

## Action editor - step menu

action_editor_step_menu_edit = Edit step...
action_editor_step_menu_duplicate = Duplicate
action_editor_step_menu_move_top = Move to top
action_editor_step_menu_move_bottom = Move to bottom
action_editor_step_menu_delete = Delete step
actions_step_disable = Disable
actions_step_enable = Enable
actions_step_continue_on_error = Continue on error
actions_step_continue_on_error_hint = Keep running later steps if this one fails
actions_step_subtitle = Step {$index} of {$total} · edit configuration
actions_step_advanced = ADVANCED
actions_step_condition_label = RUN ONLY IF (condition)
actions_step_condition_hint = Leave empty to always run this step

## Action editor - sub-action / trigger pickers

action_editor_this_action = this action
action_editor_recent_triggers = Recent
action_editor_picker_add_sub_title = Add step
action_editor_picker_inserting_into = Inserting into
action_editor_picker_sub_count = · { $count ->
    [one] { $count } step
   *[other] { $count } steps
}
action_editor_picker_footer_hint = Added with smart defaults - edit inline after
action_editor_picker_search = Search { $count } steps...
action_editor_picker_fires = Fires
action_editor_picker_available_count = · { $count } available
action_editor_trigger_picker_footer_hint = Creates a new trigger of the chosen kind and links it

## Action editor - sub-action card titles

action_editor_option_missing = Not found
action_editor_step_setting_on = on
action_editor_step_setting_off = off

## Actions and triggers lists - bulk selection

bulk_delete_actions_title = { $count ->
    [one] Delete { $count } action?
   *[other] Delete { $count } actions?
}
bulk_delete_actions_body = This will remove the selected actions and all of their steps and triggers. Any pending scheduled runs of these actions will be cancelled too.
bulk_deleted_actions_toast = { $count ->
    [one] Deleted { $count } action
   *[other] Deleted { $count } actions
}

## Actions modals - placeholder literals

actions_group_placeholder = Examples
actions_description_placeholder = Plays a sound, shows overlay alert...

## Actions - list states, toasts, delete confirm

actions_tree_loading = Loading actions...
actions_loading_queues = Loading queues...
actions_no_queue = No queue available
actions_toast_error = Actions: { $message }
actions_duplicate_name_suffix = (copy)
actions_rename_taken = Name '{ $name }' is already taken
actions_deleted_toast = Deleted '{ $name }'
actions_step_removed_toast = Step removed
actions_trigger_unlinked_toast = Trigger unlinked
actions_delete_title = Delete action?
actions_delete_body = This will remove the action and all of its steps and triggers.
actions_delete_body_with_note = This will remove the action and all of its steps and triggers. { $note }
actions_delete_scheduled_runs = { $count ->
    [one] Its { $count } pending scheduled run will be cancelled too.
   *[other] Its { $count } pending scheduled runs will be cancelled too.
}
actions_delete_scheduled_runs_unknown = Any pending scheduled runs of this action will be cancelled too.

## Script Editor - page / toolbar

sub_action_condition_prefix = if

## Overlays - toasts + delete

actions_overlay_show_sound_own = Overlay's own sound
actions_chat_target_every_platform = Every connected platform
actions_overlay_show_media_helper = Left empty, the overlay's own setting is used.
actions_overlay_content_helper = The overlay shows exactly what these fields send - an empty field stays empty.
actions_overlay_content_blank_warning = Every field here is empty, so the overlay will show nothing from this step.

## Step and trigger names and descriptions

action_editor_options_load_failed = Some pickers could not be loaded and may be incomplete. Details are in the log.
