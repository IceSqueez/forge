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
