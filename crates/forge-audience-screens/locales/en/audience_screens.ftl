## Navigation - screen labels (breadcrumb + sidebar)

nav_home = Home
nav_event_feed = Event feed

## Home - hero section

home_hero_tagline = Open-source stream automation, forged for streamers
home_hero_import = Import
home_hero_export = Export
home_export_full = Full backup
home_export_pack = Pack...
home_export_setup = Setup...
home_hero_new_action = New action

## Home - jump cards

home_card_audience_section = AUDIENCE
home_card_audience_title = Chat
home_card_audience_stat_label = viewers now
home_card_audience_hint = Talk to your audience and see who's watching
home_card_automation_section = AUTOMATION
home_card_automation_title = Actions
home_card_automation_hint = Set up triggers, commands and timers
home_card_connections_section = CONNECTIONS
home_card_connections_title = Connections
home_card_connections_stat_label = connected
home_card_connections_hint = Manage platforms, apps and modules

## Home - stream health card

home_health_title = Stream health
home_health_live = LIVE
home_health_live_for = LIVE { $duration }
home_health_offline = offline
home_health_refresh_hint = last 60s · auto-refresh
home_health_throughput_label = THROUGHPUT · ev/s
home_health_bitrate_label = BITRATE · OBS
home_health_dropped_label = DROPPED · OBS
home_health_fps_label = FPS
home_health_cpu_label = CPU

## Home - event loss card and footer badge

event_loss_title = Event loss
event_loss_scope_hint = since start · resets on restart
event_loss_none = No events lost since start
event_loss_tier_critical = lossless
event_loss_tier_observer = display
event_loss_part_priority = { $count ->
    [one] { $count } priority dropped
   *[other] { $count } priority dropped
}
event_loss_part_bulk = { $count ->
    [one] { $count } bulk dropped
   *[other] { $count } bulk dropped
}
event_loss_part_skipped = { $count ->
    [one] { $count } skipped
   *[other] { $count } skipped
}
event_loss_part_unwritten = { $count ->
    [one] { $count } not saved
   *[other] { $count } not saved
}
event_loss_consumer_trigger_evaluator = Trigger evaluation
event_loss_consumer_event_log = Event log
event_loss_consumer_chat_history = Chat history
event_loss_consumer_chat_send_router = Outgoing chat sends
event_loss_consumer_follow_knowledge = Follow statuses
event_loss_consumer_viewer_tracker = Viewer tracking
event_loss_consumer_latest_values = Latest values
event_loss_consumer_latest_overlays = Latest value overlays
event_loss_consumer_run_history = Run history
event_loss_consumer_event_trail = Event trail
event_loss_consumer_observer = Other views
event_loss_consumer_ui_events = App views
event_loss_consumer_ui_chat_feed = Chat feed
event_loss_consumer_ui_chat_display = Chat feed display
event_loss_consumer_platform_event_relay = { $platform } events

## Home - connections strip

home_connections_title = Integrations

## Home - connection cell statuses

home_conn_connected = connected
home_conn_offline = offline

## Home - recent events card

home_events_title = Recent events
home_events_empty = No events yet

## Home - at-a-glance card

home_glance_title = At a glance
home_glance_actions = Actions
home_glance_commands = Commands
home_glance_fired = Fired this session
home_glance_globals = Globals

## Home - actions fired stat label (label beside the big count)

home_card_automation_stat_label = actions · { $fired } fired today

## Home - connections active/disconnected counts

home_connections_summary = { $active } active · { $disconnected } disconnected

## Live Chat - page header / filters

