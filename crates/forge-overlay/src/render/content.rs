use forge_types::{ArgStack, Variant};

use crate::catalog::descriptor::{OverlayConfig, OverlayKindDescriptor};
use crate::config::{SPEECH, effective_overlay_config};

pub fn delivered_content(
    descriptor: &dyn OverlayKindDescriptor,
    supplied: &OverlayConfig,
    args: &ArgStack,
) -> OverlayConfig {
    let implied = descriptor.implied_content(args);

    descriptor
        .config_fields()
        .iter()
        .filter(|sectioned| sectioned.delivered)
        .map(|sectioned| {
            let key = sectioned.field.key();
            let value = supplied.get(key).map_or_else(
                || Variant::String(String::new()),
                |value| expanded(value, args),
            );
            let delivered = match implied.get(key) {
                Some(implied) if is_blank(&value) => implied.clone(),
                _ => value,
            };
            (key.to_owned(), delivered)
        })
        .collect()
}

pub(crate) fn stored_opening_content(
    descriptor: &dyn OverlayKindDescriptor,
    stored: &OverlayConfig,
) -> OverlayConfig {
    let mut content = delivered_content(
        descriptor,
        &effective_overlay_config(descriptor, stored),
        &ArgStack::new(),
    );
    content.remove(SPEECH);
    content
}

pub(crate) fn panel_changed_any(
    descriptor: &dyn OverlayKindDescriptor,
    before: &OverlayConfig,
    after: &OverlayConfig,
    keys: &[&str],
) -> bool {
    let before = effective_overlay_config(descriptor, before);
    let after = effective_overlay_config(descriptor, after);
    keys.iter().any(|key| before.get(*key) != after.get(*key))
}

fn is_blank(value: &Variant) -> bool {
    matches!(value, Variant::String(text) if text.is_empty())
}

fn expanded(value: &Variant, args: &ArgStack) -> Variant {
    match value {
        Variant::String(template) => Variant::String(args.interpolate(template)),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config;
    use crate::kinds::alert::AlertOverlayKind;
    use crate::kinds::chat::ChatOverlayKind;
    use rstest::rstest;

    fn args(pairs: &[(&str, &str)]) -> ArgStack {
        pairs.iter().fold(ArgStack::new(), |stack, (name, value)| {
            stack.set((*name).to_owned(), Variant::String((*value).to_owned()))
        })
    }

    fn one(key: &str, value: &str) -> OverlayConfig {
        OverlayConfig::from([(key.to_owned(), Variant::String(value.to_owned()))])
    }

    fn text_at(content: &OverlayConfig, key: &str) -> String {
        content
            .get(key)
            .and_then(Variant::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    fn string(value: &str) -> Variant {
        Variant::String(value.to_owned())
    }

    mod delivered {
        use super::*;

        #[rstest]
        #[case::filled(one(config::HEADLINE, "Nova raided!"), "Nova raided!")]
        #[case::left_blank(one(config::HEADLINE, ""), "")]
        #[case::absent(OverlayConfig::new(), "")]
        fn step_field_delivers_supplied_value(
            #[case] supplied: OverlayConfig,
            #[case] expected: &str,
        ) {
            let content = delivered_content(&AlertOverlayKind, &supplied, &ArgStack::new());

            assert_eq!(content.get(config::HEADLINE), Some(&string(expected)));
        }

        #[rstest]
        #[case::text_color(config::TEXT_COLOR, string("red"))]
        #[case::duration(config::DURATION, Variant::Int(99))]
        #[case::icon(config::ICON, string("heart"))]
        #[case::image(config::IMAGE, string("cover"))]
        #[case::undeclared("vendor.future_key", Variant::Bool(true))]
        fn drops_key_kind_does_not_take_per_show(#[case] key: &str, #[case] value: Variant) {
            let supplied = OverlayConfig::from([(key.to_owned(), value)]);

            let content = delivered_content(&AlertOverlayKind, &supplied, &ArgStack::new());

            assert!(!content.contains_key(key));
        }

        #[test]
        fn keeps_per_show_key_beside_dropped_ones() {
            let mut supplied = one(config::TEXT_COLOR, "red");
            supplied.insert(config::HEADLINE.to_owned(), string("kept"));

            let content = delivered_content(&AlertOverlayKind, &supplied, &ArgStack::new());

            assert_eq!(text_at(&content, config::HEADLINE), "kept");
        }

        #[test]
        fn expands_tokens_from_run_arguments() {
            let content = delivered_content(
                &AlertOverlayKind,
                &one(config::HEADLINE, "%user% subscribed at %tier%"),
                &args(&[("user", "Nova"), ("tier", "1000")]),
            );

            assert_eq!(
                text_at(&content, config::HEADLINE),
                "Nova subscribed at 1000"
            );
        }

        #[test]
        fn omits_platform_for_non_chat_kind() {
            let content = delivered_content(
                &AlertOverlayKind,
                &OverlayConfig::new(),
                &args(&[("user_platform", "kick")]),
            );

            assert!(!content.contains_key(config::PLATFORM));
        }
    }

    mod chat_platform {
        use super::*;

        #[rstest]
        #[case::known_sender(Some("kick"), None, "kick")]
        #[case::unsupported_platform(Some("donatello"), None, "")]
        #[case::empty_platform_argument(Some(""), None, "")]
        #[case::no_platform_argument(None, None, "")]
        #[case::explicit_step_value(Some("kick"), Some("youtube"), "youtube")]
        #[case::step_token(Some("kick"), Some("%user_platform%"), "kick")]
        fn follows_sender_unless_step_sets_it(
            #[case] sender: Option<&str>,
            #[case] supplied: Option<&str>,
            #[case] expected: &str,
        ) {
            let supplied = supplied.map_or_else(OverlayConfig::new, |v| one(config::PLATFORM, v));
            let run_args = sender.map_or_else(ArgStack::new, |s| args(&[("user_platform", s)]));

            let content = delivered_content(&ChatOverlayKind, &supplied, &run_args);

            assert_eq!(content.get(config::PLATFORM), Some(&string(expected)));
        }
    }

    mod chat_row {
        use super::*;

        #[rstest]
        #[case::message_id(config::MESSAGE_ID, "m-9")]
        #[case::user_id(config::USER_ID, "UC9")]
        fn carries_removal_id(#[case] key: &str, #[case] expected: &str) {
            let content = delivered_content(
                &ChatOverlayKind,
                &OverlayConfig::new(),
                &args(&[("message_id", "m-9"), ("user_id", "UC9")]),
            );

            assert_eq!(text_at(&content, key), expected);
        }

        #[rstest]
        #[case::message_id(config::MESSAGE_ID)]
        #[case::user_id(config::USER_ID)]
        fn carries_empty_id_when_event_lacks_it(#[case] key: &str) {
            let content =
                delivered_content(&ChatOverlayKind, &OverlayConfig::new(), &ArgStack::new());

            assert_eq!(content.get(key), Some(&string("")));
        }
    }
}
