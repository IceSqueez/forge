use forge_components::{ForgePalette, tr};
use forge_host::integration_catalog::declaration_of;
use forge_platform_core::IntegrationDeclaration;
use forge_registry::{SubActionCategory, SubActionRegistry, SubActionRunner};
use gpui::Rgba;

use crate::integration_presence::integration_catalog::{catalog_text, tint_color};

struct CategoryLook {
    slug: &'static str,
    label: fn() -> String,
    color: fn(&ForgePalette) -> Rgba,
}

fn category_look(cat: SubActionCategory) -> CategoryLook {
    match cat {
        SubActionCategory::Chat => CategoryLook {
            slug: "chat",
            label: || tr!("sub_cat_chat"),
            color: |palette| palette.theme_brand,
        },
        SubActionCategory::Moderation => CategoryLook {
            slug: "moderation",
            label: || tr!("sub_cat_moderation"),
            color: |palette| palette.danger,
        },
        SubActionCategory::ChannelPoints => CategoryLook {
            slug: "channel-points",
            label: || tr!("sub_cat_channel_points"),
            color: |palette| palette.accent_pink_light,
        },
        SubActionCategory::PollsPredictions => CategoryLook {
            slug: "polls",
            label: || tr!("sub_cat_polls_predictions"),
            color: |palette| palette.warning,
        },
        SubActionCategory::Globals => CategoryLook {
            slug: "globals",
            label: || tr!("sub_cat_globals"),
            color: |palette| palette.warning,
        },
        SubActionCategory::Logic => CategoryLook {
            slug: "logic",
            label: || tr!("sub_cat_logic"),
            color: |palette| palette.text_muted,
        },
        SubActionCategory::Delay => CategoryLook {
            slug: "delay",
            label: || tr!("sub_cat_delay"),
            color: |palette| palette.text_muted,
        },
        SubActionCategory::Scripts => CategoryLook {
            slug: "scripts",
            label: || tr!("sub_cat_scripts"),
            color: |palette| palette.warning,
        },
        SubActionCategory::Files => CategoryLook {
            slug: "files",
            label: || tr!("sub_cat_files"),
            color: |palette| palette.danger,
        },
        SubActionCategory::Audio => CategoryLook {
            slug: "audio",
            label: || tr!("sub_cat_audio"),
            color: |palette| palette.success,
        },
        SubActionCategory::Tts => CategoryLook {
            slug: "tts",
            label: || tr!("sub_cat_tts"),
            color: |palette| palette.success,
        },
        SubActionCategory::Http => CategoryLook {
            slug: "http",
            label: || tr!("sub_cat_http"),
            color: |palette| palette.info,
        },
        SubActionCategory::Server => CategoryLook {
            slug: "server",
            label: || tr!("sub_cat_server"),
            color: |palette| palette.info,
        },
        SubActionCategory::Overlay => CategoryLook {
            slug: "overlay",
            label: || tr!("sub_cat_overlay"),
            color: |palette| palette.info,
        },
        SubActionCategory::Util | SubActionCategory::Integration => CategoryLook {
            slug: "util",
            label: || tr!("sub_cat_util"),
            color: |palette| palette.text_muted,
        },
    }
}

pub(crate) struct StepGroup {
    category: SubActionCategory,
    owner: Option<IntegrationDeclaration>,
}

impl StepGroup {
    pub(crate) fn of(registry: &SubActionRegistry, runner: &dyn SubActionRunner) -> Self {
        let category = runner.category();
        let owner = (category == SubActionCategory::Integration)
            .then(|| registry.owning_integration(runner.id()))
            .flatten()
            .and_then(declaration_of);
        Self { category, owner }
    }

    pub(crate) fn is_files(&self) -> bool {
        self.category == SubActionCategory::Files
    }

    pub(crate) fn scope(&self) -> String {
        match &self.owner {
            Some(owner) => owner.id.to_string(),
            None => category_look(self.category).slug.to_owned(),
        }
    }

    pub(crate) fn label(&self) -> String {
        match &self.owner {
            Some(owner) => catalog_text(owner.catalog_group.label),
            None => (category_look(self.category).label)(),
        }
    }

    pub(crate) fn color(&self, palette: &ForgePalette) -> Rgba {
        match &self.owner {
            Some(owner) => tint_color(owner.catalog_group.step_tint, palette),
            None => (category_look(self.category).color)(palette),
        }
    }
}
