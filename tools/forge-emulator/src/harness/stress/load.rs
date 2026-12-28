use serde_json::{Value, json};

use super::marker::marker;
use super::profile::{Stimulus, StimulusKind};
use crate::fakes::twitch::Viewer;
use crate::fixture::TwitchAccount;

const FIRST_SENDER_USER_ID: u64 = 400_000_000;
pub const STRESS_REWARD_ID: &str = "stress-reward";
pub const STRESS_REWARD_TITLE: &str = "Hydrate";
pub const STRESS_CHEER_BITS: u64 = 500;
pub const STRESS_SUB_TIER: &str = "1000";
const CHATTER: [&str; 6] = [
    "hello chat",
    "that was a clean play",
    "LUL no way",
    "what game is this",
    "gg",
    "can we get a hype train going in here today",
];

#[derive(Debug, Clone, PartialEq)]
pub enum Delivery {
    Chat {
        viewer: Viewer,
        text: String,
    },
    Notification {
        subscription_type: &'static str,
        event: Value,
    },
}

pub fn delivery(
    stimulus: &Stimulus,
    seq: u64,
    senders: u32,
    broadcaster: &TwitchAccount,
) -> Delivery {
    let sender = seq % u64::from(senders.max(1)) + 1;
    let user_id = (FIRST_SENDER_USER_ID + sender).to_string();
    let login = format!("stress_{sender}");
    let display = format!("Stress{sender}{}", marker(seq));
    let tag = marker(seq);
    match stimulus.kind {
        StimulusKind::Chat => {
            let line = CHATTER[usize::try_from(seq % CHATTER.len() as u64).unwrap_or(0)];
            Delivery::Chat {
                viewer: Viewer::new(user_id, login),
                text: format!("{line} {tag}"),
            }
        }
        StimulusKind::Command => Delivery::Chat {
            viewer: Viewer::new(user_id, login),
            text: format!("{} {tag}", stimulus.text.as_deref().unwrap_or_default()),
        },
        kind => Delivery::Notification {
            subscription_type: kind.subscription_type(),
            event: notification_event(kind, seq, &user_id, &login, &display, broadcaster),
        },
    }
}

fn notification_event(
    kind: StimulusKind,
    seq: u64,
    user_id: &str,
    login: &str,
    display: &str,
    broadcaster: &TwitchAccount,
) -> Value {
    let mut event = json!({
        "user_id": user_id,
        "user_login": login,
        "user_name": display,
        "broadcaster_user_id": broadcaster.user_id,
        "broadcaster_user_login": broadcaster.login,
        "broadcaster_user_name": broadcaster.login,
    });
    let extra = match kind {
        StimulusKind::Follow => json!({ "followed_at": "2026-09-25T10:00:00Z" }),
        StimulusKind::Subscribe => json!({ "tier": STRESS_SUB_TIER, "is_gift": false }),
        StimulusKind::Cheer => json!({
            "is_anonymous": false,
            "message": format!("cheer{STRESS_CHEER_BITS} {}", marker(seq)),
            "bits": STRESS_CHEER_BITS,
        }),
        StimulusKind::Reward => json!({
            "id": format!("stress-redemption-{seq}"),
            "user_input": "",
            "status": "unfulfilled",
            "reward": {
                "id": STRESS_REWARD_ID,
                "title": STRESS_REWARD_TITLE,
                "cost": 100,
                "prompt": "",
            },
            "redeemed_at": "2026-09-25T10:00:00Z",
        }),
        StimulusKind::Chat | StimulusKind::Command => json!({}),
    };
    if let (Some(event), Some(extra)) = (event.as_object_mut(), extra.as_object()) {
        event.extend(extra.clone());
    }
    event
}

#[derive(Debug, Clone)]
pub struct FloodMix {
    weights: Vec<(usize, u64)>,
    credit: Vec<i64>,
    total: i64,
}