chat_breadcrumb_audience = Audience
chat_breadcrumb_chat = Chat
chat_filter_all = All
chat_filter_events = Events only
chat_filter_hide_bots = Hide bots
chat_viewers_unit = viewers
chat_no_filter_matches = No messages match these filters.
chat_send_placeholder_connected = Send to chat...
chat_send_placeholder_to = Send to {$platform} chat...
chat_send_placeholder_offline = No chat platform connected
chat_send_not_delivered = Not sent to { $platform }: { $error }
chat_send_unconfirmed = { $platform } did not confirm the message - it may have been sent, check chat before resending
chat_send_no_platform_enabled = No chat platform is enabled
chat_send_no_platform_connected = No enabled chat platform is connected
chat_send_too_long = Message is too long: { $count } of { $limit } characters
chat_send_unavailable = Sending to chat is not available
chat_search_placeholder = Search messages...
chat_new_message = 1 new message
chat_new_messages = { $count } new messages
chat_gap_messages = { $count ->
    [one] { $count } message skipped here
   *[other] { $count } messages skipped here
}
chat_gap_events = { $count ->
    [one] { $count } event skipped here - some may have been messages
   *[other] { $count } events skipped here - some may have been messages
}
chat_gap_both = { $messages } messages and { $events } other events skipped here
chat_viewers_title = Viewers

## Live Chat - viewer drawer

chat_drawer_search_placeholder = Search viewers...
chat_drawer_active_count = { $total } active · { $shown } shown
chat_drawer_section_active = ACTIVE NOW · { $count }
chat_drawer_no_matches = No chat participants match the search
chat_drawer_click_hint = Click a username in chat to see details
chat_drawer_last_seen = Last seen { $when }
chat_drawer_shoutout = Shoutout
chat_drawer_whisper = Whisper
chat_drawer_whisper_title = Whisper to { $recipient }
chat_drawer_whisper_placeholder = Type a message...
chat_drawer_whisper_send = Send
chat_drawer_whisper_cancel = Cancel
chat_drawer_set_tts_voice = Set TTS voice...
chat_drawer_block_tts = Block from TTS
chat_stat_messages = MESSAGES
chat_stat_messages_window = { $days ->
    [one] Messages in the last day
   *[other] Messages in the last { $days } days
}
chat_stat_sub = SUB
chat_stat_sub_yes = Yes
chat_stat_follow = FOLLOW
chat_follow_not_following = Not following
chat_follow_hidden = Hidden
chat_drawer_history_loading = Loading messages...
chat_drawer_history_empty = No saved messages
chat_drawer_history_failed = Could not load message history
chat_drawer_history_older_failed = Could not load older messages
chat_drawer_history_retry = Retry
chat_drawer_shoutout_sent = Shoutout sent
chat_drawer_shoutout_failed = Shoutout failed: { $error }
chat_drawer_whisper_sent = Whisper sent
chat_drawer_whisper_failed = Whisper failed: { $error }
chat_drawer_timeout_failed = Timeout failed: { $error }
chat_drawer_ban_sent = Viewer banned
chat_drawer_ban_failed = Ban failed: { $error }
chat_drawer_block_tts_sent = Viewer blocked from TTS
chat_drawer_block_tts_failed = Block from TTS failed: { $error }
chat_drawer_tts_voice_saved = TTS voice saved
chat_drawer_tts_voice_failed = Set TTS voice failed: { $error }
chat_ctx_ban = Ban
chat_timeout_or_ban = Timeout or ban...
chat_timeout_sent = Viewer timed out for { $duration }
chat_timeout_limit_platform = { $platform } allows up to { $limit }
chat_timeout_limit_forge = forge allows up to { $limit }
chat_ban_confirm_title = Ban this viewer?
chat_ban_confirm_message = { $name } will be banned from the channel. You can lift it later in the Banned tab.
chat_export_header = forge chat log · exported { $when } · { $lines } lines
chat_export_done = Chat log saved: { $file }
chat_export_failed = Could not save the chat log: { $error }
chat_export_open_folder = Open folder
chat_reply = Reply
chat_reply_title = Replying to @{ $recipient }
chat_reply_placeholder = Type a reply...
chat_reply_sent = Reply sent
chat_reply_failed = Reply failed: { $error }
chat_tab_feed = Feed
chat_tab_banned = Banned
chat_banned_col_viewer = Viewer
chat_banned_col_reason = Reason
chat_banned_col_moderator = Moderator
chat_banned_col_banned = Banned
chat_banned_col_expires = Expires
chat_banned_permanent = Permanent
chat_banned_until = until { $time }
chat_restriction_banned = Banned
chat_restriction_banned_permanently = Banned permanently
chat_restriction_banned_permanently_as_recorded = Banned permanently - as recorded by forge
chat_restriction_timed_out_until = Timed out until { $time }
chat_restriction_status_not_connected = { $platform } is not connected - ban and timeout badges stay hidden until it is
chat_restriction_status_missing_permission = { $platform } did not grant permission to read bans - reconnect it to show ban and timeout badges
chat_banned_unban = Unban
chat_banned_unban_failed = Unban failed: { $error }
chat_banned_outside_forge = Banned outside forge - lift it in YouTube Studio
chat_lift_timeout = Remove timeout
chat_lift_timeout_failed = Removing the timeout failed: { $error }
chat_timeout_removed = Timeout removed
chat_viewer_unbanned = Viewer unbanned
chat_banned_loading = Loading bans...
chat_banned_empty = No active bans
chat_banned_load_more = Load more
chat_banned_retry = Retry
chat_banned_no_platform = No connected platform offers a ban list
chat_banned_not_connected = Not connected
chat_banned_missing_permission = Missing permission - reconnect to grant it
chat_banned_try_later = Could not load bans - try again later
chat_banned_seen_by_forge = Only bans forge issued or saw while connected - not the full platform list
chat_banned_list_capped = Only the first { $count } bans are shown
chat_dispatch_cancelled = The action was cancelled before it finished

