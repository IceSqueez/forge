use std::sync::Arc;

use async_trait::async_trait;
use forge_registry::{
    ConfigProblem, ConfigReason, ConfigSpec, Interpolation, RunContext, StepCatalogEntry,
    StepTimer, SubActionCategory, SubActionIo, SubActionRunner, TextEditor, TextField, TypedField,
};
use forge_types::{ArgStack, SubActionConfig, SubActionTelemetry};

use super::fields::{WEBHOOK, optional_text, present};
use super::step_failure;
use super::{message_id_scope_io, message_id_stack};
use crate::embed::DiscordEmbed;
use crate::sink::DiscordSink;
use crate::vocabulary::{config_keys, sub_action_ids};

const TITLE: TextField = optional_text(
    config_keys::EMBED_TITLE,
    "Title",
    TextEditor::Line {
        placeholder: "Stream is live",
    },
);

const DESCRIPTION: TextField = optional_text(
    config_keys::EMBED_DESCRIPTION,
    "Description",
    TextEditor::Area,
);

const CONFIG: ConfigSpec = ConfigSpec::new(&[&WEBHOOK, &TITLE, &DESCRIPTION]);

fn no_content() -> ConfigProblem {
    ConfigProblem::whole(ConfigReason::any_of([
        config_keys::EMBED_TITLE,
        config_keys::EMBED_DESCRIPTION,
    ]))
}

struct EmbedPost {
    webhook: String,
    embed: DiscordEmbed,
}

fn read_config(config: &SubActionConfig, args: &ArgStack) -> Result<EmbedPost, ConfigProblem> {
    let webhook = WEBHOOK.read(config, args)?;
    let title = present(TITLE.read(config, args)?);
    let description = present(DESCRIPTION.read(config, args)?);
    if title.is_none() && description.is_none() {
        return Err(no_content());
    }
    Ok(EmbedPost {
        webhook,
        embed: DiscordEmbed {
            title,
            description,
            ..Default::default()
        },
    })
}

pub(crate) struct PostEmbedRunner {
    sink: Arc<dyn DiscordSink>,
}

impl PostEmbedRunner {
    pub(crate) fn new(sink: Arc<dyn DiscordSink>) -> Self {
        Self { sink }
    }
}

impl StepCatalogEntry for PostEmbedRunner {
    fn category(&self) -> SubActionCategory {
        SubActionCategory::Integration
    }
    fn label(&self) -> &str {
        "Post Embed"
    }
    fn summary(&self) -> &str {
        "Posts a rich embed message to a Discord webhook."
    }
    fn search_text(&self) -> &str {
        "discord webhook post embed rich card"
    }
    fn icon_name(&self) -> &str {
        "layout-cards"
    }
}

#[async_trait]
impl SubActionRunner for PostEmbedRunner {
    fn id(&self) -> &str {
        sub_action_ids::WEBHOOK_SEND_EMBED
    }

    fn config_spec(&self) -> Option<ConfigSpec> {
        Some(CONFIG)
    }

    fn check_config(
        &self,
        config: &SubActionConfig,
        interpolation: Interpolation<'_>,
    ) -> Result<(), ConfigProblem> {
        let title = TITLE.peek(config, interpolation)?;
        let description = DESCRIPTION.peek(config, interpolation)?;
        if title.is_some_and(|text| present(text).is_none())
            && description.is_some_and(|text| present(text).is_none())
        {
            return Err(no_content());
        }
        Ok(())
    }

    fn scope_io(&self) -> SubActionIo {
        message_id_scope_io()
    }

    async fn execute(
        &self,
        config: &SubActionConfig,
        ctx: &RunContext<'_>,
    ) -> (SubActionTelemetry, Option<ArgStack>) {
        let timer = StepTimer::start(ctx, self.id());
        let post = match read_config(config, ctx.arg_stack) {
            Ok(post) => post,
            Err(problem) => return (timer.invalid_config(&problem), None),
        };
        if let Err(error) = post.embed.validate() {
            return (timer.finish(step_failure::failed(&error)), None);
        }
        let posted = self.sink.post_embed(&post.webhook, post.embed).await;
        let produced = message_id_stack(ctx.arg_stack, &posted);
        (timer.finish(step_failure::outcome(&posted)), produced)
    }
}

#[cfg(test)]
mod tests {
    use forge_types::Variant;

    use super::*;

    fn config(entries: &[(&str, &str)]) -> SubActionConfig {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), Variant::String((*value).to_owned())))
            .collect()
    }

    fn read(title: &str, description: &str, args: &ArgStack) -> Result<EmbedPost, ConfigProblem> {
        let config = config(&[
            (config_keys::WEBHOOK_NAME, "alerts"),
            (config_keys::EMBED_TITLE, title),
            (config_keys::EMBED_DESCRIPTION, description),
        ]);
        read_config(&config, args)
    }

    mod read_config {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::empty("", "")]
        #[case::whitespace("   ", "\t")]
        fn refuses_blank_title_with_blank_description(
            #[case] title: &str,
            #[case] description: &str,
        ) {
            let refused = read(title, description, &ArgStack::new()).err().unwrap();

            assert!(matches!(refused.reason, ConfigReason::AnyOfRequired(_)));
        }

        #[rstest]
        #[case::title_only("Hydrate", "")]
        #[case::description_only("", "Drink water")]
        fn accepts_one_present_part(#[case] title: &str, #[case] description: &str) {
            assert!(read(title, description, &ArgStack::new()).is_ok());
        }

        #[test]
        fn interpolates_title_with_description() {
            let args = ArgStack::new().set("who".to_owned(), Variant::String("alice".to_owned()));

            let post = read("for %who%", "hi %who%", &args).unwrap();

            assert_eq!(
                post.embed,
                DiscordEmbed {
                    title: Some("for alice".to_owned()),
                    description: Some("hi alice".to_owned()),
                    ..Default::default()
                }
            );
        }
    }
}
