use crate::error::TypesError;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::unified_chat::UserBadge;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PermissionRung {
    #[default]
    Everyone,
    Subscriber,
    Vip,
    Moderator,
    Broadcaster,
}

impl PermissionRung {
    pub fn from_badges(badges: &[UserBadge]) -> Self {
        badges
            .iter()
            .filter_map(Self::from_badge)
            .max()
            .unwrap_or_default()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Everyone => "everyone",
            Self::Subscriber => "subscriber",
            Self::Vip => "vip",
            Self::Moderator => "moderator",
            Self::Broadcaster => "broadcaster",
        }
    }

    fn from_badge(badge: &UserBadge) -> Option<Self> {
        match badge {
            UserBadge::Broadcaster => Some(Self::Broadcaster),
            UserBadge::Moderator => Some(Self::Moderator),
            UserBadge::Vip => Some(Self::Vip),
            UserBadge::Subscriber { .. } | UserBadge::Founder | UserBadge::Member { .. } => {
                Some(Self::Subscriber)
            }
            UserBadge::Bot
            | UserBadge::Partner
            | UserBadge::Premium
            | UserBadge::Turbo
            | UserBadge::HypeTrain
            | UserBadge::Bits { .. }
            | UserBadge::BitsLeader { .. } => None,
        }
    }
}

impl fmt::Display for PermissionRung {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PermissionRung {
    type Err = TypesError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "everyone" => Ok(Self::Everyone),
            "subscriber" => Ok(Self::Subscriber),
            "vip" => Ok(Self::Vip),
            "moderator" => Ok(Self::Moderator),
            "broadcaster" => Ok(Self::Broadcaster),
            _ => Err(TypesError::UnknownPermissionRung(s.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const LADDER: [PermissionRung; 5] = [
        PermissionRung::Everyone,
        PermissionRung::Subscriber,
        PermissionRung::Vip,
        PermissionRung::Moderator,
        PermissionRung::Broadcaster,
    ];

    #[test]
    fn ladder_orders_authority_from_everyone_up_to_broadcaster() {
        for (i, lower) in LADDER.iter().enumerate() {
            for (j, higher) in LADDER.iter().enumerate() {
                assert_eq!(lower < higher, i < j, "{lower} vs {higher}");
            }
        }
    }

    mod from_badges {
        use super::*;

        #[rstest]
        #[case::no_badges(vec![], PermissionRung::Everyone)]
        #[case::subscriber(vec![UserBadge::Subscriber { months: 3 }], PermissionRung::Subscriber)]
        #[case::founder(vec![UserBadge::Founder], PermissionRung::Subscriber)]
        #[case::member(vec![UserBadge::Member { level: "gold".to_owned() }], PermissionRung::Subscriber)]
        #[case::vip(vec![UserBadge::Vip], PermissionRung::Vip)]
        #[case::moderator(vec![UserBadge::Moderator], PermissionRung::Moderator)]
        #[case::broadcaster(vec![UserBadge::Broadcaster], PermissionRung::Broadcaster)]
        #[case::broadcaster_first(
            vec![UserBadge::Broadcaster, UserBadge::Subscriber { months: 1 }],
            PermissionRung::Broadcaster
        )]
        #[case::broadcaster_last(
            vec![UserBadge::Subscriber { months: 1 }, UserBadge::Broadcaster],
            PermissionRung::Broadcaster
        )]
        #[case::moderator_among_lower_roles(
            vec![UserBadge::Vip, UserBadge::Moderator, UserBadge::Subscriber { months: 9 }],
            PermissionRung::Moderator
        )]
        fn resolves_highest_channel_role_present(
            #[case] badges: Vec<UserBadge>,
            #[case] expected: PermissionRung,
        ) {
            assert_eq!(PermissionRung::from_badges(&badges), expected);
        }

        fn non_roles() -> Vec<UserBadge> {
            vec![
                UserBadge::Turbo,
                UserBadge::Premium,
                UserBadge::Partner,
                UserBadge::Bot,
                UserBadge::HypeTrain,
                UserBadge::Bits { amount: 5000 },
                UserBadge::BitsLeader { rank: 1 },
            ]
        }

        #[rstest]
        #[case::turbo(UserBadge::Turbo)]
        #[case::premium(UserBadge::Premium)]
        #[case::partner(UserBadge::Partner)]
        #[case::bot(UserBadge::Bot)]
        #[case::hype_train(UserBadge::HypeTrain)]
        #[case::bits(UserBadge::Bits { amount: 5000 })]
        #[case::bits_leader(UserBadge::BitsLeader { rank: 1 })]
        fn account_level_or_cosmetic_badge_never_authorizes(#[case] badge: UserBadge) {
            assert_eq!(
                PermissionRung::from_badges(&[badge]),
                PermissionRung::Everyone
            );
        }

        #[test]
        fn cosmetic_badges_never_lift_real_role() {
            let mut badges = non_roles();
            badges.push(UserBadge::Subscriber { months: 1 });
            assert_eq!(
                PermissionRung::from_badges(&badges),
                PermissionRung::Subscriber
            );
        }

        #[test]
        fn narrower_badge_vocabulary_never_resolves_higher() {
            let universe = [
                UserBadge::Broadcaster,
                UserBadge::Moderator,
                UserBadge::Vip,
                UserBadge::Subscriber { months: 2 },
                UserBadge::Turbo,
            ];
            let subset = |mask: u32| -> Vec<UserBadge> {
                universe
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| mask & (1 << i) != 0)
                    .map(|(_, b)| b.clone())
                    .collect()
            };

            let full = 1u32 << universe.len();
            for narrow in 0..full {
                for wide in (0..full).filter(|wide| narrow & wide == narrow) {
                    let narrow_rung = PermissionRung::from_badges(&subset(narrow));
                    let wide_rung = PermissionRung::from_badges(&subset(wide));
                    assert!(
                        narrow_rung <= wide_rung,
                        "{:?} resolved {narrow_rung} above its superset {:?} at {wide_rung}",
                        subset(narrow),
                        subset(wide)
                    );
                }
            }
        }
    }

    #[rstest]
    fn displayed_name_parses_back_to_rung(
        #[values(
            PermissionRung::Everyone,
            PermissionRung::Subscriber,
            PermissionRung::Vip,
            PermissionRung::Moderator,
            PermissionRung::Broadcaster
        )]
        rung: PermissionRung,
    ) {
        assert_eq!(rung.to_string().parse::<PermissionRung>(), Ok(rung));
    }

    #[rstest]
    fn serde_writes_persisted_name(
        #[values(
            PermissionRung::Everyone,
            PermissionRung::Subscriber,
            PermissionRung::Vip,
            PermissionRung::Moderator,
            PermissionRung::Broadcaster
        )]
        rung: PermissionRung,
    ) {
        assert_eq!(
            serde_json::to_string(&rung).unwrap(),
            format!("\"{}\"", rung.as_str())
        );
    }

    #[rstest]
    #[case::capitalized("Everyone")]
    #[case::uppercase("VIP")]
    #[case::plural_alias("mods")]
    #[case::empty("")]
    #[case::padded("vip ")]
    #[case::unknown_owner("owner")]
    #[case::unknown_regular("regular")]
    fn from_str_rejects_non_canonical_name_preserving_input(#[case] bad: &str) {
        assert_eq!(
            bad.parse::<PermissionRung>(),
            Err(TypesError::UnknownPermissionRung(bad.to_owned()))
        );
    }
}