## Event Feed - page header / filters

event_feed_filter_all = All { $n }
event_feed_step_count = { $count ->
    [one] { $count } step
   *[other] { $count } steps
}
event_feed_filter_chat = Chat { $n }
event_feed_filter_subs = Subs { $n }
event_feed_filter_bits = Bits { $n }
event_feed_filter_timers = Timers { $n }
event_feed_filter_obs = OBS { $n }
event_feed_filter_errors = Errors { $n }
event_feed_export_success = Exported event feed to { $path }
event_feed_export_failed = Event feed export failed: { $error }
event_feed_replay_success = Event replayed
event_feed_replay_not_found = That event is no longer in the event log and cannot be replayed.
event_feed_replay_failed = Event replay failed: { $error }
event_feed_replay_badge = Replay
event_feed_no_events = No events yet - system activity appears here in real time.
event_feed_no_filter_match = No events match the active filter.
event_feed_inspector_title = Event inspector
event_feed_auto_scroll_on = Auto-scroll on
event_feed_auto_scroll_off = Auto-scroll off
event_feed_breadcrumb_automation = Automation
event_feed_events_live_stream = events · live stream
event_feed_status_live = Live
event_feed_status_paused = Paused
event_feed_search_placeholder = Search events...
event_feed_outcome_trigger = → trigger
event_feed_outcome_actions = { $count ->
    [one] → { $count } action
   *[other] → { $count } actions
}
event_feed_outcome_no_match = no match
event_feed_outcome_sent = sent
event_feed_outcome_not_sent = not sent
event_feed_outcome_unconfirmed = may have been sent
event_feed_duration_ms = { $ms }ms

## Widget - event inspector

widget_event_replay = Replay this event
widget_event_payload_header = PAYLOAD
widget_event_caused_header = CAUSED

## Live chat - event descriptors

chat_event_subscribed = subscribed (Tier { $tier })
chat_event_raided = raided with
chat_event_cheered = cheered
chat_event_viewers = { $viewers } viewers
chat_event_super_chat = sent a Super Chat ({ $amount })
chat_event_new_member = became a member
chat_event_member_milestone = member milestone

## Shell - leaving a screen with unsaved changes

chat_send_as_me = Me
chat_send_as_bot = Bot
event_feed_sent_as = sent as @{ $login }

## Step and trigger names and descriptions

chat_row_sub_months = { $months } mo
chat_row_cheer_bits = { $bits ->
    [one] { $bits } bit
   *[other] { $bits } bits
}
chat_composer_hint_mention = mention
chat_composer_hint_trigger = trigger action
viewer_step_shoutout = Shoutout { $name }
viewer_step_whisper = Whisper { $name }
viewer_step_timeout = Timeout { $name }
viewer_step_ban = Ban { $name }
viewer_step_unban = Unban { $name }
viewer_step_reply = Reply to { $name }

## Shared load notice

chat_drawer_message_count = { $count } msg
