use forge_types::IntegrationId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionsTally {
    pub connections: Vec<(IntegrationId, bool)>,
    pub connected: usize,
    pub total: usize,
}

impl ConnectionsTally {
    pub fn of_enabled(
        connections: &[(IntegrationId, bool)],
        is_enabled: impl Fn(&IntegrationId) -> bool,
    ) -> Self {
        let connections: Vec<(IntegrationId, bool)> = connections
            .iter()
            .filter(|(integ, _)| is_enabled(integ))
            .cloned()
            .collect();
        Self {
            connected: connections.iter().filter(|(_, ok)| *ok).count(),
            total: connections.len(),
            connections,
        }
    }

    pub fn warn(&self) -> bool {
        self.connected < self.total
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const ROSTER: &[&str] = &[
        "twitch",
        "youtube",
        "kick",
        "donatello",
        "monobank",
        "obs",
        "vtube",
        "discord",
    ];
    const USUAL_SIX: &[&str] = &[
        "twitch",
        "youtube",
        "obs",
        "donatello",
        "monobank",
        "discord",
    ];

    fn ids(raw: &[&'static str]) -> Vec<IntegrationId> {
        raw.iter()
            .map(|id| IntegrationId::from_static(id))
            .collect()
    }

    fn roster_with(connected: &[&'static str]) -> Vec<(IntegrationId, bool)> {
        let connected = ids(connected);
        ids(ROSTER)
            .into_iter()
            .map(|id| {
                let ok = connected.contains(&id);
                (id, ok)
            })
            .collect()
    }

    fn tally(enabled: &[&'static str], connected: &[&'static str]) -> ConnectionsTally {
        let enabled = ids(enabled);
        ConnectionsTally::of_enabled(&roster_with(connected), |id| enabled.contains(id))
    }

    mod of_enabled {
        use super::*;

        #[rstest]
        #[case::everything_switched_off(&[], &["twitch", "obs"], (0, 0))]
        #[case::one_of_two_enabled_connected(&["twitch", "kick"], &["twitch", "obs"], (1, 2))]
        #[case::connected_but_switched_off(&["kick"], &["twitch", "obs"], (0, 1))]
        #[case::six_enabled_four_connected(
            USUAL_SIX,
            &["twitch", "youtube", "obs", "donatello"],
            (4, 6)
        )]
        #[case::donations_with_discord_connected(
            USUAL_SIX,
            &["twitch", "monobank", "discord"],
            (3, 6)
        )]
        #[case::whole_roster_connected(ROSTER, ROSTER, (8, 8))]
        #[case::nothing_connected_yet(USUAL_SIX, &[], (0, 6))]
        fn counts_connected_among_enabled(
            #[case] enabled: &[&'static str],
            #[case] connected: &[&'static str],
            #[case] expected: (usize, usize),
        ) {
            let tally = tally(enabled, connected);

            assert_eq!((tally.connected, tally.total), expected);
        }

        #[test]
        fn keeps_enabled_entries_in_roster_order() {
            let tally = tally(&["obs", "twitch", "discord"], &["obs"]);

            assert_eq!(
                tally.connections,
                vec![
                    (IntegrationId::from_static("twitch"), false),
                    (IntegrationId::from_static("obs"), true),
                    (IntegrationId::from_static("discord"), false),
                ]
            );
        }
    }

    mod warn {
        use super::*;

        #[rstest]
        #[case::one_enabled_down(&["twitch", "obs"], &["twitch"], true)]
        #[case::all_enabled_connected(&["twitch", "obs"], &["twitch", "obs"], false)]
        #[case::nothing_enabled(&[], &[], false)]
        fn raised_only_while_enabled_integration_is_down(
            #[case] enabled: &[&'static str],
            #[case] connected: &[&'static str],
            #[case] warn: bool,
        ) {
            assert_eq!(tally(enabled, connected).warn(), warn);
        }
    }
}
