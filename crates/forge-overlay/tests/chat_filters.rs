use crate::common::{CHAT_KIND, text, with_kind};

use forge_overlay::config::{
    AUTHOR, COMMAND_PREFIX, EVENT, HIDDEN_ACCOUNTS, HIDE_COMMANDS, MESSAGE,
};
use forge_overlay::{ChatRowFilter, OverlayConfig};
use forge_types::{ArgStack, Variant};
use rstest::rstest;

const LOGIN_ARG: &str = "user_login";
const MESSAGE_ARG: &str = "message_text";

fn commands(hide: Option<Variant>, prefix: Option<&str>) -> OverlayConfig {
    hide.map(|hide| (HIDE_COMMANDS.to_owned(), hide))
        .into_iter()
        .chain(prefix.map(|prefix| (COMMAND_PREFIX.to_owned(), text(prefix))))
        .collect()
}

fn accounts(listed: &str) -> OverlayConfig {
    OverlayConfig::from([(HIDDEN_ACCOUNTS.to_owned(), text(listed))])
}

fn shown(author: &str, message: &str) -> OverlayConfig {
    OverlayConfig::from([
        (AUTHOR.to_owned(), text(author)),
        (MESSAGE.to_owned(), text(message)),
    ])
}

fn run_args(login: &str, message: &str) -> ArgStack {
    ArgStack::new()
        .set(LOGIN_ARG.to_owned(), text(login))
        .set(MESSAGE_ARG.to_owned(), text(message))
}

fn withholds(stored: &OverlayConfig, delivered: &OverlayConfig, args: &ArgStack) -> bool {
    with_kind(CHAT_KIND, |descriptor| {
        descriptor.withholds(stored, delivered, args)
    })
}

fn on() -> Option<Variant> {
    Some(Variant::Bool(true))
}

fn event_row(event: &str, author: &str, message: &str) -> OverlayConfig {
    let mut delivered = shown(author, message);
    delivered.insert(EVENT.to_owned(), text(event));
    delivered
}

fn hidden_nightbot_and_commands() -> OverlayConfig {
    let mut stored = accounts("nightbot");
    stored.extend(commands(on(), Some("!")));
    stored
}

mod row_filter {
    use super::*;

    #[rstest]
    #[case::toggle_on(commands(on(), Some("!")), "!so ada")]
    #[case::leading_whitespace(commands(on(), Some("!")), "  \t!so ada")]
    #[case::padded_multi_char_prefix(commands(on(), Some(" ?! ")), "?!lurk")]
    fn hides_command(#[case] config: OverlayConfig, #[case] message: &str) {
        assert!(ChatRowFilter::from_config(&config).hides("viewer", message));
    }

    #[rstest]
    #[case::toggle_off(commands(Some(Variant::Bool(false)), Some("!")), "!so ada")]
    #[case::toggle_unset(commands(None, Some("!")), "!so ada")]
    #[case::toggle_text(commands(Some(text("true")), Some("!")), "!so ada")]
    #[case::prefix_mid_message(commands(on(), Some("!")), "hello !so")]
    #[case::empty_prefix(commands(on(), Some("")), "!so ada")]
    #[case::empty_prefix_plain(commands(on(), Some("")), "hello")]
    #[case::blank_prefix(commands(on(), Some("   ")), "   hello")]
    #[case::prefix_absent(commands(on(), None), "!so ada")]
    #[case::half_prefix(commands(on(), Some("?!")), "?lurk")]
    fn shows_message(#[case] config: OverlayConfig, #[case] message: &str) {
        assert!(!ChatRowFilter::from_config(&config).hides("viewer", message));
    }

    #[rstest]
    #[case::capitalized_entry("Nightbot", "nightbot")]
    #[case::capitalized_login("nightbot", "NightBot")]
    #[case::sigil_entry("@Nightbot", "nightbot")]
    #[case::sigil_login("nightbot", "@nightbot")]
    #[case::comma_list("nightbot,streamelements", "StreamElements")]
    #[case::space_list("nightbot streamelements", "streamelements")]
    #[case::mixed_list("nightbot, @StreamElements", "streamelements")]
    #[case::padded_list("  nightbot ,\t\nmoobot  ", "moobot")]
    #[case::padded_login("nightbot", "  nightbot  ")]
    fn hides_listed_account(#[case] listed: &str, #[case] login: &str) {
        assert!(ChatRowFilter::from_config(&accounts(listed)).hides(login, "hello"));
    }

