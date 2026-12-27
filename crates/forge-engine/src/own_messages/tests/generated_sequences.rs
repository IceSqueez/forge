use std::time::{Duration, Instant};

use forge_events::{ChatReceiveHealth, SendOrigin, SenderRole};
use forge_types::{AuthorAccount, EventId, PlatformId};

use super::super::facts::{DispatchFact, LineVerdict, ObservedLine, OutcomeFact};
use super::super::model::{EchoBoundsOf, OwnMessageModel};
use super::{ECHO_BOUND, SEND_CALL_CEILING, TICK, WARM, bot_account_echo, bot_or_streamer_echo};

const SEEDS: u64 = 300;
const SPAN: Duration = Duration::from_secs(120);
const BURST: Duration = Duration::from_secs(2);
const OVERFLOWING_SENDS: u64 = 300;
const MOST_SENDS: u64 = 30;
const MOST_PRE_HISTORY_ECHOES: u64 = 3;
const MOST_NOISE_LINES: u64 = 10;
const MOST_HEALTH_FLIPS: u64 = 6;
const LATEST_FIRST_HEALTHY: Duration = Duration::from_secs(5);
const WEAKENING_SALT: u64 = 0xA5A5_A5A5;
const TEXTS: [&str; 5] = [
    "hi",
    "gg",
    "welcome in",
    "!so someone",
    "thanks for the follow",
];

struct Seeded(u64);

