use std::collections::BTreeMap;

use forge_types::{
    ArgStack, CurrencyCode, DeclaredVariable, MICROS_PER_MAJOR_UNIT, MoneyAmount, PlatformId,
    SynthesisHint, Variant, VariantKind,
};
use rand::RngExt;
use time::OffsetDateTime;

use crate::kind_platform_contract::KindPlatformContract;
use crate::variables::{TriggerVariable, money_value};
use crate::vocabulary::{ActorRole, ActorSlot, CanonicalVariable, VariableStanding};

const DISPLAY_NAME_POOL: &[&str] = &[
    "TestUser",
    "StreamFan42",
    "NightOwl",
    "PixelPal",
    "CoolViewer",
];
const ACTOR_ID_POOL: &[&str] = &[
    "sample-user-1",
    "sample-user-2",
    "sample-user-3",
    "sample-user-4",
    "sample-user-5",
];
const SAMPLE_LOGIN_MARK: char = '~';
const MESSAGE_POOL: &[&str] = &[
    "hey, great stream!",
    "this is a test message",
    "love the content",
    "what game is this?",
    "first time here, hi!",
];
const SUB_TIER_POOL: &[&str] = &["1000", "2000", "3000"];
const SAMPLE_CURRENCY: &str = "UAH";
const SAMPLE_MAJOR_UNITS_MIN: i64 = 10;
const SAMPLE_MAJOR_UNITS_MAX: i64 = 1_000;
const NO_PLATFORM: &str = "";
const FALLBACK_TOKEN: &str = "sample";
const GENERIC_INT_MIN: i64 = 1;
const GENERIC_INT_MAX: i64 = 100;
const GENERIC_FLOAT_MIN: f64 = 0.01;
const GENERIC_FLOAT_MAX: f64 = 99.99;
const RATIO_RESOLUTION: i64 = 1_000;
const FIRST_IN_POOL: usize = 0;
const MID_RATIO_STEP: i64 = RATIO_RESOLUTION / 2;
const EVEN_ODDS: f64 = 0.5;

#[derive(Debug)]
pub struct SynthesisSample {
    platform: Option<PlatformId>,
    name_index: usize,
    message_index: usize,
    tier_index: usize,
    ratio_step: i64,
    flag: bool,
    now: OffsetDateTime,
}

impl SynthesisSample {
    pub fn random(contract: KindPlatformContract) -> Self {
        let mut rng = rand::rng();
        SynthesisSample {
            platform: contract.platform(),
            name_index: rng.random_range(0..DISPLAY_NAME_POOL.len()),
            message_index: rng.random_range(0..MESSAGE_POOL.len()),
            tier_index: rng.random_range(0..SUB_TIER_POOL.len()),
            ratio_step: rng.random_range(0..=RATIO_RESOLUTION),
            flag: rng.random_bool(EVEN_ODDS),
            now: OffsetDateTime::now_utc(),
        }
    }

    pub fn stable(contract: KindPlatformContract) -> Self {
        SynthesisSample {
            platform: contract.platform(),
            name_index: FIRST_IN_POOL,
            message_index: FIRST_IN_POOL,
            tier_index: FIRST_IN_POOL,
            ratio_step: MID_RATIO_STEP,
            flag: true,
            now: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn display_name(&self, role: ActorRole) -> &'static str {
        rotated(DISPLAY_NAME_POOL, self.name_index, role as usize)
    }

    fn actor_id(&self, role: ActorRole) -> &'static str {
        rotated(ACTOR_ID_POOL, self.name_index, role as usize)
    }

    fn message(&self) -> &'static str {
        rotated(MESSAGE_POOL, self.message_index, 0)
    }

    fn sub_tier(&self) -> &'static str {
        rotated(SUB_TIER_POOL, self.tier_index, 0)
    }

    fn money(&self) -> Option<MoneyAmount> {
        let major_units = self.bounded_int(SAMPLE_MAJOR_UNITS_MIN, SAMPLE_MAJOR_UNITS_MAX);
        let micros = u64::try_from(major_units)
            .ok()?
            .checked_mul(MICROS_PER_MAJOR_UNIT)?;
        let currency = CurrencyCode::parse(SAMPLE_CURRENCY).ok()?;
        Some(MoneyAmount::from_micros(micros, currency))
    }

    fn platform_name(&self) -> &'static str {
        self.platform.map_or(NO_PLATFORM, PlatformId::as_str)
    }

    fn ratio(&self) -> f64 {
        self.ratio_step as f64 / RATIO_RESOLUTION as f64
    }

    fn bounded_int(&self, min: i64, max: i64) -> i64 {
        let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
        lo.saturating_add_unsigned((hi.abs_diff(lo) as f64 * self.ratio()).round() as u64)
    }

    fn bounded_float(&self, min: f64, max: f64) -> f64 {
        min + (max - min) * self.ratio()
    }
}

