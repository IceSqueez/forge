## Triggers registry - page header / filters

triggers_breadcrumb_automation = Automation
triggers_breadcrumb_triggers = Triggers
triggers_usage_used = Used
triggers_usage_unused = Unused
triggers_stat_instances = instances
triggers_stat_used = used
triggers_stat_disabled = disabled
triggers_platform_clear = clear

## Triggers registry - list / empty states

triggers_empty_title = No custom trigger instances yet
triggers_empty_hint = Create a named trigger with custom settings to reuse across multiple actions.
triggers_no_results_title = No results
triggers_no_results_hint = Adjust or clear the filters to find your triggers.
triggers_clear_filters = Clear filters
triggers_col_name = NAME
triggers_col_kind = KIND
triggers_col_used = USED IN
triggers_col_on = ON
triggers_override_badge =
    { $count ->
        [one] { $count } override
       *[other] { $count } overrides
    }
triggers_used_in_prefix = used in
triggers_row_unused = unused
triggers_empty_create_first = Create your first trigger

## Triggers registry - row overflow menu

triggers_menu_rename = Rename...
triggers_menu_template = Use as template
triggers_menu_delete = Delete...
triggers_template_copy_name = { $name } copy

## Triggers registry - sheet detail

triggers_sheet_section_configuration = CONFIGURATION
triggers_sheet_config_overridden = { $count } overridden
triggers_sheet_config_all_defaults = all defaults
triggers_sheet_section_cooldown = COOLDOWN
triggers_sheet_cooldown_caption = seconds · 0 = off
triggers_sheet_cooldown_value = cooldown
triggers_sheet_cooldown_scope = Global cooldown
triggers_sheet_section_permission = PERMISSION
triggers_sheet_permission_value = minimum rung
triggers_sheet_permission_helper = Higher rungs always pass. Where a platform cannot express a rung it collapses upward - stricter, never looser.
triggers_permission_meaning_everyone = Anyone in chat passes, badge or not.
triggers_permission_meaning_twitch_subscriber = Twitch: a subscriber or founder badge
triggers_permission_meaning_twitch_vip = Twitch: a VIP badge
triggers_permission_meaning_twitch_moderator = Twitch: a moderator badge
triggers_permission_meaning_twitch_broadcaster = Twitch: the channel owner only
triggers_permission_meaning_youtube_subscriber = YouTube: channel members (plain subscribers do not count)
triggers_permission_meaning_youtube_vip = YouTube: no VIP role - only moderators and the channel owner pass
triggers_permission_meaning_youtube_moderator = YouTube: channel moderators
triggers_permission_meaning_youtube_broadcaster = YouTube: the channel owner only
triggers_permission_meaning_kick_subscriber = Kick: a subscriber or founder badge
triggers_permission_meaning_kick_vip = Kick: a VIP badge
triggers_permission_meaning_kick_moderator = Kick: a moderator badge
triggers_permission_meaning_kick_broadcaster = Kick: the channel owner only
triggers_sheet_section_used_in = USED IN
triggers_sheet_delete_btn = Delete
triggers_sheet_save_btn = Save
triggers_detail_loading = Loading trigger...
triggers_sheet_section_used_in_count = USED IN ({ $count })
triggers_sheet_used_in_empty_title = Not linked to any action yet.
triggers_sheet_used_in_empty_hint = Open an action and add this trigger from the picker.

## Triggers registry - confirm-disable dialog

triggers_confirm_disable_title = Disable this trigger?
triggers_confirm_disable_body = Disabling this trigger will pause it for { $count } action(s). Continue?
triggers_confirm_disable_dismiss = Cancel
triggers_confirm_disable_accept = Disable anyway

## Triggers registry - confirm-delete dialog

triggers_confirm_delete_title = Delete trigger?
triggers_confirm_delete_body = This deletes the trigger instance permanently.

## Actions and triggers lists - bulk selection