impl FloodMix {
    pub fn new(stimuli: &[Stimulus]) -> Self {
        let weights: Vec<(usize, u64)> = stimuli
            .iter()
            .enumerate()
            .filter_map(|(index, stimulus)| stimulus.weight.map(|w| (index, u64::from(w))))
            .filter(|(_, weight)| *weight > 0)
            .collect();
        let total = weights.iter().map(|(_, w)| *w).sum::<u64>();
        Self {
            credit: vec![0; weights.len()],
            weights,
            total: i64::try_from(total).unwrap_or(i64::MAX),
        }
    }

    pub fn next_pick(&mut self) -> Option<usize> {
        if self.weights.is_empty() {
            return None;
        }
        for (slot, (_, weight)) in self.weights.iter().enumerate() {
            self.credit[slot] += i64::try_from(*weight).unwrap_or(i64::MAX);
        }
        let (best, _) = self
            .credit
            .iter()
            .enumerate()
            .max_by(|(a_slot, a), (b_slot, b)| a.cmp(b).then(b_slot.cmp(a_slot)))?;
        self.credit[best] -= self.total;
        Some(self.weights[best].0)
    }
}

pub fn due(per_second: f64, elapsed_ms: u64) -> u64 {
    if !(per_second.is_finite() && per_second > 0.0) {
        return 0;
    }
    let owed = per_second * elapsed_ms as f64 / 1_000.0;
    owed.floor() as u64
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::super::marker::find_marker;
    use super::*;
    use rstest::rstest;

    fn stimulus(kind: StimulusKind, weight: Option<u32>, per_minute: Option<u32>) -> Stimulus {
        Stimulus {
            kind,
            weight,
            per_minute,
            text: Some("!hype".to_owned()),
            runs: vec!["Any".to_owned()],
        }
    }

    fn picks(mix: &mut FloodMix, count: usize) -> Vec<usize> {
        (0..count).map(|_| mix.next_pick().unwrap()).collect()
    }

    fn notification(kind: StimulusKind, account: &TwitchAccount) -> Value {
        match delivery(&stimulus(kind, Some(1), None), 5, 10, account) {
            Delivery::Notification { event, .. } => event,
            other => panic!("{kind:?} delivered {other:?}"),
        }
    }

    mod flood {
        use super::*;

        #[test]
        fn keeps_each_stimulus_within_one_of_share() {
            let stimuli = [
                stimulus(StimulusKind::Chat, Some(97), None),
                stimulus(StimulusKind::Command, Some(3), None),
            ];
            let mut mix = FloodMix::new(&stimuli);
            let sequence = picks(&mut mix, 1_000);
            for prefix in 1..=sequence.len() {
                let commands = sequence[..prefix].iter().filter(|pick| **pick == 1).count() as f64;
                let share = prefix as f64 * 3.0 / 100.0;
                assert!(
                    (commands - share).abs() <= 1.0,
                    "prefix {prefix}: {commands} commands"
                );
            }
        }

        #[test]
        fn never_picks_steady_stimulus() {
            let stimuli = [
                stimulus(StimulusKind::Follow, None, Some(60)),
                stimulus(StimulusKind::Chat, Some(1), None),
            ];
            let mut mix = FloodMix::new(&stimuli);
            assert!(picks(&mut mix, 50).iter().all(|pick| *pick == 1));
        }

        #[test]
        fn picks_nothing_without_weighted_stimulus() {
            let mut mix = FloodMix::new(&[stimulus(StimulusKind::Follow, None, Some(6))]);
            assert_eq!(mix.next_pick(), None);
        }
    }

    mod owed {
        use super::*;

        #[rstest]
        #[case::just_under_one_event(1.0, 999, 0)]
        #[case::exactly_one_event(1.0, 1_000, 1)]
        #[case::fractional_rate(0.2, 5_000, 1)]
        fn rounds_down(#[case] per_second: f64, #[case] elapsed_ms: u64, #[case] owed: u64) {
            assert_eq!(due(per_second, elapsed_ms), owed);
        }

        #[rstest]
        #[case::zero(0.0)]
        #[case::nan(f64::NAN)]
        #[case::infinite(f64::INFINITY)]
        fn is_zero_for_rate(#[case] per_second: f64) {
            assert_eq!(due(per_second, 10_000), 0);
        }
    }

    mod senders {
        use super::*;

        fn user(seq: u64) -> String {
            let chat = stimulus(StimulusKind::Chat, Some(1), None);
            match delivery(&chat, seq, 3, &TwitchAccount::default()) {
                Delivery::Chat { viewer, .. } => viewer.user_id,
                other => panic!("chat stimulus delivered {other:?}"),
            }
        }

        #[test]
        fn are_distinct_within_crowd() {
            let first_cycle: std::collections::HashSet<String> = (0..3).map(user).collect();
            assert_eq!(first_cycle.len(), 3);
        }

        #[test]
        fn cycle_through_configured_crowd() {
            let first_cycle: Vec<String> = (0..3).map(user).collect();
            assert_eq!((3..6).map(user).collect::<Vec<_>>(), first_cycle);
        }
    }

    mod delivery {
        use super::*;

        #[rstest]
        #[case::chat(StimulusKind::Chat)]
        #[case::reward(StimulusKind::Reward)]
        fn is_deterministic_for(#[case] kind: StimulusKind) {
            let account = TwitchAccount::default();
            let definition = stimulus(kind, Some(1), None);
            assert_eq!(
                delivery(&definition, 42, 100, &account),
                delivery(&definition, 42, 100, &account)
            );
        }

        #[test]
        fn carries_marker_for_every_kind() {
            let account = TwitchAccount::default();
            let kinds = [
                StimulusKind::Chat,
                StimulusKind::Command,
                StimulusKind::Follow,
                StimulusKind::Subscribe,
                StimulusKind::Cheer,
                StimulusKind::Reward,
            ];
            let markers: Vec<(StimulusKind, Option<u64>)> = kinds
                .into_iter()
                .map(|kind| {
                    let traced = match delivery(&stimulus(kind, Some(1), None), 1234, 10, &account)
                    {
                        Delivery::Chat { text, .. } => text,
                        Delivery::Notification { event, .. } => {
                            event["user_name"].as_str().unwrap().to_owned()
                        }
                    };
                    (kind, find_marker(&traced))
                })
                .collect();
            assert_eq!(markers, kinds.map(|kind| (kind, Some(1234))));
        }

        #[test]
        fn command_starts_with_phrase() {
            let command = stimulus(StimulusKind::Command, Some(1), None);
            let Delivery::Chat { text, .. } = delivery(&command, 9, 10, &TwitchAccount::default())
            else {
                panic!("command delivered as a notification");
            };
            assert!(text.starts_with("!hype "), "{text}");
        }
    }

    mod notification {
        use super::*;

        #[test]
        fn names_seeded_broadcaster_for_every_kind() {
            let account = TwitchAccount::default();
            let kinds = [
                StimulusKind::Follow,
                StimulusKind::Subscribe,
                StimulusKind::Cheer,
                StimulusKind::Reward,
            ];
            let broadcasters: Vec<(StimulusKind, Value)> = kinds
                .into_iter()
                .map(|kind| {
                    (
                        kind,
                        notification(kind, &account)["broadcaster_user_id"].clone(),
                    )
                })
                .collect();
            assert_eq!(
                broadcasters,
                kinds.map(|kind| (kind, json!(account.user_id)))
            );
        }

        #[rstest]
        #[case::reward_id(StimulusKind::Reward, "/reward/id", json!(STRESS_REWARD_ID))]
        #[case::cheer_bits(StimulusKind::Cheer, "/bits", json!(STRESS_CHEER_BITS))]
        #[case::sub_tier(StimulusKind::Subscribe, "/tier", json!(STRESS_SUB_TIER))]
        fn carries_trigger_config_value(
            #[case] kind: StimulusKind,
            #[case] pointer: &str,
            #[case] expected: Value,
        ) {
            let event = notification(kind, &TwitchAccount::default());
            assert_eq!(event.pointer(pointer), Some(&expected));
        }
    }
}
