use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigSpec, EncodedTextField, RunContext, StepCatalogEntry, StepTimer, SubActionCategory,
    SubActionRunner, TemplateEncoding, TextEditor, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionOutcome, SubActionTelemetry};

use crate::step_messages;
use forge_registry::UrlOpenPort;

const URL: EncodedTextField = EncodedTextField {
    key: "url",
    label: "URL",
    editor: TextEditor::Line {
        placeholder: "https://example.com",
    },
    default: "",
    required: false,
    encoding: TemplateEncoding::Url,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&URL]);

pub(crate) struct CoreUrlOpenRunner {
    opener: Arc<dyn UrlOpenPort>,
}

impl CoreUrlOpenRunner {
    pub(crate) fn new(opener: Arc<dyn UrlOpenPort>) -> Self {
        Self { opener }
    }
}

impl StepCatalogEntry for CoreUrlOpenRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Util
    }
    fn label(&self) -> &str {
        "Open URL"
    }
    fn summary(&self) -> &str {
        "Open a URL in the default browser"
    }
    fn search_text(&self) -> &str {
        "url open browser link web http https"
    }
    fn icon_name(&self) -> &str {
        "external-link"
    }
}

#[async_trait]
impl SubActionRunner for CoreUrlOpenRunner {
    fn id(&self) -> &str {
        "core.url.open"
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let url = match URL.read(config, ctx.arg_stack) {
            Ok(url) => url,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };

        let outcome = if is_browser_scheme(&url) {
            let opener = Arc::clone(&self.opener);
            match tokio::task::spawn_blocking(move || opener.open(url)).await {
                Ok(Ok(())) => SubActionOutcome::Success,
                Ok(Err(e)) => {
                    SubActionOutcome::Failed(step_messages::system_service_failed(e).into())
                }
                Err(e) => SubActionOutcome::Failed(step_messages::task_failed(e).into()),
            }
        } else {
            SubActionOutcome::Failed(step_messages::url_not_http().into())
        };

        (timer.finish(outcome), None)
    }
}