bulk_disable_triggers_title = { $count ->
    [one] Disable { $count } trigger?
   *[other] Disable { $count } triggers?
}
bulk_disable_triggers_body = { $count ->
    [one] { $count } of the selected triggers is used by actions. Disabling pauses it for those actions. Continue?
   *[other] { $count } of the selected triggers are used by actions. Disabling pauses them for those actions. Continue?
}
bulk_delete_triggers_title = { $count ->
    [one] Delete { $count } trigger?
   *[other] Delete { $count } triggers?
}
bulk_delete_triggers_body = This deletes the selected trigger instances permanently.
bulk_delete_triggers_body_kept = This deletes the selected trigger instances permanently. { $kept ->
    [one] { $kept } trigger used by actions will be kept.
   *[other] { $kept } triggers used by actions will be kept.
}
bulk_delete_triggers_blocked = Remove these triggers from all actions before deleting.
bulk_deleted_triggers_toast = { $count ->
    [one] Deleted { $count } trigger
   *[other] Deleted { $count } triggers
}

## Triggers registry - delete undo toast

triggers_toast_deleted = Deleted '{ $name }'

## Triggers create form - kind picker

triggers_create_type_count = { $count } trigger types
triggers_create_search_types = Search { $count } trigger types...
triggers_create_footer_hint = Pick an event source - configure it next

## Triggers registry - error messages

triggers_delete_reference_block = Remove this trigger from all actions before deleting.

## Common - row actions

common_duplicate = Duplicate

## MIDI - breadcrumb + header

midi_header_summary = { $devices ->
    [one] { $devices } device
   *[other] { $devices } devices
    } · { $mappings ->
    [one] { $mappings } mapping
   *[other] { $mappings } mappings
    }

## MIDI - hero

midi_hero_blurb = Bind notes, control changes, and faders from any MIDI controller to Forge actions.
midi_hero_enabled = Enabled
midi_hero_disabled = Disabled
midi_toggle_failed = Could not change the MIDI input state

## MIDI - devices

midi_section_devices = Devices
midi_device_port = in · port { $index }
midi_device_offline = offline
midi_device_maps = { $count } maps
midi_devices_empty = No MIDI devices seen yet
midi_devices_load_failed = Could not load the remembered MIDI devices, so new ones are not added to protect the list: { $reason }
midi_rescan_ports = Rescan ports

## MIDI - input monitor

midi_section_monitor = Input monitor
midi_monitor_empty = Waiting for MIDI input...
midi_monitor_disabled = MIDI input is off - enable it above to see traffic

## MIDI - mappings

midi_section_mappings = Mappings
midi_bindings_count = { $count ->
    [one] { $count } binding
   *[other] { $count } bindings
    }
midi_value_any = any
midi_unassigned = Unassigned - click to pick an action
midi_mappings_empty = No MIDI mappings yet
midi_mappings_empty_device = No mappings for this device yet
midi_mapping_any_device = all devices
midi_menu_edit = Edit mapping...
midi_add_learn = MIDI Learn
midi_add_learn_kbd = listen
midi_learn_prompt = Move a control or press a key...
midi_learn_input_disabled = MIDI input is off - enable it above to capture
midi_toast_error = MIDI: { $message }

## MIDI - mapping modal

midi_modal_title_add = Assign MIDI mapping
midi_modal_title_edit = Edit MIDI mapping
midi_modal_subtitle_captured = Signal captured - pick what it should do
midi_modal_section_signal = Signal
midi_modal_section_action = Action to run
midi_modal_input = INPUT
midi_modal_listening = listening...
midi_modal_type = TYPE
midi_modal_channel = CHANNEL
midi_modal_channel_any = any
midi_modal_device = DEVICE
midi_modal_device_any = Any device
midi_modal_relearn = Re-learn
midi_modal_input_disabled = MIDI input is off - re-learn is unavailable until you enable it.
midi_modal_filter_actions = Filter actions...
midi_modal_actions_loading = Loading actions...
midi_modal_actions_empty = No actions match the filter
midi_modal_actions_none = No actions exist yet - create one first
midi_modal_hint_ready = Ready to save
midi_modal_hint_pick_action = Pick an action to continue
midi_modal_add_mapping = Add mapping
midi_modal_save_changes = Save changes

## MIDI - footer

midi_footer_left = { $devices ->
    [one] { $devices } device connected
   *[other] { $devices } devices connected
    } · { $mappings ->
    [one] { $mappings } active mapping
   *[other] { $mappings } active mappings
    }
midi_engine_running = MIDI engine running
midi_engine_stopped = MIDI engine stopped

## Hotkeys - hero