pub fn synthesize_args(variables: &[TriggerVariable], sample: &SynthesisSample) -> ArgStack {
    let mut minted: BTreeMap<CanonicalVariable, Variant> = BTreeMap::new();
    let mut stack = ArgStack::new();
    for variable in variables {
        let value = match canonical_slot(variable.standing) {
            Some(canonical) => minted
                .entry(canonical)
                .or_insert_with(|| canonical_value(canonical, sample))
                .clone(),
            None => event_specific_value(&variable.declared, sample),
        };
        stack = stack.set(variable.declared.name.clone(), value);
    }
    stack
}

fn canonical_slot(standing: VariableStanding) -> Option<CanonicalVariable> {
    match standing {
        VariableStanding::Canonical(canonical) | VariableStanding::Legacy(canonical) => {
            Some(canonical)
        }
        VariableStanding::EventSpecific => None,
    }
}

fn canonical_value(canonical: CanonicalVariable, sample: &SynthesisSample) -> Variant {
    match canonical {
        CanonicalVariable::Actor { role, slot } => Variant::String(actor_value(role, slot, sample)),
        CanonicalVariable::SubTier => Variant::String(sample.sub_tier().to_owned()),
        CanonicalVariable::Money(slot) => money_value(slot, sample.money().as_ref()),
        CanonicalVariable::MessageText
        | CanonicalVariable::MessageId
        | CanonicalVariable::Count(_) => hinted_value(
            canonical.synthesis().as_ref(),
            canonical.kind(),
            canonical.name(),
            sample,
        ),
    }
}

fn actor_value(role: ActorRole, slot: ActorSlot, sample: &SynthesisSample) -> String {
    match slot {
        ActorSlot::Id => sample.actor_id(role).to_owned(),
        ActorSlot::Name => sample.display_name(role).to_owned(),
        ActorSlot::Login => login_of(sample.display_name(role)),
        ActorSlot::Platform => sample.platform_name().to_owned(),
    }
}

fn login_of(display_name: &str) -> String {
    std::iter::once(SAMPLE_LOGIN_MARK)
        .chain(
            display_name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .map(|c| c.to_ascii_lowercase()),
        )
        .collect()
}

fn event_specific_value(declared: &DeclaredVariable, sample: &SynthesisSample) -> Variant {
    hinted_value(
        declared.synthesis.as_ref(),
        declared.kind,
        &declared.name,
        sample,
    )
}

fn hinted_value(
    hint: Option<&SynthesisHint>,
    kind: VariantKind,
    token_base: &str,
    sample: &SynthesisSample,
) -> Variant {
    match hint {
        Some(SynthesisHint::Username) => {
            Variant::String(login_of(sample.display_name(ActorRole::Principal)))
        }
        Some(SynthesisHint::DisplayName) => {
            Variant::String(sample.display_name(ActorRole::Principal).to_owned())
        }
        Some(SynthesisHint::Message) => Variant::String(sample.message().to_owned()),
        Some(SynthesisHint::BoundedInt { min, max }) => {
            Variant::Int(sample.bounded_int(*min, *max))
        }
        None => untyped_value(kind, token_base, sample),
    }
}

fn untyped_value(kind: VariantKind, token_base: &str, sample: &SynthesisSample) -> Variant {
    match kind {
        VariantKind::String => Variant::String(sample_token(token_base)),
        VariantKind::Int => Variant::Int(sample.bounded_int(GENERIC_INT_MIN, GENERIC_INT_MAX)),
        VariantKind::Float => {
            Variant::Float(sample.bounded_float(GENERIC_FLOAT_MIN, GENERIC_FLOAT_MAX))
        }
        VariantKind::Bool => Variant::Bool(sample.flag),
        VariantKind::Datetime => Variant::Datetime(sample.now),
        VariantKind::Array => Variant::Array(vec![
            Variant::String(sample_token(token_base)),
            Variant::String(login_of(sample.display_name(ActorRole::Principal))),
        ]),
        VariantKind::Object => Variant::Object(BTreeMap::new()),
    }
}

