use forge_events::{SendOrigin, SenderRole};
use forge_types::{AuthorAccount, PlatformId};
use rstest::rstest;

use super::super::facts::{LineVerdict, OutcomeFact};
use super::{LINE, PLATFORM, Rig, TICK, WARM, bot_or_streamer_echo, secs};

#[test]
fn automation_echo_with_send_text_is_forge_line() {
    let mut rig = Rig::warm();
    rig.automation(WARM, None, LINE);

    assert_eq!(rig.streamer_line(WARM + TICK, LINE), LineVerdict::ForgeLine);
}

#[test]
fn own_line_with_other_text_is_unverified_when_covering_send_is_open() {
    let mut rig = Rig::warm();
    rig.automation(WARM, Some(SenderRole::Streamer), LINE);

    assert_eq!(
        rig.streamer_line(WARM + TICK, "something else"),
        LineVerdict::UnverifiedOwnLine
    );
}

#[test]
fn text_match_leaves_send_open_for_real_echo() {
    let mut rig = Rig::warm();
    rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.streamer_line(WARM + TICK, LINE);

    assert_eq!(
        rig.streamer_line(WARM + TICK * 2, LINE),
        LineVerdict::ForgeLine
    );
}

#[test]
fn line_with_delivered_send_id_retires_send() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.delivered(WARM + TICK, send, Some("m-1"), LINE);
    rig.line(
        WARM + TICK * 2,
        AuthorAccount::Streamer,
        "m-1",
        "edited by the platform",
    );

    assert_eq!(
        rig.streamer_line(WARM + TICK * 3, LINE),
        LineVerdict::Genuine
    );
}

#[test]
fn one_line_retires_one_send_when_two_carry_its_id() {
    let mut rig = Rig::warm();
    for at in [WARM, WARM + TICK] {
        let send = rig.automation(at, Some(SenderRole::Streamer), LINE);
        rig.delivered(at, send, Some("m-1"), LINE);
    }
    rig.line(WARM + TICK * 2, AuthorAccount::Streamer, "m-1", LINE);

    assert_eq!(
        rig.line(WARM + TICK * 3, AuthorAccount::Streamer, "m-1", "edited"),
        LineVerdict::ForgeLine
    );
}

#[test]
fn mirrored_line_with_send_id_leaves_send_open() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.delivered(WARM, send, Some("m-1"), LINE);
    rig.observe(
        PLATFORM,
        WARM + TICK,
        AuthorAccount::Other,
        "m-1",
        true,
        LINE,
    );

    assert_eq!(
        rig.line(WARM + TICK * 2, AuthorAccount::Streamer, "m-1", "edited"),
        LineVerdict::ForgeLine
    );
}

#[test]
fn other_account_line_is_genuine_when_pending_send_has_its_text() {
    let mut rig = Rig::cold();
    rig.automation(secs(1), None, LINE);

    assert_eq!(
        rig.line(secs(2), AuthorAccount::Other, "viewer-1", LINE),
        LineVerdict::Genuine
    );
}

#[test]
fn other_account_line_is_forge_line_when_it_carries_open_send_id() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.delivered(WARM, send, Some("m-1"), LINE);

    assert_eq!(
        rig.line(WARM + TICK, AuthorAccount::Other, "m-1", "edited"),
        LineVerdict::ForgeLine
    );
}

#[test]
fn connected_bot_line_is_forge_line_when_nothing_is_open() {
    let mut rig = Rig::warm();

    assert_eq!(
        rig.line(WARM, AuthorAccount::ConnectedBot, "bot-1", LINE),
        LineVerdict::ForgeLine
    );
}

#[test]
fn undelivered_send_influences_no_later_verdict() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, None, LINE);
    rig.settle(WARM + TICK, send, OutcomeFact::NotDelivered);

    assert_eq!(
        rig.streamer_line(WARM + TICK * 2, LINE),
        LineVerdict::Genuine
    );
}

#[test]
fn operator_send_demotes_no_line() {
    let mut rig = Rig::warm();
    let send = rig.dispatch(WARM, SendOrigin::Operator, Some(SenderRole::Streamer), LINE);
    rig.delivered(WARM + TICK, send, Some("m-1"), LINE);

    assert_eq!(
        rig.line(WARM + TICK * 2, AuthorAccount::Streamer, "m-1", LINE),
        LineVerdict::Genuine
    );
}

#[rstest]
#[case::streamer(AuthorAccount::Streamer)]
#[case::possibly_bot(AuthorAccount::PossiblyBot)]
fn outcome_without_known_dispatch_guards_own_account(#[case] account: AuthorAccount) {
    let mut rig = Rig::warm();
    rig.settle(WARM, forge_types::EventId::new(), OutcomeFact::Unknown);

    assert_eq!(
        rig.line(WARM + TICK, account, "x", "unrelated"),
        LineVerdict::UnverifiedOwnLine
    );
}

