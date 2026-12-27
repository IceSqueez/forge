use std::process::Stdio;
use std::time::Duration;

use forge_emulator::fakes::console::{
    DonatelloCommand, DonatelloConsole, MonobankCommand, MonobankConsole, parse_donatello_command,
    parse_jar, parse_monobank_command,
};
use forge_emulator::fakes::donatello::{DonatesFault, FakeDonatello, FakeDonatelloConfig};
use forge_emulator::fakes::monobank::{FakeJar, FakeMonobank, FakeMonobankConfig};
use forge_emulator::vocabulary::{FAKE_DONATELLO_TOKEN, FAKE_MONOBANK_TOKEN};
use rstest::rstest;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command};

const WAIT: Duration = Duration::from_secs(30);
const JAR: &str = "jar-main";

fn donate(donor: &str, amount: &str, message: Option<&str>) -> DonatelloCommand {
    DonatelloCommand::Donate {
        donor: donor.to_owned(),
        amount: amount.to_owned(),
        message: message.map(str::to_owned),
    }
}

async fn donations(base_url: &str) -> Value {
    reqwest::Client::new()
        .get(format!("{base_url}/donates?page=0&size=20"))
        .header("X-Token", FAKE_DONATELLO_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn jar_statement(base_url: &str, jar: &str) -> Value {
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    reqwest::Client::new()
        .get(format!(
            "{base_url}/personal/statement/{jar}/{}/{}",
            now - 3600,
            now + 60
        ))
        .header("X-Token", FAKE_MONOBANK_TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

fn fail(fault: DonatesFault) -> Option<DonatelloCommand> {
    Some(DonatelloCommand::Fail(fault))
}

fn top_up(amount_minor: i64, sender: &str, comment: Option<&str>) -> MonobankCommand {
    MonobankCommand::TopUp {
        jar: JAR.to_owned(),
        amount_minor,
        sender: sender.to_owned(),
        comment: comment.map(str::to_owned),
    }
}

mod donatello {
    use super::*;

    #[rstest]
    #[case::empty("", None)]
    #[case::blank("   ", None)]
    #[case::donate_without_message("donate Alice 50", Some(donate("Alice", "50", None)))]
    #[case::donate_with_message(
        "  donate Bob 12.5 keep it up  ",
        Some(donate("Bob", "12.5", Some("keep it up")))
    )]
    #[case::rate_limit("fail 429", fail(DonatesFault::TooManyRequests { retry_after_secs: None }))]
    #[case::rate_limit_with_retry_after(
        "fail 429 30",
        fail(DonatesFault::TooManyRequests { retry_after_secs: Some(30) })
    )]
    #[case::server_error(
        "fail 503",
        fail(DonatesFault::ServerError {
            status: reqwest::StatusCode::SERVICE_UNAVAILABLE.as_u16(),
        })
    )]
    #[case::malformed("fail malformed", fail(DonatesFault::MalformedJson))]
    #[case::profile_incomplete(
        "profile incomplete",
        Some(DonatelloCommand::Profile { complete: false })
    )]
    #[case::profile_complete("profile complete", Some(DonatelloCommand::Profile { complete: true }))]
    fn parses(#[case] line: &str, #[case] expected: Option<DonatelloCommand>) {
        assert_eq!(parse_donatello_command(line), Ok(expected));
    }

    #[rstest]
    #[case::donate_without_amount("donate Alice")]
    #[case::donate_word_amount("donate Alice fifty")]
    #[case::donate_zero("donate Alice 0")]
    #[case::donate_negative("donate Alice -5")]
    #[case::donate_nan("donate Alice NaN")]
    #[case::fail_success_status("fail 200")]
    #[case::fail_out_of_range_status("fail 600")]
    #[case::fail_unknown_fault("fail teapot")]
    #[case::fail_retry_after_on_server_error("fail 503 30")]
    #[case::fail_word_retry_after("fail 429 soon")]
    #[case::profile_unknown_state("profile maybe")]
    #[case::unknown_verb("tip Alice 50")]
    fn refuses(#[case] line: &str) {
        assert!(parse_donatello_command(line).is_err());
    }

    #[tokio::test]
    async fn mints_fresh_id_per_donation() {
        let fake = FakeDonatello::start(FakeDonatelloConfig::default())
            .await
            .unwrap();
        let mut console = DonatelloConsole::new(&fake);

        console.apply(donate("Alice", "50", None)).unwrap();
        console.apply(donate("Alice", "50", None)).unwrap();

        let page = donations(fake.base_url()).await;
        let ids: Vec<&str> = page["content"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["pubId"].as_str().unwrap())
            .collect();
        assert!(ids.len() == 2 && ids[0] != ids[1], "{page}");
        fake.shutdown().await;
    }

    #[tokio::test]
    async fn serves_typed_message() {
        let fake = FakeDonatello::start(FakeDonatelloConfig::default())
            .await
            .unwrap();
        let mut console = DonatelloConsole::new(&fake);

        console
            .apply(donate("Alice", "50", Some("hello there")))
            .unwrap();

        let page = donations(fake.base_url()).await;
        assert_eq!(
            (
                &page["content"][0]["clientName"],
                &page["content"][0]["message"]
            ),
            (&Value::from("Alice"), &Value::from("hello there")),
            "{page}"
        );
        fake.shutdown().await;
    }
}

mod monobank {
    use super::*;

    async fn serving_fake() -> (FakeMonobank, Vec<FakeJar>) {
        let jars = vec![FakeJar::new(JAR, "Stream jar")];
        let fake = FakeMonobank::start(FakeMonobankConfig {
            jars: jars.clone(),
            ..FakeMonobankConfig::default()
        })
        .await
        .unwrap();
        (fake, jars)
    }