impl Seeded {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn percent(&mut self, chance: u64) -> bool {
        self.below(100) < chance
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len() as u64) as usize]
    }

    fn up_to(&mut self, most: Duration) -> Duration {
        Duration::from_millis(self.below(most.as_millis() as u64 + 1))
    }

    fn text(&mut self) -> String {
        self.pick(&TEXTS).to_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expect {
    NonGenuine,
    ForgeLine,
    Genuine,
    Anything,
}

impl Expect {
    fn holds_for(self, verdict: LineVerdict) -> bool {
        match self {
            Self::NonGenuine => verdict != LineVerdict::Genuine,
            Self::ForgeLine => verdict == LineVerdict::ForgeLine,
            Self::Genuine => verdict == LineVerdict::Genuine,
            Self::Anything => true,
        }
    }
}

#[derive(Debug, Clone)]
struct Line {
    message_id: String,
    account: AuthorAccount,
    mirrored: bool,
    text: String,
    expect: Expect,
}

#[derive(Debug, Clone)]
enum Fact {
    Health(ChatReceiveHealth),
    Dispatch(DispatchFact),
    Outcome(EventId, OutcomeFact),
    Line(Line),
}

#[derive(Debug, Clone)]
struct Step {
    at: Duration,
    order: usize,
    platform: PlatformId,
    fact: Fact,
}

#[derive(Debug, Clone, Copy)]
struct Shape {
    flapping: bool,
    overflowing: bool,
    bot_echo_may_be_streamer: bool,
}

impl Shape {
    fn bounds(self) -> EchoBoundsOf {
        if self.bot_echo_may_be_streamer {
            bot_or_streamer_echo
        } else {
            bot_account_echo
        }
    }

    fn all() -> Vec<Self> {
        let mut shapes = Vec::new();
        for flapping in [false, true] {
            for overflowing in [false, true] {
                for bot_echo_may_be_streamer in [false, true] {
                    shapes.push(Self {
                        flapping,
                        overflowing,
                        bot_echo_may_be_streamer,
                    });
                }
            }
        }
        shapes
    }
}

const ANY_OWN_ACCOUNT: [AuthorAccount; 3] = [
    AuthorAccount::ConnectedBot,
    AuthorAccount::PossiblyBot,
    AuthorAccount::Streamer,
];
const BOT_ACCOUNTS: [AuthorAccount; 2] = [AuthorAccount::ConnectedBot, AuthorAccount::PossiblyBot];

struct Scenario {
    rng: Seeded,
    platform: PlatformId,
    steps: Vec<Step>,
    ids: usize,
}

impl Scenario {
    fn push(&mut self, at: Duration, fact: Fact) {
        let order = self.steps.len();
        self.steps.push(Step {
            at,
            order,
            platform: self.platform,
            fact,
        });
    }

    fn fresh_id(&mut self) -> String {
        self.ids += 1;
        format!("{}-{}", self.platform.as_str(), self.ids)
    }

    fn line(&mut self, at: Duration, account: AuthorAccount, text: String, expect: Expect) {
        let message_id = self.fresh_id();
        self.push(
            at,
            Fact::Line(Line {
                message_id,
                account,
                mirrored: false,
                text,
                expect,
            }),
        );
    }

    fn echo_account(&mut self, acting: Option<SenderRole>, shape: Shape) -> AuthorAccount {
        match acting {
            Some(SenderRole::Streamer) => AuthorAccount::Streamer,
            Some(SenderRole::Bot) if shape.bot_echo_may_be_streamer => {
                self.rng.pick(&ANY_OWN_ACCOUNT)
            }
            Some(SenderRole::Bot) => self.rng.pick(&BOT_ACCOUNTS),
            None => self.rng.pick(&ANY_OWN_ACCOUNT),
        }
    }

    fn outcome(
        &mut self,
        acting: Option<SenderRole>,
        message_id: &str,
        text: &str,
    ) -> Option<OutcomeFact> {
        match self.rng.below(100) {
            0..50 => Some(OutcomeFact::Delivered {
                message_id: self.rng.percent(70).then(|| message_id.to_owned()),
                acting,
                text: text.to_owned(),
            }),
            50..70 => Some(OutcomeFact::Unknown),
            70..85 => Some(OutcomeFact::NotDelivered),
            _ => None,
        }
    }

    fn send(&mut self, dispatched_at: Duration, shape: Shape) {
        let send = EventId::new();
        let origin = if self.rng.percent(80) {
            SendOrigin::Automation
        } else {
            SendOrigin::Operator
        };
        let acting = self
            .rng
            .pick(&[None, Some(SenderRole::Streamer), Some(SenderRole::Bot)]);
        let text = self.rng.text();
        self.push(
            dispatched_at,
            Fact::Dispatch(DispatchFact {
                send,
                origin,
                acting,
                text: text.clone(),
            }),
        );
        let answered_at = dispatched_at + self.rng.up_to(SEND_CALL_CEILING);
        let message_id = self.fresh_id();
        let outcome = self.outcome(acting, &message_id, &text);
        let echo_due_from = match outcome {
            Some(OutcomeFact::NotDelivered) => None,
            Some(_) => Some(answered_at),
            None => Some(dispatched_at + SEND_CALL_CEILING),
        };
        if let Some(outcome) = outcome {
            self.push(answered_at, Fact::Outcome(send, outcome));
        }
        let Some(echo_due_from) = echo_due_from else {
            return;
        };
        let latest_echo = echo_due_from + ECHO_BOUND - dispatched_at - TICK;
        let echo_at = dispatched_at + TICK + self.rng.up_to(latest_echo);
        if self.rng.percent(30) {
            let typed_at = dispatched_at + self.rng.up_to(echo_at - dispatched_at);
            self.line(
                typed_at,
                AuthorAccount::Streamer,
                text.clone(),
                Expect::Anything,
            );
        }
        if self.rng.percent(20) {
            let mirrored_at = dispatched_at + self.rng.up_to(echo_at - dispatched_at);
            self.push(
                mirrored_at,
                Fact::Line(Line {
                    message_id: message_id.clone(),
                    account: AuthorAccount::Other,
                    mirrored: true,
                    text: text.clone(),
                    expect: Expect::Genuine,
                }),
            );
        }
        let account = self.echo_account(acting, shape);
        let echo_id = if self.rng.percent(70) {
            message_id
        } else {
            self.fresh_id()
        };
        let echo_text = if self.rng.percent(70) {
            text
        } else {
            format!("{text} as the platform shows it")
        };
        let expect = match origin {
            SendOrigin::Automation => Expect::NonGenuine,
            SendOrigin::Operator => Expect::Anything,
        };
        self.push(
            echo_at,
            Fact::Line(Line {
                message_id: echo_id,
                account,
                mirrored: false,
                text: echo_text,
                expect,
            }),
        );
    }
}

fn generate(seed: u64, shape: Shape, platform: PlatformId) -> Vec<Step> {
    let mut scenario = Scenario {
        rng: Seeded::new(seed),
        platform,
        steps: Vec::new(),
        ids: 0,
    };
    let first_healthy = scenario.rng.up_to(LATEST_FIRST_HEALTHY);
    scenario.push(first_healthy, Fact::Health(ChatReceiveHealth::Healthy));
    for _ in 0..scenario.rng.below(MOST_PRE_HISTORY_ECHOES + 1) {
        let at = first_healthy + scenario.rng.up_to(ECHO_BOUND);
        let account = scenario
            .rng
            .pick(&[AuthorAccount::Streamer, AuthorAccount::PossiblyBot]);
        let text = scenario.rng.text();
        scenario.line(at, account, text, Expect::NonGenuine);
    }
    let (sends, window) = if shape.overflowing {
        (OVERFLOWING_SENDS, BURST)
    } else {
        (1 + scenario.rng.below(MOST_SENDS), SPAN)
    };
    for _ in 0..sends {
        let at = first_healthy + scenario.rng.up_to(window);
        scenario.send(at, shape);
    }
    for (account, expect) in [
        (AuthorAccount::Other, Expect::Genuine),
        (AuthorAccount::ConnectedBot, Expect::ForgeLine),
        (AuthorAccount::Streamer, Expect::Anything),
    ] {
        for _ in 0..scenario.rng.below(MOST_NOISE_LINES + 1) {
            let at = scenario.rng.up_to(SPAN);
            let text = scenario.rng.text();
            scenario.line(at, account, text, expect);
        }
    }
    if shape.flapping {
        let mut flips: Vec<Duration> = (0..scenario.rng.below(MOST_HEALTH_FLIPS + 1))
            .map(|_| first_healthy + TICK + scenario.rng.up_to(SPAN))
            .collect();
        flips.sort();
        for (index, at) in flips.into_iter().enumerate() {
            let health = if index % 2 == 0 {
                ChatReceiveHealth::Unhealthy
            } else {
                ChatReceiveHealth::Healthy
            };
            scenario.push(at, Fact::Health(health));
        }
    }
    let mut steps = scenario.steps;
    steps.sort_by_key(|step| (step.at, step.order));
    steps
}

fn replay(steps: &[Step], bounds_of: EchoBoundsOf) -> Vec<(Step, LineVerdict)> {
    let mut model = OwnMessageModel::new(bounds_of);
    let base = Instant::now();
    let mut verdicts = Vec::new();
    for step in steps {
        let at = base + step.at;
        match &step.fact {
            Fact::Health(health) => model.receive_health(step.platform, *health, at),
            Fact::Dispatch(dispatch) => model.dispatched(step.platform, dispatch.clone(), at),
            Fact::Outcome(send, outcome) => {
                model.settled(step.platform, *send, outcome.clone(), at);
            }
            Fact::Line(line) => {
                let observed = ObservedLine {
                    message_id: &line.message_id,
                    account: line.account,
                    mirrored: line.mirrored,
                    text: &line.text,
                };
                verdicts.push((step.clone(), model.judge(step.platform, &observed, at)));
            }
        }
    }
    verdicts
}

fn broken_expectations(expected: Expect, shapes: &[Shape]) -> Vec<(u64, Shape, Step, LineVerdict)> {
    let mut broken = Vec::new();
    for shape in shapes {
        for seed in 0..SEEDS {
            let steps = generate(seed, *shape, PlatformId::Twitch);
            for (step, verdict) in replay(&steps, shape.bounds()) {
                if let Fact::Line(line) = &step.fact
                    && line.expect == expected
                    && !expected.holds_for(verdict)
                {
                    broken.push((seed, *shape, step.clone(), verdict));
                }
            }
        }
    }
    broken
}

#[test]
fn automation_echo_is_never_genuine() {
    let missed = broken_expectations(Expect::NonGenuine, &Shape::all());

    assert!(
        missed.is_empty(),
        "{} missed, first {:?}",
        missed.len(),
        missed.first()
    );
}

#[test]
fn connected_bot_line_is_always_forge_line() {
    let wrong = broken_expectations(Expect::ForgeLine, &Shape::all());

    assert!(
        wrong.is_empty(),
        "{} wrong, first {:?}",
        wrong.len(),
        wrong.first()
    );
}

#[test]
fn other_account_line_is_always_genuine() {
    let demoted = broken_expectations(Expect::Genuine, &Shape::all());

    assert!(
        demoted.is_empty(),
        "{} demoted, first {:?}",
        demoted.len(),
        demoted.first()
    );
}

fn last_guarded_moment(steps: &[Step]) -> Duration {
    steps
        .iter()
        .map(|step| match step.fact {
            Fact::Health(_) | Fact::Outcome(..) => step.at + ECHO_BOUND,
            Fact::Dispatch(_) => step.at + SEND_CALL_CEILING + ECHO_BOUND,
            Fact::Line(_) => Duration::ZERO,
        })
        .max()
        .unwrap_or_default()
}

#[test]
fn no_own_line_is_demoted_past_ceiling_plus_echo_bound_when_receive_stays_healthy() {
    for bot_echo_may_be_streamer in [false, true] {
        let shape = Shape {
            flapping: false,
            overflowing: false,
            bot_echo_may_be_streamer,
        };
        for seed in 0..SEEDS {
            let mut steps = generate(seed, shape, PlatformId::Twitch);
            let after_everything = last_guarded_moment(&steps) + TICK;
            for account in [AuthorAccount::Streamer, AuthorAccount::PossiblyBot] {
                steps.push(Step {
                    at: after_everything,
                    order: steps.len(),
                    platform: PlatformId::Twitch,
                    fact: Fact::Line(Line {
                        message_id: format!("probe-{account:?}"),
                        account,
                        mirrored: false,
                        text: TEXTS[0].to_owned(),
                        expect: Expect::Genuine,
                    }),
                });
            }

            let lingering: Vec<_> = replay(&steps, shape.bounds())
                .into_iter()
                .filter(|(step, verdict)| {
                    step.at == after_everything && *verdict != LineVerdict::Genuine
                })
                .collect();

            assert!(lingering.is_empty(), "seed {seed} {shape:?}: {lingering:?}");
        }
    }
}

fn weakened(steps: &[Step], seed: u64) -> Vec<Step> {
    let mut rng = Seeded::new(seed ^ WEAKENING_SALT);
    steps
        .iter()
        .filter_map(|step| match &step.fact {
            Fact::Outcome(send, outcome) => match rng.below(3) {
                0 => None,
                1 if matches!(outcome, OutcomeFact::Delivered { .. }) => Some(Step {
                    fact: Fact::Outcome(*send, OutcomeFact::Unknown),
                    ..step.clone()
                }),
                _ => Some(step.clone()),
            },
            _ => Some(step.clone()),
        })
        .collect()
}

#[test]
fn weakening_outcomes_never_turns_line_genuine() {
    for shape in Shape::all() {
        for seed in 0..SEEDS {
            let steps = generate(seed, shape, PlatformId::Twitch);
            let original = replay(&steps, shape.bounds());
            let weaker = replay(&weakened(&steps, seed), shape.bounds());

            let freed: Vec<_> = original
                .iter()
                .zip(&weaker)
                .filter(|((_, before), (_, after))| {
                    *before != LineVerdict::Genuine && *after == LineVerdict::Genuine
                })
                .map(|((step, _), _)| step.clone())
                .collect();

            assert!(freed.is_empty(), "seed {seed} {shape:?}: {freed:?}");
        }
    }
}

#[test]
fn other_platform_facts_never_change_verdict() {
    for shape in Shape::all() {
        for seed in 0..SEEDS {
            let alone = generate(seed, shape, PlatformId::Twitch);
            let mut mixed = alone.clone();
            mixed.extend(generate(seed + SEEDS, shape, PlatformId::Kick));
            mixed.sort_by_key(|step| step.at);
            let twitch_verdicts = |steps: &[Step]| -> Vec<LineVerdict> {
                replay(steps, shape.bounds())
                    .into_iter()
                    .filter(|(step, _)| step.platform == PlatformId::Twitch)
                    .map(|(_, verdict)| verdict)
                    .collect()
            };

            assert_eq!(
                twitch_verdicts(&mixed),
                twitch_verdicts(&alone),
                "seed {seed} {shape:?}"
            );
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Short {
    Dispatch,
    Delivered,
    Unknown,
    NotDelivered,
    Echo,
    StreamerSameText,
    StreamerOtherText,
    OtherAccount,
    ConnectedBot,
    MirroredWithId,
}

const SHORT_ALPHABET: [Short; 10] = [
    Short::Dispatch,
    Short::Delivered,
    Short::Unknown,
    Short::NotDelivered,
    Short::Echo,
    Short::StreamerSameText,
    Short::StreamerOtherText,
    Short::OtherAccount,
    Short::ConnectedBot,
    Short::MirroredWithId,
];
const SHORT_LENGTH: usize = 4;
const SEND_ID: &str = "send-1";
const SEND_TEXT: &str = "hi";

fn short_sequences() -> Vec<Vec<Short>> {
    let mut sequences = Vec::new();
    let mut frontier = vec![Vec::new()];
    for _ in 0..SHORT_LENGTH {
        frontier = frontier
            .iter()
            .flat_map(|prefix: &Vec<Short>| {
                SHORT_ALPHABET.iter().map(move |next| {
                    let mut longer = prefix.clone();
                    longer.push(*next);
                    longer
                })
            })
            .collect();
        sequences.extend(frontier.iter().cloned());
    }
    sequences
}

fn short_line(fact: Short) -> Option<(AuthorAccount, &'static str, bool, &'static str)> {
    match fact {
        Short::Echo => Some((AuthorAccount::Streamer, SEND_ID, false, SEND_TEXT)),
        Short::StreamerSameText => Some((AuthorAccount::Streamer, "typed", false, SEND_TEXT)),
        Short::StreamerOtherText => Some((AuthorAccount::Streamer, "typed", false, "other")),
        Short::OtherAccount => Some((AuthorAccount::Other, "viewer", false, SEND_TEXT)),
        Short::ConnectedBot => Some((AuthorAccount::ConnectedBot, "bot", false, "other")),
        Short::MirroredWithId => Some((AuthorAccount::Other, SEND_ID, true, SEND_TEXT)),
        Short::Dispatch | Short::Delivered | Short::Unknown | Short::NotDelivered => None,
    }
}

fn judge_short(sequence: &[Short]) -> Vec<Option<LineVerdict>> {
    let platform = PlatformId::Twitch;
    let mut model = OwnMessageModel::new(bot_account_echo);
    let base = Instant::now();
    let send = EventId::new();
    model.receive_health(platform, ChatReceiveHealth::Healthy, base);
    let mut verdicts = Vec::new();
    for (fact, step) in sequence.iter().zip(1u32..) {
        let at = base + WARM + TICK * step;
        let settled = match fact {
            Short::Delivered => Some(OutcomeFact::Delivered {
                message_id: Some(SEND_ID.to_owned()),
                acting: Some(SenderRole::Streamer),
                text: SEND_TEXT.to_owned(),
            }),
            Short::Unknown => Some(OutcomeFact::Unknown),
            Short::NotDelivered => Some(OutcomeFact::NotDelivered),
            _ => None,
        };
        if let Some(outcome) = settled {
            model.settled(platform, send, outcome, at);
        }
        if *fact == Short::Dispatch {
            let dispatch = DispatchFact {
                send,
                origin: SendOrigin::Automation,
                acting: Some(SenderRole::Streamer),
                text: SEND_TEXT.to_owned(),
            };
            model.dispatched(platform, dispatch, at);
        }
        verdicts.push(
            short_line(*fact).map(|(account, message_id, mirrored, text)| {
                let line = ObservedLine {
                    message_id,
                    account,
                    mirrored,
                    text,
                };
                model.judge(platform, &line, at)
            }),
        );
    }
    verdicts
}

fn opens(fact: &Short) -> bool {
    matches!(fact, Short::Dispatch | Short::Delivered | Short::Unknown)
}

fn first_short_violation(sequence: &[Short], verdicts: &[Option<LineVerdict>]) -> Option<usize> {
    let mut echo_seen = false;
    for (index, (fact, verdict)) in sequence.iter().zip(verdicts).enumerate() {
        let Some(verdict) = *verdict else {
            continue;
        };
        let before = &sequence[..index];
        let refused = before.contains(&Short::NotDelivered);
        let nothing_open = match before.iter().rposition(|fact| *fact == Short::NotDelivered) {
            Some(refusal) => !before[refusal..].iter().any(opens),
            None => !before.iter().any(opens),
        };
        let holds = match fact {
            Short::ConnectedBot => verdict == LineVerdict::ForgeLine,
            Short::OtherAccount | Short::MirroredWithId => verdict == LineVerdict::Genuine,
            Short::Echo if !echo_seen && before.contains(&Short::Dispatch) && !refused => {
                verdict != LineVerdict::Genuine
            }
            _ if nothing_open => verdict == LineVerdict::Genuine,
            _ => true,
        };
        echo_seen |= *fact == Short::Echo;
        if !holds {
            return Some(index);
        }
    }
    None
}

#[test]
fn short_single_send_sequences_keep_identity_invariants() {
    let broken: Vec<_> = short_sequences()
        .into_iter()
        .filter_map(|sequence| {
            let verdicts = judge_short(&sequence);
            first_short_violation(&sequence, &verdicts).map(|at| (sequence, verdicts, at))
        })
        .collect();

    assert!(
        broken.is_empty(),
        "{} sequences broke, first {:?}",
        broken.len(),
        broken.first()
    );
}
