## Overlays - registry

overlays_breadcrumb_overlays = Overlays
overlays_header_summary = { $enabled }/{ $total } active - served on :{ $port }
overlays_header_summary_stopped = { $enabled }/{ $total } active - server stopped
overlays_pane_title = Overlays
overlays_pane_loading = Loading overlays...
overlays_pane_empty = No overlays yet.
overlays_add_overlay = New overlay
overlays_menu_rename = Rename...
overlays_menu_copy_url = Copy URL
overlays_type_unavailable = Unavailable type
overlays_type_unavailable_notice = This overlay uses the type { $kind }, which this build does not have. The record is kept untouched.

## Overlays - selection + URL

overlays_url_copy = Copy
overlays_url_not_served = The server is stopped, so this overlay has no address yet.
overlays_stage_select = Select an overlay to work on it.
overlays_stage_empty = Create an overlay to get a browser-source address for OBS.

## Overlays - add / rename form

overlays_form_title_create = New overlay
overlays_form_title_rename = Rename overlay
overlays_form_subtitle_create = The address OBS uses is minted from this name once and never changes afterwards.
overlays_form_subtitle_rename = Only the display name changes - the address already in your OBS scenes stays the same.
overlays_form_name_label = Name
overlays_form_name_placeholder = Sub alerts
overlays_form_type_label = Overlay type
overlays_form_type_locked = The overlay type is fixed once the overlay exists.
overlays_form_create = Create overlay
overlays_form_save = Save name

## Overlays - toasts + delete

overlays_test_delivered = { $count ->
    [one] Sample delivered to { $count } browser source
   *[other] Sample delivered to { $count } browser sources
}
overlays_test_preview_only = { $count ->
    [one] Only a preview tab is connected - open the overlay URL in OBS to see it there
   *[other] Only { $count } preview tabs are connected - open the overlay URL in OBS to see it there
}
overlays_toast_created = Overlay created
overlays_toast_renamed = Overlay renamed
overlays_toast_deleted = Overlay deleted
overlays_toast_missing = That overlay is no longer in storage.
overlays_toast_unknown_type = This build does not have that overlay type.
overlays_toast_token_shaped_name = That name looks like an overlay token. Choose a different name.
overlays_toast_url_unavailable = The server is stopped, so there is no address to copy.
overlays_toast_build_failed_pages =
    { $count ->
        [one] { $count } overlay page could not be rebuilt - its browser source may show an old version. Details are in the log.
       *[other] { $count } overlay pages could not be rebuilt - their browser sources may show an old version. Details are in the log.
    }
