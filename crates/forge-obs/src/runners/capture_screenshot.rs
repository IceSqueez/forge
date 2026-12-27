use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigSpec, Interpolation, PickedTextField, RunContext, StepCatalogEntry,
    StepTimer, SubActionCategory, SubActionRunner, TextPicker, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use super::{path_field, step_failure};
use crate::ObsSink;
use crate::runners::fields::SOURCE;
use crate::vocabulary::{config_keys, sub_action_ids};

const PATH: PickedTextField = PickedTextField {
    key: config_keys::PATH,
    label: "Save To",
    picker: TextPicker::File,
    default: "",
    required: true,
};

const CONFIG: ConfigSpec = ConfigSpec::new(&[&SOURCE, &PATH]);

fn read_config(
    config: &SubActionConfig,
    args: &ArgStack,
) -> Result<(String, String), ConfigProblem> {
    Ok((
        SOURCE.read(config, args)?,
        path_field::read_path(&PATH, config, args)?,
    ))
}

pub(crate) struct CaptureScreenshotRunner {
    sink: Arc<dyn ObsSink>,
}

impl CaptureScreenshotRunner {
    pub(crate) fn new(sink: Arc<dyn ObsSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for CaptureScreenshotRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Save Source Screenshot"
    }
    fn summary(&self) -> &str {
        "Saves a screenshot of an OBS source to a file, format from the file extension."
    }
    fn search_text(&self) -> &str {
        "obs screenshot capture save source image png jpg file"
    }
    fn icon_name(&self) -> &str {
        "camera"
    }
}

#[async_trait]
impl SubActionRunner for CaptureScreenshotRunner {
    fn id(&self) -> &str {
        sub_action_ids::CAPTURE_SCREENSHOT
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        _interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        path_field::check_template(&PATH, config)
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let (source, path) = match read_config(config, ctx.arg_stack) {
            Ok(values) => values,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        let format = Path::new(&path)
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_lowercase)
            .unwrap_or_else(|| "png".to_owned());
        let outcome = step_failure::outcome(
            &self
                .sink
                .save_source_screenshot(&source, &path, &format)
                .await,
        );
        (timer.finish(outcome), None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runners::test_support::{RecordingSink, make_ctx};
    use forge_types::Variant;
    use rstest::rstest;
    use std::collections::BTreeMap;

    async fn recorded_call(source: &str, path: &str) -> String {
        let sink = RecordingSink::new();
        let runner = CaptureScreenshotRunner::new(Arc::clone(&sink) as Arc<dyn ObsSink>);
        let stack = ArgStack::new();
        let config = BTreeMap::from([
            ("source".to_owned(), Variant::String(source.to_owned())),
            ("path".to_owned(), Variant::String(path.to_owned())),
        ]);
        runner.execute(&config, &make_ctx(&stack)).await;
        sink.calls().first().cloned().unwrap_or_default()
    }

    #[rstest]
    #[case::png("/tmp/shot.png", "png")]
    #[case::jpg("/tmp/shot.jpg", "jpg")]
    #[case::uppercase_jpeg("/tmp/shot.JPEG", "jpeg")]
    #[case::dotted_name("/tmp/my.shot.bmp", "bmp")]
    #[case::no_extension("/tmp/shot", "png")]
    #[case::dotfile("/tmp/.png", "png")]
    #[tokio::test]
    async fn derives_format_from_path_extension(#[case] path: &str, #[case] format: &str) {
        assert_eq!(
            recorded_call("Cam", path).await,
            format!("save_source_screenshot(Cam,{path},{format})"),
        );
    }

    #[tokio::test]
    async fn derives_format_after_interpolation() {
        let sink = RecordingSink::new();
        let runner = CaptureScreenshotRunner::new(Arc::clone(&sink) as Arc<dyn ObsSink>);
        let stack = ArgStack::new()
            .set("cam".to_owned(), Variant::String("Webcam".to_owned()))
            .set("ext".to_owned(), Variant::String("jpg".to_owned()));
        let config = BTreeMap::from([
            ("source".to_owned(), Variant::String("%cam%".to_owned())),
            (
                "path".to_owned(),
                Variant::String("/tmp/shot.%ext%".to_owned()),
            ),
        ]);

        runner.execute(&config, &make_ctx(&stack)).await;

        assert_eq!(
            sink.calls(),
            vec!["save_source_screenshot(Webcam,/tmp/shot.jpg,jpg)".to_owned()],
        );
    }
}
