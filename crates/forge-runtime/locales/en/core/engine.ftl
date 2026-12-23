msg-core-unknown_action = Action { $action } does not exist
msg-core-storage_failed = Data could not be read or saved
msg-core-condition_failed = The condition could not be evaluated
msg-core-action_disabled = The action is disabled
msg-core-nested_steps_unavailable = Nested steps cannot run in a quick action
msg-core-run_depth_exceeded = Not started: the triggering event is more than { $limit } action runs deep (a loop between actions?)
msg-core-action_stopped = Stopped
msg-core-unknown_step_kind = Unknown step type: { $kind }
msg-core-step_disabled = Step is turned off
msg-core-condition_not_met = Condition not met
msg-core-condition_any_donation_service = any donation service
msg-core-condition_any_event = any event
msg-core-condition_timer_live_only = only while live
msg-core-condition_donation_service = service = { $service }
msg-core-condition_event = event = { $event }
msg-core-condition_timer_every = every { $minutes } min
msg-core-condition_timer_min_messages = ≥{ $count } { $count ->
    [one] message
   *[other] messages
}
msg-core-script_input_missing = script input { $name } is missing
msg-core-script_input_mismatch = script input { $name } must be { $expected }, got { $actual }