overlays_toast_build_failed_pass = Overlay pages could not be rebuilt: { $reason }
overlays_toast_speech_failed = { $overlay } was shown without speech: { $error }. Pick an installed voice in its Voice field.
overlays_confirm_delete_title = Delete overlay?
overlays_confirm_delete_body = Any OBS browser source pointing at this overlay will stop loading. This cannot be undone.
overlays_confirm_delete_body_feeds = { overlays_confirm_delete_body } { $count ->
    [one] { $count } action sends to it.
   *[other] { $count } actions send to it.
}
overlays_mode_design = Design
overlays_mode_code = Code
overlays_code_placeholder = This file has not been written yet.
overlays_code_loading = Reading the file from the overlay folder...
overlays_code_meta = { $lines } lines - { $state }
overlays_code_state_saved = saved
overlays_code_state_unsaved = unsaved
overlays_code_state_saving = saving
overlays_code_save = Save
overlays_code_revert = Revert
overlays_code_restore = Restore
overlays_code_hint_generated = forge writes { $file } for you. Save an edit and the file becomes yours: it stops being regenerated, and design controls that need generated markup or styling stop reaching it.
overlays_code_hint_owned = You own { $file }. forge never rewrites it, so design controls that need generated markup or styling no longer reach it.
overlays_code_hint_missing = The record claims { $file } as yours, but the file is gone from the overlay folder. Revert to let forge write it again.
overlays_code_footer_reload = Saving reloads every browser source showing this overlay. Served at
overlays_code_schema_notice = This overlay type changed in a newer build. Your files were left exactly as you wrote them: { $files }. Configuration still reaches whatever bindings they kept.
overlays_code_revert_title = Revert this file?
overlays_code_revert_body = forge writes the shipped version over your copy and the browser sources reload onto it. Your edits are gone.
overlays_code_revert_confirm = Revert file
overlays_code_discard_title = Discard unsaved edits?
overlays_code_discard_body = This file has edits that were never saved. Continue and lose them, or stay to keep editing.
overlays_code_discard_confirm = Discard
overlays_code_discard_cancel = Keep editing
overlays_preview_label = Live preview - { $width }x{ $height }
overlays_preview_scale_true = To scale
overlays_preview_scale_zoom = Zoom
overlays_preview_open = Open in browser
overlays_preview_open_failed = forge could not open this overlay page in your browser.
overlays_preview_browser_counts = A preview tab still receives the sample, but it does not count as a browser source.
overlays_preview_canvas_note = transparent - OBS browser source
overlays_preview_approximate = Approximate standard look. Overlays with custom code differ here: their real look is only in the browser source. Use Open in browser or OBS to see it.
overlays_preview_unavailable = This build has no overlay type for this record, so there is nothing to preview.
overlays_preview_audio_silent = Draws nothing in OBS - it only plays audio there.
overlays_preview_audio_needs_source = Add it as an OBS browser source - an ordinary tab blocks autoplay.
overlays_test_send = Preview with sample
overlays_test_send_hint = Draws sample text, not a real event, in the preview and on connected pages - no queue, sound or speech.
overlays_test_sending = Building a sample for the bound event...
overlays_test_undelivered = The server is stopped, so no browser source received this sample. The preview above ran on its own.
overlays_test_no_browser_source = The server is running, but no browser source is connected to this overlay. Check the overlay URL in OBS and refresh the source.
overlays_bindings_heading = Data bindings
overlays_bindings_intro = Mark an element { $marker } and { $call } writes text into it. The content callback receives the fields below by name - hand each one to { $writer } to fill its element.
overlays_bindings_api_heading = Page API
overlays_bindings_fn_ready = Runs once the page has loaded, with this overlay's settings.
overlays_bindings_fn_content = Runs on every delivery with the content fields. durationMs is set only when the delivery overrides the duration.
overlays_bindings_fn_set = Writes text into every element whose data-bind equals name.
overlays_bindings_fn_show = Reveals the elements matching target. With ms, hides them again after ms, or once the speech ends if that is later.
overlays_bindings_fn_sound = Plays a file from this overlay's folder.
overlays_bindings_fn_remove = Runs when a moderator removes chat content, with the platform, the scope (message, user or platform) and the message or user id to drop.
overlays_bindings_fn_avatar = Runs when a viewer's profile picture arrives after their message was shown, with the platform, the user id and the https image address.
overlays_bindings_content_heading = Content fields
overlays_bindings_content_empty = This look declares no content fields. The content callback still runs on every delivery.
overlays_bindings_runtime_heading = Applied by forge
overlays_bindings_runtime_main_text_color = Main text color
overlays_bindings_runtime_text_color = Secondary text color
overlays_bindings_runtime_border_color = Border and decoration color
overlays_bindings_runtime_font = Font family
overlays_bindings_runtime_text_size = Text size in px, without a unit
overlays_bindings_runtime_position = Position: top or bottom
overlays_bindings_config_heading = Look settings
overlays_bindings_config_empty = This look has no settings of its own.
overlays_bindings_look_unavailable = This build has no overlay type for this record.
overlays_bindings_field_headline = Headline
overlays_bindings_field_subline = Subline
overlays_bindings_field_author = Author
overlays_bindings_field_author_color = Name color
overlays_bindings_field_badges = Badges
overlays_bindings_field_message = Message
overlays_bindings_field_label = Label
overlays_bindings_field_value = Current value
overlays_bindings_field_target = Target
overlays_bindings_field_placeholder = Empty text
overlays_bindings_field_icon = Icon
overlays_bindings_field_slot = Slot
overlays_bindings_field_platform = Platform
overlays_bindings_field_message_id = Message ID
overlays_bindings_field_user_id = User ID
overlays_bindings_field_event = Stream event
overlays_bindings_field_avatar = Avatar
overlays_panel_section_content = Content
overlays_panel_section_preview_sample = Preview sample
overlays_panel_section_opening_content = Until an action sends
overlays_panel_section_text = Text
overlays_panel_section_card = Card
overlays_panel_section_placement = Placement
overlays_panel_section_motion = Motion
overlays_panel_section_chat = Chat
overlays_panel_section_timing = Timing
overlays_source_width = Width
overlays_source_height = Height
overlays_source_size_hint = Pixels. Give the OBS browser source exactly this size.
overlays_source_margin_top = Margin top
overlays_source_margin_right = Margin right
overlays_source_margin_bottom = Margin bottom
overlays_source_margin_left = Margin left
overlays_source_margin_hint = Animation room, in percent of the box. Content stays inside the margins; motion may use them.
overlays_obs_title = OBS browser source
overlays_obs_url = URL
overlays_obs_width = Width
overlays_obs_height = Height
overlays_obs_shutdown = Shutdown source when not visible
overlays_obs_refresh = Refresh browser when scene becomes active
overlays_obs_custom_css = Custom CSS
overlays_obs_custom_css_value = OBS default
overlays_obs_audio = Control audio via OBS
overlays_obs_on = On
overlays_obs_off = Off
overlays_panel_section_look = Look
overlays_panel_section_audio = Audio
overlays_panel_section_receiver = Receiver
overlays_look_hint = Changing the look keeps every setting both looks share.
overlays_base_sound = Sound
overlays_base_speech = Speech text
overlays_base_speech_hint = Read aloud when the show appears. Event variables like %message% work here.
overlays_base_voice = Voice
overlays_base_voice_hint = An installed engine voice; Default voice uses the viewer's alias or the default voice.
overlays_voice_default = Default voice
overlays_voice_not_installed = { $voice } - not installed
overlays_base_duration = Duration
overlays_base_duration_hint = Stays up this long, or until its speech ends if that is later.
overlays_display_draws_nothing = Shows nothing on screen - it only plays its sound and speech.
overlays_display_replace = Stays on screen until the next update replaces it.
overlays_display_append = Each update is added to what is already on screen.
overlays_display_own_hide = The custom overlay.js hides the show on its own timer, so the duration and the hold for speech may not apply.
overlays_motion_entrance = Entrance
overlays_motion_text = Text
overlays_motion_on_screen = On screen
overlays_motion_exit = Exit
overlays_motion_total = Total show
overlays_motion_ms = { $value } ms
overlays_motion_secs = { $value } s
overlays_motion_unit_letter = by letter
overlays_motion_unit_word = by word
overlays_motion_text_by = { $effect } { $unit }
overlays_motion_text_staggered = { $effect } { $unit }, { $stagger } apart
overlays_motion_replay = Play sample in browser
overlays_motion_field_entrance = Entrance
overlays_motion_field_entrance_ms = Entrance duration
overlays_motion_field_text_effect = Text effect
overlays_motion_field_text_effect_hint = Plays on the text during the entrance.
overlays_motion_field_text_unit = Text effect by
overlays_motion_field_stagger_custom = Custom text stagger
overlays_motion_field_stagger = Text stagger
overlays_motion_field_exit = Exit
overlays_motion_field_exit_ms = Exit duration
overlays_motion_field_exit_hint = Plays after the duration ends; the next show waits for it.
overlays_motion_field_intensity = Motion intensity
overlays_motion_reveal_target_missing = Your { $file } has no element with id "{ $target }" - this preset will not play.
overlays_motion_text_targets_missing = Your { $file } has no data-bind text - the text effect will not play.
overlays_motion_reveal_call_missing = Your { $file } never calls forge.show - presets will not play.
overlays_motion_retired_rules = Your { $file } still styles data-animation - those rules no longer apply.
overlays_queue_label = Show queue
overlays_queue_waiting = { $count } waiting
overlays_queue_clear = Clear queue
overlays_show_fire = Play full show
overlays_show_fire_hint = Queues a sample show with its sound and speech, the way an action would.
overlays_show_fire_hint_arrival = Sends sample content with its sound and speech, the way an action would.
overlays_show_fire_hint_latest = Shows sample values for 5 seconds, then the overlay returns to the current value.
overlays_latest_section = Current value
overlays_latest_from = from { $platform }
overlays_latest_empty = Nothing yet
overlays_latest_empty_hint = The overlay shows its placeholder until a value arrives.
overlays_latest_reset = Reset
overlays_latest_resetting = Resetting...
overlays_latest_reset_hint = Clears this slot for every platform. The overlay shows its placeholder until the next value.
overlays_latest_confirm_title = Reset the latest value?
overlays_latest_confirm_body = The stored value is removed for every platform and every overlay bound to this slot shows its placeholder. This cannot be undone.
latest_platform_all = All platforms
overlays_show_sending = Sending the show...
overlays_show_delivered = { $count ->
    [one] Show sent to { $count } browser source
   *[other] Show sent to { $count } browser sources
}
overlays_show_preview_only = { $count ->
    [one] Show sent, but only a preview tab is connected
   *[other] Show sent, but only { $count } preview tabs are connected
}
overlays_show_no_page = Show sent, but no page is connected - nothing is seen or heard.
overlays_show_withheld = Not sent - the chat filters hide this message.
overlays_show_ended = The show has ended.
overlays_show_cleared = The show was cleared from the queue before it played.
overlays_show_withdrawn = The show was withdrawn before it played.
overlays_receiver_toggle = Receives forge TTS and soundboard
overlays_receiver_hint_on = Speech and soundboard audio routed to an overlay play here. Turning it on elsewhere turns it off here.
overlays_receiver_hint_off = Turning it on sends forge speech and soundboard audio here and switches Settings - Audio - Routing to the overlay. Only one overlay receives it.
overlays_receiver_save_failed = The audio receiver could not be saved: { $reason }
overlays_panel_unavailable = This build has no overlay type for this record, so there is nothing to configure.
overlays_panel_choice_empty = No choices available.
overlays_sound_none = No sound
overlays_sound_custom_file = Custom file: { $name }
overlays_sound_adopting = Copying the sound into the library...
overlays_sound_issue_unknown_clip = The chosen sound is no longer in the soundboard, so this overlay plays nothing.
overlays_sound_issue_outside_library = The chosen sound has not been copied into the library yet, so this overlay plays nothing. Open the Soundboard and add it to the library.
overlays_sound_issue_bytes_missing = The library copy of the chosen sound is gone, so this overlay plays nothing.
overlays_sound_issue_kind_mismatch = The chosen sound is stored as { $format }, which is not audio, so this overlay plays nothing.
overlays_sound_issue_lookup_failed = forge could not read what this field points at: { $reason }
overlays_icon_issue_unknown_glyph = The chosen icon is not in this build's icon set, so this overlay shows no icon.
overlays_icon_issue_unknown_image = The chosen image is no longer in the library, so this overlay shows no icon.
overlays_icon_issue_bytes_missing = The library copy of the chosen image is gone, so this overlay shows no icon.
overlays_icon_issue_kind_mismatch = The chosen icon is stored as { $format }, which is not an image, so this overlay shows no icon.
overlays_main_text_color = Main text color
overlays_text_color = Secondary text color
overlays_border_color = Border color
overlays_alert_background_color = Background color
overlays_alert_background_color_hint = The first color is the default.
overlays_alert_background_opacity = Background opacity
overlays_alert_image = Image
overlays_alert_image_hint = PNG, GIF, WebP or SVG from the media library. An animated GIF plays from its first frame on every alert.
overlays_alert_image_position = Image position
overlays_alert_image_height = Image height
overlays_alert_card_min_width = Min card width
overlays_alert_card_min_height = Min card height
overlays_alert_card_size_hint = Pixels of the browser source, never more than the source minus margins. 0 means no limit: with min the card fits its content, with max it grows up to the source.
overlays_alert_card_max_width = Max card width
overlays_alert_card_max_height = Max card height
overlays_alert_text_overflow = Text overflow
overlays_alert_text_overflow_hint = Text that does not fit the card either wraps onto more lines or is cut with an ellipsis on one line.
overlays_content_headline_hint = Sample text for Preview with sample and Play full show. A real show carries only what a Send to Overlay step sends; an empty Headline in the step stays empty.
overlays_content_headline_kept_hint = Shown on connect until a Send to Overlay step sends its own, and used by Preview with sample and Play full show. An empty Headline in the step stays empty.
overlays_content_subline_hint = Sample text for Preview with sample and Play full show. A real show carries only what a Send to Overlay step sends; an empty Subline in the step stays empty.
overlays_content_subline_kept_hint = Shown on connect until a Send to Overlay step sends its own, and used by Preview with sample and Play full show. An empty Subline in the step stays empty.
overlays_content_default_placeholder = No sample text
overlays_chat_row_limit = Messages kept
overlays_chat_row_limit_hint = The oldest message leaves once this many are on screen.
overlays_chat_row_width = Row width
overlays_chat_row_width_hint = Full width stretches every message background across the overlay. Fit to message makes each background only as wide as its message; long messages still wrap.
overlays_chat_hide_rows = Hide messages
overlays_chat_hide_rows_hint = Each message fades out the set time after it appears.
overlays_chat_hide_rows_after = Hide after
overlays_chat_hide_commands = Hide commands
overlays_chat_hide_commands_hint = Messages that start with the command prefix are not shown.
overlays_chat_command_prefix = Command prefix
overlays_chat_hidden_accounts = Hidden accounts
overlays_chat_hidden_accounts_hint = Logins whose messages are not shown, separated by commas. Case does not matter.
overlays_chat_show_avatars = Show avatars
overlays_chat_show_avatars_hint = Each message shows the viewer's profile picture before the name. A picture forge has not fetched yet appears a moment after the message.
overlays_chat_twitch_icon = Twitch icon
overlays_chat_youtube_icon = YouTube icon
overlays_chat_kick_icon = Kick icon
overlays_chat_platform_icon_hint = An image from the media library shown before the name on messages from this platform. Without one, nothing is shown.
overlays_chat_third_party_emotes = Third-party emotes
overlays_chat_third_party_emotes_hint = Twitch messages show 7TV, BetterTTV and FrankerFaceZ emotes of your channel as images. Twitch emotes always show as images.
overlays_image_issue_unknown_image = The chosen image is no longer in the library, so this overlay shows no image.
overlays_image_issue_bytes_missing = The library copy of the chosen image is gone, so this overlay shows no image.
overlays_image_issue_kind_mismatch = The chosen file is stored as { $format }, which is not an image, so this overlay shows no image.
overlays_frame_label_side = Caption side
overlays_frame_label_offset_x = Caption offset right
overlays_frame_label_offset_x_hint = Pixels. A negative value moves it left.
overlays_frame_label_offset_y = Caption offset down
overlays_frame_label_offset_y_hint = Pixels. A negative value moves it up.
overlays_accent_add = Add color
overlays_accent_remove = Remove this color from the list
overlays_accent_remove_title = Remove this color?
overlays_accent_remove_body = { $overlays ->
    [one] This color is used in { $overlays } overlay. Removing it switches that overlay to the default color.
   *[other] This color is used in { $overlays } overlays. Removing it switches them to the default color.
}
overlays_accent_remove_fields = { $fields ->
    [one] { $fields } color field holds it.
   *[other] { $fields } color fields hold it.
}
overlays_accent_remove_confirm = Remove color
overlays_accent_remove_failed = Could not remove the color, nothing changed: { $reason }
overlays_accent_remove_stranded = Could not remove the color, and some overlays may have lost it: { $reason }
overlays_accent_malformed = Use six hex digits after #, such as #ff8800.
overlays_accent_save_failed = Could not save the color list: { $reason }
overlays_panel_override_notice = You own these files now, so they are never regenerated: { $files }. Design changes that need generated markup or styling no longer reach them.