hotkeys_hero_title = Hotkeys
hotkeys_hero_blurb = System-wide keyboard shortcuts that fire actions even when Forge is in the background.
hotkeys_hero_enabled = Enabled
hotkeys_hero_disabled = Disabled
hotkeys_header_summary = { $count } active · global
hotkeys_toggle_failed = Could not change the hotkey engine state
hotkeys_toggle_binding_failed = Could not change the binding state
hotkeys_toast_error = Hotkey operation failed: { $message }
hotkeys_toast_enable_partial = { $count } combinations could not be re-registered with the system

## Hotkeys - stats

hotkeys_stat_bindings = Bindings
hotkeys_stat_bindings_hint = { $count } enabled
hotkeys_stat_global = Global
hotkeys_stat_global_hint = OS-wide
hotkeys_stat_conflicts = Conflicts
hotkeys_stat_conflicts_none = no clashes
hotkeys_stat_conflicts_hint = since startup
hotkeys_stat_last_fired = Last fired
hotkeys_stat_last_fired_none = nothing yet

## Hotkeys - bindings

hotkeys_section_bindings = Bindings
hotkeys_section_hint = double-click a combo to rebind
hotkeys_unassigned = Unassigned - pick an action
hotkeys_scope_global = Global
hotkeys_scope_app = App
hotkeys_scope_unregistered = Not registered
hotkeys_menu_edit = Edit...
hotkeys_menu_edit_press = Edit press half...
hotkeys_menu_edit_release = Edit release half...
hotkeys_menu_add_press = Add press half...
hotkeys_menu_add_release = Add release half...
hotkeys_menu_remove_press = Remove press half
hotkeys_menu_remove_release = Remove release half
hotkeys_badge_hold = HOLD
hotkeys_badge_release_edge = ON RELEASE
hotkeys_row_stop = stop: { $action }
hotkeys_row_stop_unassigned = stop: unassigned
hotkeys_menu_unbind = Unbind
hotkeys_menu_reset_default = Reset to default
hotkeys_add_binding = Add hotkey
hotkeys_add_binding_kbd = capture

## Hotkeys - conflict

hotkeys_confirm_delete_title = Delete hotkey?
hotkeys_confirm_delete_body = { $action } will no longer run on this combination. This cannot be undone.
hotkeys_confirm_delete_body_unassigned = This combination is not linked to an action. This cannot be undone.
hotkeys_confirm_delete_body_pair = Both the press and the release half of this combination will be removed. This cannot be undone.
hotkeys_confirm_delete_press_half = Only the press half is removed; the release half keeps the combination registered.
hotkeys_confirm_delete_release_half = Only the release half is removed, so the hold will start but never stop.

## Hotkeys - modal

hotkeys_modal_title_add = Bind hotkey
hotkeys_modal_title_edit = Edit hotkey
hotkeys_app_modal_subtitle = In-app shortcut
hotkeys_modal_subtitle_captured = Captured combination
hotkeys_modal_section_action = Action
hotkeys_modal_section_edge = Fires on
hotkeys_modal_edge_press = On press
hotkeys_modal_edge_release = On release
hotkeys_modal_edge_locked_press = The press half of this combination is already bound.
hotkeys_modal_edge_locked_release = The release half of this combination is already bound.
hotkeys_modal_edge_queue_hint = Put the two halves on different queues - a slow press action blocks the release on a shared serial queue.
hotkeys_modal_filter_actions = Filter actions...
hotkeys_modal_actions_loading = Loading actions...
hotkeys_modal_actions_empty = No actions match the filter
hotkeys_modal_actions_none = No actions exist yet - create one first
hotkeys_modal_hint_ready = Ready to save
hotkeys_modal_hint_pick_action = Pick an action to continue
hotkeys_modal_add_binding = Add hotkey
hotkeys_modal_save_changes = Save changes

## Hotkeys - footer

hotkeys_footer_bindings = { $count } bindings
hotkeys_footer_listening = global listener active
hotkeys_footer_stopped = global listener stopped
hotkeys_footer_no_conflicts = No conflicts
hotkeys_footer_conflicts = { $count } conflicts
hotkeys_footer_hold_closed = hold force-closed { $when }

## Step and trigger names and descriptions

triggers_release_persist_failed = The last changes to trigger "{ $name }" could not be saved.

## Shared load notice

triggers_loading = Loading triggers...
midi_signal_note_on = Note On
midi_signal_note_off = Note Off
midi_signal_control_change = CC
midi_signal_program_change = Program change
midi_signal_pitch_bend = Pitch bend
midi_signal_pitch_short = Pitch
midi_signal_program_short = PC