    #[rstest]
    #[case::longer_login("nightbot", "nightbot2")]
    #[case::longer_entry("nightbot2", "nightbot")]
    #[case::spaced_entry("night bot", "nightbot")]
    #[case::other_login("nightbot", "viewer")]
    #[case::empty_list("", "nightbot")]
    fn shows_unlisted_account(#[case] listed: &str, #[case] login: &str) {
        assert!(!ChatRowFilter::from_config(&accounts(listed)).hides(login, "hello"));
    }

    #[rstest]
    fn never_hides_empty_login(
        #[values("", ",", " , ,", "@", "@, @ ,", "nightbot, ,@")] listed: &str,
        #[values("", "   ", "@")] login: &str,
    ) {
        assert!(!ChatRowFilter::from_config(&accounts(listed)).hides(login, "hello"));
    }

    #[test]
    fn hides_listed_account_when_command_toggle_off() {
        let mut config = commands(Some(Variant::Bool(false)), Some("!"));
        config.extend(accounts("nightbot"));

        assert!(ChatRowFilter::from_config(&config).hides("nightbot", "plain words"));
    }
}

mod withholds {
    use super::*;

    #[rstest]
    #[case::hidden_name_visible_sender(
        shown("nightbot", "hello"),
        run_args("viewer", "hello"),
        false
    )]
    #[case::visible_name_hidden_sender(
        shown("viewer", "hello"),
        run_args("nightbot", "hello"),
        true
    )]
    #[case::shown_command_plain_run(shown("viewer", "!so ada"), run_args("viewer", "hello"), false)]
    #[case::shown_plain_run_command(shown("viewer", "hello"), run_args("viewer", "!so ada"), true)]
    fn run_variables_override_shown_row(
        #[case] delivered: OverlayConfig,
        #[case] args: ArgStack,
        #[case] withheld: bool,
    ) {
        assert_eq!(
            withholds(&hidden_nightbot_and_commands(), &delivered, &args),
            withheld
        );
    }

    #[rstest]
    #[case::hidden_author(shown("Nightbot", "hello"), true)]
    #[case::command_message(shown("viewer", "!so ada"), true)]
    #[case::plain_row(shown("viewer", "hello"), false)]
    #[case::empty_row(OverlayConfig::new(), false)]
    fn uses_shown_row_without_run_variables(
        #[case] delivered: OverlayConfig,
        #[case] withheld: bool,
    ) {
        assert_eq!(
            withholds(
                &hidden_nightbot_and_commands(),
                &delivered,
                &ArgStack::new()
            ),
            withheld
        );
    }

    #[rstest]
    #[case::cheer_with_prefix(event_row("Cheer", "viewer", "!cheer100 go"), false)]
    #[case::raid_from_hidden(event_row("Raid", "nightbot", "hello"), true)]
    fn event_row_judged_by_account_only(#[case] delivered: OverlayConfig, #[case] withheld: bool) {
        assert_eq!(
            withholds(
                &hidden_nightbot_and_commands(),
                &delivered,
                &ArgStack::new()
            ),
            withheld
        );
    }

    #[rstest]
    #[case::blank_event(event_row("", "viewer", "!so ada"))]
    #[case::whitespace_event(event_row("  ", "viewer", "!so ada"))]
    #[case::no_event(shown("viewer", "!so ada"))]
    fn plain_row_hides_command(#[case] delivered: OverlayConfig) {
        assert!(withholds(
            &hidden_nightbot_and_commands(),
            &delivered,
            &ArgStack::new()
        ));
    }

    #[test]
    fn keeps_event_row_with_command_shaped_run_message() {
        let stored = commands(on(), Some("!"));

        assert!(!withholds(
            &stored,
            &event_row("Cheer", "viewer", "cheer"),
            &run_args("viewer", "!cheer100 go"),
        ));
    }

    #[test]
    fn uses_default_prefix_when_unset() {
        let stored = commands(on(), None);

        assert!(withholds(
            &stored,
            &shown("viewer", "!so ada"),
            &ArgStack::new()
        ));
    }
}