## Overlays - event wiring

overlays_wire_open = Show on event...
overlays_wire_empty = Nothing sends to this overlay yet.
overlays_wire_picker_title = Show this overlay on an event
overlays_wire_picker_lead = for
overlays_wire_picker_count = { $count ->
    [one] { $count } event
   *[other] { $count } events
}
overlays_wire_picker_search = Search events
overlays_wire_picker_hint = Type to search - arrows to move - Enter to pick
overlays_wire_scope_suggested = Suggested
overlays_wire_confirm_title = Show { $overlay } on this event
overlays_wire_checking = Checking what already sends to this overlay...
overlays_wire_section_wording = On stream it reads
overlays_wire_record_action = Action
overlays_wire_record_trigger = Trigger
overlays_wire_wording_empty = This overlay type has no wording to fill in.
overlays_wire_create = Create
overlays_wire_back = Back
overlays_wire_open_action = Open action
overlays_wire_already_body = This overlay is already shown on that event. Open the action instead of creating a second one.
overlays_wire_refused_overlay = This overlay type does not take event wiring.
overlays_wire_toast_created = Overlay wired to the event
overlays_wire_toast_already = This overlay is already shown on that event.
overlays_wire_fires_on = Fires on { $triggers }
overlays_wire_fires_untriggered = Actions send to this overlay, but no event drives them yet.
overlays_wire_action_disabled = disabled
overlays_wire_run = Run
overlays_run_linked = Run linked action
overlays_run_linked_hint_one = Runs the action that sends to this overlay, with test values for its trigger.
overlays_run_linked_hint_several = Several actions send to this overlay - run one from the list below the preview.
overlays_run_linked_hint_none = No action sends to this overlay yet - use Show on event... to wire one.
overlays_wire_overlay_off = This overlay is off, so nothing is displayed while it stays off.
overlays_wire_section_action = Action
overlays_wire_mode_new = New action
overlays_wire_mode_existing = Existing action
overlays_wire_field_name = Name
overlays_wire_field_queue = Queue
overlays_wire_queue_hint = Without a queue the action runs on the default queue.
overlays_wire_queue_none = No queue
overlays_wire_queue_none_hint = Runs on the default queue
overlays_wire_queue_search = Search queues
overlays_wire_field_action = Action
overlays_wire_existing_hint = Adds a step that sends to this overlay, plus this event's trigger if the action does not have it yet.
overlays_wire_action_placeholder = Pick an action
overlays_wire_action_search = Search actions
overlays_wire_action_none = No actions yet
overlays_wire_pick_action = Pick the action to add this overlay to.
overlays_wire_section_preview = What changes
overlays_wire_record_step = Step
overlays_wire_record_step_value = { $step } - { $overlay }
overlays_wire_record_action_new = { $name } (queue { $queue })
overlays_wire_tag_new = create
overlays_wire_tag_added = add
overlays_wire_tag_changed = update
overlays_wire_tag_kept = keep
overlays_wire_refused_name = Name the new action.
overlays_wire_refused_action = That action no longer exists.
overlays_wire_refused_queue = That queue no longer exists.

## Step and trigger names and descriptions

overlays_wire_refused_missing = The overlay or the event no longer exists.