fn rotated(pool: &[&'static str], index: usize, offset: usize) -> &'static str {
    pool[(index + offset) % pool.len()]
}

fn sample_token(base: &str) -> String {
    let slug: String = base
        .split_whitespace()
        .next()
        .unwrap_or(FALLBACK_TOKEN)
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if slug.is_empty() {
        FALLBACK_TOKEN.to_owned()
    } else {
        format!("{slug}_sample")
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use crate::vocabulary::CanonicalCount;

    use super::*;

    const PRINCIPAL_NAME: &str = "StreamFan42";
    const PRINCIPAL_LOGIN: &str = "~streamfan42";
    const PRINCIPAL_ID: &str = "sample-user-2";
    const MODERATOR_NAME: &str = "NightOwl";
    const MODERATOR_LOGIN: &str = "~nightowl";
    const MODERATOR_ID: &str = "sample-user-3";
    const CHOSEN_MESSAGE: &str = "love the content";

    fn sample() -> SynthesisSample {
        SynthesisSample {
            platform: Some(PlatformId::Kick),
            name_index: 1,
            message_index: 2,
            tier_index: 0,
            ratio_step: 250,
            flag: true,
            now: OffsetDateTime::UNIX_EPOCH,
        }
    }

    fn canonical_entry(canonical: CanonicalVariable) -> TriggerVariable {
        TriggerVariable::canonical(canonical)
    }

    fn legacy_entry(
        name: &str,
        kind: VariantKind,
        synthesis: Option<SynthesisHint>,
        superseded_by: CanonicalVariable,
    ) -> TriggerVariable {
        TriggerVariable {
            declared: DeclaredVariable {
                name: name.to_owned(),
                kind,
                synthesis,
            },
            standing: VariableStanding::Legacy(superseded_by),
        }
    }

    fn event_specific_entry(
        name: &str,
        kind: VariantKind,
        synthesis: Option<SynthesisHint>,
    ) -> TriggerVariable {
        TriggerVariable {
            declared: DeclaredVariable {
                name: name.to_owned(),
                kind,
                synthesis,
            },
            standing: VariableStanding::EventSpecific,
        }
    }

    fn text(value: &str) -> Option<Variant> {
        Some(Variant::String(value.to_owned()))
    }

    fn synthesize_one(variable: TriggerVariable) -> ArgStack {
        synthesize_args(&[variable], &sample())
    }

    mod legacy_alias {
        use super::*;

        #[rstest]
        #[case::display_name(
            "display_name",
            VariantKind::String,
            Some(SynthesisHint::DisplayName),
            CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Name)
        )]
        #[case::username(
            "username",
            VariantKind::String,
            Some(SynthesisHint::Username),
            CanonicalVariable::actor(ActorRole::Principal, ActorSlot::Login)
        )]
        #[case::content(
            "content",
            VariantKind::String,
            Some(SynthesisHint::Message),
            CanonicalVariable::MessageText
        )]
        #[case::months(
            "months",
            VariantKind::Int,
            Some(SynthesisHint::BoundedInt { min: 1, max: 24 }),
            CanonicalVariable::Count(CanonicalCount::SubCumulativeMonths)
        )]
        #[case::gifter_username(
            "gifter_username",
            VariantKind::String,
            Some(SynthesisHint::Username),
            CanonicalVariable::actor(ActorRole::Gifter, ActorSlot::Login)
        )]
        fn carries_value_minted_for_slot_it_supersedes(
            #[case] name: &str,
            #[case] kind: VariantKind,
            #[case] synthesis: Option<SynthesisHint>,
            #[case] canonical: CanonicalVariable,
        ) {
            let stack = synthesize_args(
                &[
                    legacy_entry(name, kind, synthesis, canonical),
                    canonical_entry(canonical),
                ],
                &sample(),
            );

            let minted = stack.get(canonical.name());
            assert!(minted.is_some(), "{} was never minted", canonical.name());
            assert_eq!(stack.get(name), minted);
        }

        #[test]
        fn count_alias_takes_canonical_range_past_its_own_declared_maximum() {
            let viewer_count = CanonicalVariable::Count(CanonicalCount::ViewerCount);
            let stack = synthesize_args(
                &[
                    legacy_entry(
                        "raid_viewer_count",
                        VariantKind::Int,
                        Some(SynthesisHint::BoundedInt { min: 0, max: 500 }),
                        viewer_count,
                    ),
                    canonical_entry(viewer_count),
                ],
                &sample(),
            );

            assert_eq!(stack.get("raid_viewer_count"), Some(&Variant::Int(12_500)));
        }

        #[rstest]
        #[case::principal("chatter_id", ActorRole::Principal, PRINCIPAL_ID)]
        #[case::moderator("deleted_by_id", ActorRole::Moderator, MODERATOR_ID)]
        fn id_alias_carries_its_roles_id(
            #[case] alias: &str,
            #[case] role: ActorRole,
            #[case] expected: &str,
        ) {
            let stack = synthesize_one(legacy_entry(
                alias,
                VariantKind::String,
                None,
                CanonicalVariable::actor(role, ActorSlot::Id),
            ));

            assert_eq!(stack.get(alias), text(expected).as_ref());
        }
    }

    mod actor {
        use super::*;

        #[rstest]
        #[case::principal(ActorRole::Principal, PRINCIPAL_NAME, PRINCIPAL_LOGIN)]
        #[case::moderator(ActorRole::Moderator, MODERATOR_NAME, MODERATOR_LOGIN)]
        fn login_is_same_actors_display_name_lowercased_behind_sample_mark(
            #[case] role: ActorRole,
            #[case] name: &str,
            #[case] login: &str,
        ) {
            let name_slot = CanonicalVariable::actor(role, ActorSlot::Name);
            let login_slot = CanonicalVariable::actor(role, ActorSlot::Login);
            let stack = synthesize_args(
                &[canonical_entry(name_slot), canonical_entry(login_slot)],
                &sample(),
            );

            assert_eq!(
                (stack.get(name_slot.name()), stack.get(login_slot.name())),
                (text(name).as_ref(), text(login).as_ref())
            );
        }

        #[test]
        fn distinct_roles_hold_distinct_ids() {
            let stack = synthesize_args(
                &[
                    canonical_entry(CanonicalVariable::actor(
                        ActorRole::Principal,
                        ActorSlot::Id,
                    )),
                    canonical_entry(CanonicalVariable::actor(
                        ActorRole::Moderator,
                        ActorSlot::Id,
                    )),
                ],
                &sample(),
            );

            assert_eq!(
                (stack.get("user_id"), stack.get("moderator_id")),
                (text(PRINCIPAL_ID).as_ref(), text(MODERATOR_ID).as_ref())
            );
        }

        fn could_be_real_twitch_login(login: &str) -> bool {
            (4..=25).contains(&login.len())
                && login
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        }

        #[test]
        fn no_synthesized_id_or_login_can_belong_to_real_account() {
            let mut variables: Vec<TriggerVariable> = ActorRole::ALL
                .iter()
                .flat_map(|role| {
                    [ActorSlot::Id, ActorSlot::Login]
                        .map(|slot| canonical_entry(CanonicalVariable::actor(*role, slot)))
                })
                .collect();
            variables.push(event_specific_entry(
                "raider_login",
                VariantKind::String,
                Some(SynthesisHint::Username),
            ));

            for name_index in 0..DISPLAY_NAME_POOL.len() {
                let stack = synthesize_args(
                    &variables,
                    &SynthesisSample {
                        name_index,
                        ..sample()
                    },
                );
                for variable in &variables {
                    let name = variable.declared.name.as_str();
                    let Some(Variant::String(value)) = stack.get(name) else {
                        panic!("{name} was never minted as text");
                    };
                    let looks_real = if name.ends_with("_id") {
                        value.chars().all(|c| c.is_ascii_digit())
                    } else {
                        could_be_real_twitch_login(value)
                    };
                    assert!(!looks_real, "{name} = {value:?} at name index {name_index}");
                }
            }
        }

        #[rstest]
        #[case::platform_specific(Some(PlatformId::Kick), "kick")]
        #[case::universal(None, "")]
        fn platform_slot_reports_descriptors_own_platform(
            #[case] platform: Option<PlatformId>,
            #[case] expected: &str,
        ) {
            let stack = synthesize_args(
                &[
                    canonical_entry(CanonicalVariable::actor(
                        ActorRole::Principal,
                        ActorSlot::Platform,
                    )),
                    canonical_entry(CanonicalVariable::actor(
                        ActorRole::Gifter,
                        ActorSlot::Platform,
                    )),
                ],
                &SynthesisSample {
                    platform,
                    ..sample()
                },
            );

            assert_eq!(
                (stack.get("user_platform"), stack.get("gifter_platform")),
                (text(expected).as_ref(), text(expected).as_ref())
            );
        }
    }

    mod event_specific {
        use super::*;

        #[rstest]
        #[case::bounded_int(
            VariantKind::Int,
            SynthesisHint::BoundedInt { min: 10, max: 20 },
            Variant::Int(13)
        )]
        #[case::display_name(
            VariantKind::String,
            SynthesisHint::DisplayName,
            Variant::String(PRINCIPAL_NAME.to_owned())
        )]
        #[case::message(
            VariantKind::String,
            SynthesisHint::Message,
            Variant::String(CHOSEN_MESSAGE.to_owned())
        )]
        #[case::username(
            VariantKind::String,
            SynthesisHint::Username,
            Variant::String(PRINCIPAL_LOGIN.to_owned())
        )]
        fn follows_its_own_hint(
            #[case] kind: VariantKind,
            #[case] hint: SynthesisHint,
            #[case] expected: Variant,
        ) {
            let stack = synthesize_one(event_specific_entry("payload", kind, Some(hint)));

            assert_eq!(stack.get("payload"), Some(&expected));
        }

        #[rstest]
        #[case::string(VariantKind::String, Variant::String("payload_sample".to_owned()))]
        #[case::int(VariantKind::Int, Variant::Int(26))]
        #[case::bool(VariantKind::Bool, Variant::Bool(true))]
        #[case::datetime(VariantKind::Datetime, Variant::Datetime(OffsetDateTime::UNIX_EPOCH))]
        #[case::object(VariantKind::Object, Variant::Object(BTreeMap::new()))]
        #[case::array(
            VariantKind::Array,
            Variant::Array(vec![
                Variant::String("payload_sample".to_owned()),
                Variant::String(PRINCIPAL_LOGIN.to_owned()),
            ])
        )]
        fn falls_back_to_declared_kind_without_hint(
            #[case] kind: VariantKind,
            #[case] expected: Variant,
        ) {
            let stack = synthesize_one(event_specific_entry("payload", kind, None));

            assert_eq!(stack.get("payload"), Some(&expected));
        }

        #[test]
        fn unhinted_float_lands_inside_generic_float_span() {
            let stack = synthesize_one(event_specific_entry("payload", VariantKind::Float, None));

            assert!(matches!(
                stack.get("payload"),
                Some(Variant::Float(value)) if (value - 25.005).abs() < 1e-9
            ));
        }

        #[rstest]
        #[case::reward_id("reward_id", "rewardid_sample")]
        #[case::gift_id("gift_id", "giftid_sample")]
        #[case::no_alphanumerics("???", "sample")]
        fn string_sample_is_named_after_variable(#[case] name: &str, #[case] expected: &str) {
            let stack = synthesize_one(event_specific_entry(name, VariantKind::String, None));

            assert_eq!(stack.get(name), text(expected).as_ref());
        }
    }

    mod bounded_int_hint {
        use super::*;

        #[rstest]
        #[case::range_start(0, 1)]
        #[case::range_end(RATIO_RESOLUTION, 120)]
        #[case::midpoint(RATIO_RESOLUTION / 2, 61)]
        #[case::quarter(250, 31)]
        fn scales_ratio_across_declared_range(#[case] ratio_step: i64, #[case] expected: i64) {
            let months = CanonicalVariable::Count(CanonicalCount::SubCumulativeMonths);
            let stack = synthesize_args(
                &[canonical_entry(months)],
                &SynthesisSample {
                    ratio_step,
                    ..sample()
                },
            );

            assert_eq!(
                stack.get("sub_cumulative_months"),
                Some(&Variant::Int(expected))
            );
        }
    }

    mod money {
        use super::*;
        use crate::vocabulary::MoneySlot;

        #[test]
        fn slots_describe_one_coherent_amount() {
            let variables: Vec<TriggerVariable> = MoneySlot::ALL
                .into_iter()
                .map(|slot| canonical_entry(CanonicalVariable::Money(slot)))
                .collect();

            let stack = synthesize_args(
                &variables,
                &SynthesisSample::stable(KindPlatformContract::Universal),
            );

            assert_eq!(
                MoneySlot::ALL.map(|slot| stack.get(CanonicalVariable::Money(slot).name())),
                [
                    Some(&Variant::Int(505_000_000)),
                    Some(&Variant::Float(505.0)),
                    text("UAH").as_ref(),
                    text("\u{20b4}505").as_ref(),
                ]
            );
        }
    }
}
