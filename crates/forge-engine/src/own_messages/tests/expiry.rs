use std::time::Duration;

use forge_events::{ChatReceiveHealth, SenderRole};

use super::super::facts::{LineVerdict, OutcomeFact};
use super::super::platform_echoes::OPEN_SENDS_PER_PLATFORM;
use super::{ECHO_BOUND, LINE, Rig, SEND_CALL_CEILING, TICK, WARM, secs};

fn verdicts_at_and_after(rig: &mut Rig, last_open: Duration) -> (LineVerdict, LineVerdict) {
    (
        rig.streamer_line(last_open, "unrelated"),
        rig.streamer_line(last_open + TICK, "unrelated"),
    )
}

const CLOSES_EXACTLY_THERE: (LineVerdict, LineVerdict) =
    (LineVerdict::UnverifiedOwnLine, LineVerdict::Genuine);

#[test]
fn own_line_is_unverified_when_receive_was_never_healthy() {
    let mut rig = Rig::cold();

    assert_eq!(
        rig.streamer_line(secs(86_400), LINE),
        LineVerdict::UnverifiedOwnLine
    );
}

#[test]
fn cold_start_guard_lasts_one_echo_bound_of_healthy_receive() {
    let mut rig = Rig::warm();

    assert_eq!(
        verdicts_at_and_after(&mut rig, ECHO_BOUND),
        CLOSES_EXACTLY_THERE
    );
}

#[test]
fn cold_start_guard_ignores_unhealthy_receive_time() {
    let mut rig = Rig::warm();
    rig.health(secs(4), ChatReceiveHealth::Unhealthy);
    rig.health(secs(100), ChatReceiveHealth::Healthy);

    assert_eq!(
        verdicts_at_and_after(&mut rig, secs(100) + ECHO_BOUND - secs(4)),
        CLOSES_EXACTLY_THERE
    );
}

#[test]
fn settled_send_stays_open_one_echo_bound_after_outcome() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.settle(WARM + secs(1), send, OutcomeFact::Unknown);

    assert_eq!(
        verdicts_at_and_after(&mut rig, WARM + secs(1) + ECHO_BOUND),
        CLOSES_EXACTLY_THERE
    );
}

#[test]
fn later_outcome_keeps_first_expiry_mark() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.settle(WARM, send, OutcomeFact::Unknown);
    rig.delivered(WARM + secs(8), send, None, LINE);

    assert_eq!(
        verdicts_at_and_after(&mut rig, WARM + ECHO_BOUND),
        CLOSES_EXACTLY_THERE
    );
}

#[test]
fn send_expiry_ignores_unhealthy_receive_time() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.settle(WARM, send, OutcomeFact::Unknown);
    rig.health(WARM + secs(2), ChatReceiveHealth::Unhealthy);
    rig.health(WARM + secs(500), ChatReceiveHealth::Healthy);

    assert_eq!(
        verdicts_at_and_after(&mut rig, WARM + secs(500) + ECHO_BOUND - secs(2)),
        CLOSES_EXACTLY_THERE
    );
}

#[test]
fn send_without_outcome_stays_open_send_call_ceiling_plus_echo_bound() {
    let mut rig = Rig::warm();
    rig.automation(WARM, Some(SenderRole::Streamer), LINE);

    assert_eq!(
        verdicts_at_and_after(&mut rig, WARM + SEND_CALL_CEILING + ECHO_BOUND),
        CLOSES_EXACTLY_THERE
    );
}

fn overflow_with_bot_sends(rig: &mut Rig) {
    rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    for index in 0..OPEN_SENDS_PER_PLATFORM {
        rig.automation(WARM, Some(SenderRole::Bot), &format!("bot line {index}"));
    }
}

#[test]
fn send_pushed_out_by_capacity_keeps_guarding_through_blanket() {
    let mut rig = Rig::warm();
    overflow_with_bot_sends(&mut rig);

    assert_eq!(
        rig.streamer_line(WARM + TICK, LINE),
        LineVerdict::UnverifiedOwnLine
    );
}

#[test]
fn capacity_blanket_ends_one_echo_bound_after_pushed_out_send_ceiling() {
    let mut rig = Rig::warm();
    overflow_with_bot_sends(&mut rig);

    assert_eq!(
        verdicts_at_and_after(&mut rig, WARM + SEND_CALL_CEILING + ECHO_BOUND),
        CLOSES_EXACTLY_THERE
    );
}