fn is_browser_scheme(url: &str) -> bool {
    match url.trim().split_once(':') {
        Some((scheme, _)) => matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https"),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os_ports::test_ports::{MockErr, NullPublisher, RecordingUrlOpenPort};
    use forge_types::EventId;
    use forge_types::Variant;
    use rstest::rstest;

    async fn run(
        opener: Arc<RecordingUrlOpenPort>,
        stack: ArgStack,
        url: &str,
    ) -> SubActionOutcome {
        let mut cfg = SubActionConfig::new();
        cfg.insert("url".to_owned(), Variant::String(url.to_owned()));
        let publisher = NullPublisher;
        let ctx = RunContext::leaf(&stack, 0, EventId::new(), &publisher);
        CoreUrlOpenRunner::new(opener)
            .execute(&cfg, &ctx)
            .await
            .0
            .outcome
    }

    fn link_stack(value: &str) -> ArgStack {
        ArgStack::new().set("link".to_owned(), Variant::String(value.to_owned()))
    }

    mod scheme {
        use super::*;

        #[rstest]
        #[case::http("http://example.com")]
        #[case::https_with_query("https://example.com/path?q=1")]
        #[case::uppercase("HTTP://example.com")]
        #[case::whitespace_padded("  https://example.com")]
        #[tokio::test]
        async fn browser_scheme_is_opened(#[case] url: &str) {
            let port = Arc::new(RecordingUrlOpenPort::new());
            let outcome = run(Arc::clone(&port), ArgStack::new(), url).await;
            assert!(matches!(outcome, SubActionOutcome::Success), "{outcome:?}");
            assert_eq!(port.call_count(), 1);
        }

        #[tokio::test]
        async fn accepted_url_is_forwarded_exactly() {
            let url = "https://example.com/path?q=1";
            let port = Arc::new(RecordingUrlOpenPort::new());
            run(Arc::clone(&port), ArgStack::new(), url).await;
            assert_eq!(port.opened(), vec![url.to_owned()]);
        }

        #[rstest]
        #[case::file("file:///etc/passwd")]
        #[case::javascript("javascript:alert(1)")]
        #[case::data("data:text/html;base64,PHNjcmlwdD4=")]
        #[case::schemeless("example.com")]
        #[case::ftp("ftp://host/resource")]
        #[case::uppercase_javascript("JAVASCRIPT:alert(1)")]
        #[case::padded_file("  file:///etc/passwd")]
        #[case::ftp_with_secret("ftp://host/r?access_token=QUERY-SECRET")]
        #[tokio::test]
        async fn non_browser_scheme_is_never_opened(#[case] url: &str) {
            let port = Arc::new(RecordingUrlOpenPort::new());
            let outcome = run(Arc::clone(&port), ArgStack::new(), url).await;
            assert!(
                matches!(outcome, SubActionOutcome::Failed(_)),
                "{outcome:?}"
            );
            assert_eq!(port.call_count(), 0);
        }

        #[rstest]
        #[case::file("file:///etc/passwd")]
        #[case::javascript("javascript:alert(1)")]
        #[case::data("data:text/html;base64,PHNjcmlwdD4=")]
        #[case::schemeless("example.com")]
        #[case::padded_file("  file:///etc/passwd")]
        #[case::ftp_with_secret("ftp://host/r?access_token=QUERY-SECRET")]
        #[tokio::test]
        async fn refusal_does_not_echo_url(#[case] url: &str) {
            let port = Arc::new(RecordingUrlOpenPort::new());
            let outcome = run(Arc::clone(&port), ArgStack::new(), url).await;
            let SubActionOutcome::Failed(msg) = outcome else {
                panic!("expected reject, got {outcome:?}");
            };
            assert!(!msg.code_or_text().contains(url.trim()), "{msg:?}");
        }

        #[tokio::test]
        async fn argument_is_substituted_before_check() {
            let port = Arc::new(RecordingUrlOpenPort::new());
            run(
                Arc::clone(&port),
                link_stack("https://example.com"),
                "%link%",
            )
            .await;
            assert_eq!(port.opened(), vec!["https://example.com".to_owned()]);
        }

        #[tokio::test]
        async fn substituted_dangerous_scheme_is_never_opened() {
            let port = Arc::new(RecordingUrlOpenPort::new());
            let outcome = run(
                Arc::clone(&port),
                link_stack("javascript:alert(1)"),
                "%link%",
            )
            .await;
            assert!(matches!(outcome, SubActionOutcome::Failed(_)));
            assert_eq!(port.call_count(), 0);
        }
    }

    #[tokio::test]
    async fn port_failure_fails_step() {
        let port = Arc::new(RecordingUrlOpenPort::failing(MockErr::Failed));
        let outcome = run(Arc::clone(&port), ArgStack::new(), "https://example.com").await;
        assert!(matches!(outcome, SubActionOutcome::Failed(_)));
    }

    mod url_values {
        use super::*;

        #[tokio::test]
        async fn chat_value_after_authority_is_percent_encoded() {
            let port = Arc::new(RecordingUrlOpenPort::new());
            let stack =
                ArgStack::new().set("msg".to_owned(), Variant::String("a&admin=1#x".to_owned()));

            run(Arc::clone(&port), stack, "https://h.example/s?q=%msg%").await;

            assert_eq!(
                port.opened(),
                vec!["https://h.example/s?q=a%26admin%3D1%23x".to_owned()]
            );
        }

        #[tokio::test]
        async fn refused_value_is_never_opened() {
            let port = Arc::new(RecordingUrlOpenPort::new());
            let stack =
                ArgStack::new().set("v".to_owned(), Variant::String("evil.example/?".to_owned()));

            run(Arc::clone(&port), stack, "https://%v%.x.example/").await;

            assert_eq!(port.call_count(), 0);
        }

        #[tokio::test]
        async fn refused_value_is_not_echoed() {
            let port = Arc::new(RecordingUrlOpenPort::new());
            let stack =
                ArgStack::new().set("v".to_owned(), Variant::String("evil.example/?".to_owned()));

            let outcome = run(Arc::clone(&port), stack, "https://%v%.x.example/").await;

            let SubActionOutcome::Failed(reason) = outcome else {
                panic!("not refused: {outcome:?}");
            };
            assert!(
                !format!("{reason:?}").contains("evil.example/?"),
                "{reason:?}"
            );
        }
    }
}