    #[rstest]
    #[case::empty("", None)]
    #[case::without_comment("top-up jar-main 5000 Olena", Some(top_up(5000, "Olena", None)))]
    #[case::with_comment(
        "top-up jar-main 1 Taras for the stream",
        Some(top_up(1, "Taras", Some("for the stream")))
    )]
    fn parses_top_up(#[case] line: &str, #[case] expected: Option<MonobankCommand>) {
        assert_eq!(parse_monobank_command(line), Ok(expected));
    }

    #[rstest]
    #[case::zero_amount("top-up jar-main 0 Olena")]
    #[case::negative_amount("top-up jar-main -100 Olena")]
    #[case::fractional_amount("top-up jar-main 12.5 Olena")]
    #[case::missing_sender("top-up jar-main 5000")]
    #[case::unknown_verb("donate jar-main 5000 Olena")]
    fn refuses_top_up(#[case] line: &str) {
        assert!(parse_monobank_command(line).is_err());
    }

    #[tokio::test]
    async fn lands_top_up_in_served_jar() {
        let (fake, jars) = serving_fake().await;
        let mut console = MonobankConsole::new(&fake, &jars);

        console
            .apply(top_up(5000, "Olena", Some("for the stream")))
            .unwrap();

        let items = jar_statement(fake.base_url(), JAR).await;
        let items = items.as_array().unwrap();
        assert_eq!(
            items
                .iter()
                .map(|item| (&item["amount"], &item["comment"]))
                .collect::<Vec<_>>(),
            [(&Value::from(5000), &Value::from("for the stream"))]
        );
        fake.shutdown().await;
    }

    #[tokio::test]
    async fn refuses_unserved_jar() {
        let (fake, jars) = serving_fake().await;
        let mut console = MonobankConsole::new(&fake, &jars);

        let refused = console.apply(MonobankCommand::TopUp {
            jar: "jar-unknown".to_owned(),
            amount_minor: 100,
            sender: "Olena".to_owned(),
            comment: None,
        });

        assert!(refused.is_err());
        fake.shutdown().await;
    }
}

mod jar_spec {
    use super::*;

    #[rstest]
    #[case::titled("jar-main=Stream jar", "Stream jar")]
    #[case::untitled("jar-main", "jar-main")]
    #[case::empty_title("jar-main=", "jar-main")]
    fn parses_title(#[case] spec: &str, #[case] title: &str) {
        let jar = parse_jar(spec).unwrap();

        assert_eq!((jar.id.as_str(), jar.title.as_str()), (JAR, title));
    }

    #[test]
    fn rejects_empty_id() {
        assert!(parse_jar("=Stream jar").is_err());
    }
}

struct Running {
    child: Child,
    lines: Lines<BufReader<ChildStdout>>,
}

impl Running {
    async fn start(args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_forge-emulator"))
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { child, lines }
    }

    async fn line(&mut self) -> String {
        tokio::time::timeout(WAIT, self.lines.next_line())
            .await
            .expect("the fake printed nothing")
            .unwrap()
            .expect("the fake closed its output")
    }

    async fn send(&mut self, command: &str) -> String {
        let stdin = self.child.stdin.as_mut().unwrap();
        stdin
            .write_all(format!("{command}\n").as_bytes())
            .await
            .unwrap();
        stdin.flush().await.unwrap();
        self.line().await
    }

    fn value_of(line: &str, variable: &str) -> String {
        line.strip_prefix(&format!("{variable}="))
            .unwrap_or_else(|| panic!("expected {variable}=..., got {line}"))
            .to_owned()
    }
}

mod donatello_mode {
    use super::*;

    #[tokio::test]
    async fn prints_token() {
        let mut fake = Running::start(&["fake-donatello"]).await;
        fake.line().await;

        let token = Running::value_of(&fake.line().await, "DONATELLO_TOKEN");

        assert_eq!(token, FAKE_DONATELLO_TOKEN);
    }

    #[tokio::test]
    async fn serves_stdin_donations() {
        let mut fake = Running::start(&["fake-donatello"]).await;
        let base_url = Running::value_of(
            &fake.line().await,
            forge_donatello::endpoint_surfaces::DONATELLO_API.env_var(),
        );
        fake.line().await;

        let ack = fake.send("donate Alice 50 hello there").await;

        let page = donations(&base_url).await;
        assert!(
            ack.starts_with("ok ") && page["content"][0]["clientName"] == "Alice",
            "{ack} {page}"
        );
    }
}

mod monobank_mode {
    use super::*;

    const ARGS: [&str; 3] = ["fake-monobank", "--jar", "jar-main=Stream jar"];

    #[tokio::test]
    async fn prints_token_with_jar() {
        let mut fake = Running::start(&ARGS).await;
        fake.line().await;

        let token = Running::value_of(&fake.line().await, "MONOBANK_TOKEN");
        let jar = Running::value_of(&fake.line().await, "MONOBANK_JAR");

        assert_eq!((token.as_str(), jar.as_str()), (FAKE_MONOBANK_TOKEN, JAR));
    }

    #[tokio::test]
    async fn serves_stdin_top_ups() {
        let mut fake = Running::start(&ARGS).await;
        let base_url = Running::value_of(
            &fake.line().await,
            forge_monobank::endpoint_surfaces::MONOBANK_API.env_var(),
        );
        fake.line().await;
        fake.line().await;

        let ack = fake.send("top-up jar-main 5000 Olena").await;

        let items = jar_statement(&base_url, JAR).await;
        assert!(
            ack.starts_with("ok ") && items[0]["amount"] == 5000,
            "{ack} {items}"
        );
    }
}