#[test]
fn bot_send_guards_possibly_bot_line() {
    let mut rig = Rig::warm();
    rig.automation(WARM, Some(SenderRole::Bot), LINE);

    assert_eq!(
        rig.line(WARM + TICK, AuthorAccount::PossiblyBot, "x", "unrelated"),
        LineVerdict::UnverifiedOwnLine
    );
}

#[test]
fn bot_send_leaves_streamer_line_genuine_when_bot_echoes_carry_bot_account() {
    let mut rig = Rig::warm();
    rig.automation(WARM, Some(SenderRole::Bot), LINE);

    assert_eq!(
        rig.streamer_line(WARM + TICK, "unrelated"),
        LineVerdict::Genuine
    );
}

#[test]
fn bot_send_guards_streamer_when_bot_echoes_may_carry_streamer_account() {
    let mut rig = Rig::warm_with(bot_or_streamer_echo);
    rig.automation(WARM, Some(SenderRole::Bot), LINE);

    assert_eq!(rig.streamer_line(WARM + TICK, LINE), LineVerdict::ForgeLine);
}

#[test]
fn delivered_acting_account_narrows_guard() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, None, LINE);
    rig.settle(
        WARM + TICK,
        send,
        OutcomeFact::Delivered {
            message_id: None,
            acting: Some(SenderRole::Bot),
            text: LINE.to_owned(),
        },
    );

    assert_eq!(
        rig.streamer_line(WARM + TICK * 2, "unrelated"),
        LineVerdict::Genuine
    );
}

#[test]
fn early_echo_retires_send_when_outcome_names_it() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.line(WARM + TICK, AuthorAccount::Streamer, "m-1", LINE);
    rig.delivered(WARM + TICK * 2, send, Some("m-1"), LINE);

    assert_eq!(
        rig.streamer_line(WARM + TICK * 3, LINE),
        LineVerdict::Genuine
    );
}

#[test]
fn early_echo_id_is_kept_until_send_call_ceiling() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.line(WARM, AuthorAccount::Streamer, "m-1", LINE);
    rig.delivered(WARM + super::SEND_CALL_CEILING, send, Some("m-1"), LINE);

    assert_eq!(
        rig.streamer_line(WARM + super::SEND_CALL_CEILING + TICK, "unrelated"),
        LineVerdict::Genuine
    );
}

#[test]
fn early_echoes_of_two_open_sends_retire_both() {
    let mut rig = Rig::warm();
    let first = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    let second = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.line(WARM + TICK, AuthorAccount::Streamer, "m-1", LINE);
    rig.line(WARM + TICK, AuthorAccount::Streamer, "m-2", LINE);
    rig.delivered(WARM + TICK * 2, first, Some("m-1"), LINE);
    rig.delivered(WARM + TICK * 2, second, Some("m-2"), LINE);

    assert_eq!(
        rig.streamer_line(WARM + TICK * 3, LINE),
        LineVerdict::Genuine
    );
}

#[test]
fn mirrored_line_during_dispatch_is_no_early_echo() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.observe(
        PLATFORM,
        WARM + TICK,
        AuthorAccount::Streamer,
        "m-1",
        true,
        LINE,
    );
    rig.delivered(WARM + TICK * 2, send, Some("m-1"), LINE);

    assert_eq!(
        rig.line(WARM + TICK * 3, AuthorAccount::Streamer, "m-1", "edited"),
        LineVerdict::ForgeLine
    );
}

#[test]
fn line_seen_while_only_settled_send_is_open_is_no_early_echo() {
    let mut rig = Rig::warm();
    let settled = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.delivered(WARM, settled, None, LINE);
    rig.line(WARM + TICK, AuthorAccount::Streamer, "m-2", "other");
    let later = rig.automation(WARM + TICK * 2, Some(SenderRole::Streamer), "later");
    rig.delivered(WARM + TICK * 3, later, Some("m-2"), "later");

    assert_eq!(
        rig.line(WARM + TICK * 4, AuthorAccount::Streamer, "m-2", "edited"),
        LineVerdict::ForgeLine
    );
}

#[test]
fn early_echo_id_is_forgotten_after_send_call_ceiling() {
    let mut rig = Rig::warm();
    let send = rig.automation(WARM, Some(SenderRole::Streamer), LINE);
    rig.line(WARM, AuthorAccount::Streamer, "m-1", LINE);
    rig.delivered(
        WARM + super::SEND_CALL_CEILING + TICK,
        send,
        Some("m-1"),
        LINE,
    );

    assert_eq!(
        rig.streamer_line(WARM + super::SEND_CALL_CEILING + TICK * 2, "unrelated"),
        LineVerdict::UnverifiedOwnLine
    );
}

#[test]
fn other_platform_facts_leave_verdict_unchanged() {
    let mut rig = Rig::warm();
    rig.health_on(
        PlatformId::Kick,
        secs(0),
        forge_events::ChatReceiveHealth::Healthy,
    );
    rig.dispatch_on(PlatformId::Kick, WARM, SendOrigin::Automation, None, LINE);

    assert_eq!(rig.streamer_line(WARM + TICK, LINE), LineVerdict::Genuine);
}
