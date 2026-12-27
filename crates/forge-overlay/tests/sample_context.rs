#![expect(clippy::panic, reason = "test fixtures assert directly")]
use forge_overlay::config::{HEADLINE, SPEECH, SUBLINE};
use forge_overlay::kinds::alert::AlertOverlayKind;
use forge_overlay::{
    OverlayConfig, SampleContext, SampleTrigger, sample_content, sample_content_from,
    sample_context,
};
use forge_registry::{CanonicalCount, CanonicalVariable, VariableStanding};
use forge_registry::{KindPlatformContract, TriggerVariable};
use forge_types::{DeclaredVariable, PlatformId, Variant, VariantKind};
use rstest::rstest;

const CHATTER: &str = "stub.chatter";
const RAIDER: &str = "stub.raider";
const UNSHIPPED: &str = "vendor.kind_this_build_lacks";
const MESSAGE_TOKEN: &str = "%message_text%";
const VIEWER_TOKEN: &str = "%viewer_count%";
const STAMP_TOKEN: &str = "%stamped_at%";
const STAMP_NAME: &str = "stamped_at";
const UNIX_EPOCH_TEXT: &str = "1970-01-01T00:00:00Z";

fn feed(kind_id: &str, variables: Vec<TriggerVariable>) -> SampleTrigger {
    SampleTrigger {
        kind_id: kind_id.to_owned(),
        contract: KindPlatformContract::PlatformSpecific(PlatformId::Twitch),
        variables,
    }
}

fn chatter() -> SampleTrigger {
    feed(
        CHATTER,
        vec![TriggerVariable::canonical(CanonicalVariable::MessageText)],
    )
}

fn raider() -> SampleTrigger {
    feed(
        RAIDER,
        vec![TriggerVariable::canonical(CanonicalVariable::Count(
            CanonicalCount::ViewerCount,
        ))],
    )
}

fn unshipped() -> SampleTrigger {
    feed(UNSHIPPED, Vec::new())
}

fn stamped() -> SampleTrigger {
    feed(
        CHATTER,
        vec![TriggerVariable {
            declared: DeclaredVariable {
                name: STAMP_NAME.to_owned(),
                kind: VariantKind::Datetime,
                synthesis: None,
            },
            standing: VariableStanding::EventSpecific,
        }],
    )
}

fn stored(headline: &str, subline: &str) -> OverlayConfig {
    OverlayConfig::from([
        (HEADLINE.to_owned(), Variant::String(headline.to_owned())),
        (SUBLINE.to_owned(), Variant::String(subline.to_owned())),
    ])
}

fn rendered(context: &SampleContext, headline: &str, subline: &str) -> (String, String) {
    let content = sample_content(&AlertOverlayKind, &stored(headline, subline), context);
    let read = |key: &str| {
        content
            .get(key)
            .and_then(Variant::as_str)
            .unwrap_or_else(|| panic!("the sample left {key} unfilled"))
            .to_owned()
    };
    (read(HEADLINE), read(SUBLINE))
}

fn resolves(context: &SampleContext, token: &str) -> bool {
    rendered(context, token, token).0 != token
}

mod context {
    use super::*;

    #[rstest]
    #[case::chatter(chatter(), MESSAGE_TOKEN, VIEWER_TOKEN)]
    #[case::raider(raider(), VIEWER_TOKEN, MESSAGE_TOKEN)]
    fn single_kind_resolves_only_declared_variables(
        #[case] feeding: SampleTrigger,
        #[case] declared: &str,
        #[case] undeclared: &str,
    ) {
        let context = sample_context(&[feeding]);

        assert_eq!(
            (
                resolves(&context, declared),
                rendered(&context, declared, undeclared).1
            ),
            (true, undeclared.to_owned())
        );
    }

    #[rstest]
    #[case::nothing(Vec::new())]
    #[case::disagreeing_kinds(vec![chatter(), raider()])]
    fn neutral_when_fed_by(#[case] feeding: Vec<SampleTrigger>) {
        assert_eq!(sample_context(&feeding), SampleContext::neutral());
    }

    #[test]
    fn neutral_resolves_every_canonical_name() {
        let neutral = SampleContext::neutral();

        for canonical in CanonicalVariable::all() {
            let token = format!("%{}%", canonical.name());

            assert!(resolves(&neutral, &token), "{token}");
        }
    }

    #[test]
    fn repeated_kind_samples_that_kind() {
        assert_eq!(
            sample_context(&[chatter(), chatter(), chatter()]),
            sample_context(&[chatter()])
        );
    }

    #[test]
    fn unknown_kind_counts_as_distinct() {
        assert_eq!(
            sample_context(&[chatter(), unshipped()]),
            SampleContext::neutral()
        );
    }

    #[test]
    fn unknown_kind_resolves_no_canonical_layer() {
        assert!(!resolves(&sample_context(&[unshipped()]), MESSAGE_TOKEN));
    }

    #[test]
    fn timestamp_is_unix_epoch() {
        assert_eq!(
            rendered(&sample_context(&[stamped()]), STAMP_TOKEN, STAMP_TOKEN).0,
            UNIX_EPOCH_TEXT
        );
    }
}

fn from_explicit(sample: &OverlayConfig) -> OverlayConfig {
    sample_content_from(
        &AlertOverlayKind,
        &stored("stored headline", "stored subline"),
        sample,
        &sample_context(&[chatter()]),
    )
}

mod explicit_sample {
    use super::*;

    #[test]
    fn expands_explicit_wording() {
        let sample = OverlayConfig::from([(
            HEADLINE.to_owned(),
            Variant::String(MESSAGE_TOKEN.to_owned()),
        )]);
        let expected = sample_content(
            &AlertOverlayKind,
            &stored(MESSAGE_TOKEN, ""),
            &sample_context(&[chatter()]),
        )
        .remove(HEADLINE);

        assert_eq!(from_explicit(&sample).remove(HEADLINE), expected);
    }

    #[test]
    fn blank_field_stays_blank() {
        let sample = OverlayConfig::from([(
            HEADLINE.to_owned(),
            Variant::String("panel headline".to_owned()),
        )]);

        assert_eq!(
            from_explicit(&sample).get(SUBLINE),
            Some(&Variant::String(String::new()))
        );
    }

    #[test]
    fn omits_speech() {
        let sample = OverlayConfig::from([(
            SPEECH.to_owned(),
            Variant::String("read me aloud".to_owned()),
        )]);

        assert!(!from_explicit(&sample).contains_key(SPEECH));
    }
}
