use forge_types::MessageCode;

use crate::catalog::descriptor::{
    DeliveryDisposition, OverlayConfig, OverlayKindDescriptor, SectionedField,
};
use crate::catalog::source_box::{ContentMargins, DesignSize};
use crate::config;
use crate::files::assets::PageAssets;
use crate::messages;
use crate::metrics;
use crate::metrics::ElementSizing;
use crate::motion::{self, MotionAxes, MotionProfile};
use crate::render::content::{panel_changed_any, stored_opening_content};
use crate::render::preview::{PreviewComposition, PreviewShape, compose};

pub const KIND_ID: &str = "overlay.goal";

pub(crate) const CONFIG_SCHEMA_VERSION: u32 = 5;

const DESIGN_WIDTH_PX: u32 = 640;
const DESIGN_HEIGHT_PX: u32 = 160;

const PANEL_CONTENT_KEYS: [&str; 3] = [config::LABEL, config::VALUE, config::TARGET];

pub struct GoalOverlayKind;

impl OverlayKindDescriptor for GoalOverlayKind {
    fn id(&self) -> &str {
        KIND_ID
    }

    fn label(&self) -> MessageCode {
        messages::GOAL_LABEL
    }

    fn summary(&self) -> MessageCode {
        messages::GOAL_SUMMARY
    }

    fn icon_name(&self) -> &str {
        "target-arrow"
    }

    fn delivery_disposition(&self) -> DeliveryDisposition {
        DeliveryDisposition::Replace
    }

    fn order_sensitive(&self) -> bool {
        false
    }

    fn opening_content(&self, stored: &OverlayConfig) -> Option<OverlayConfig> {
        Some(stored_opening_content(self, stored))
    }

    fn panel_replaces_content(&self, before: &OverlayConfig, after: &OverlayConfig) -> bool {
        panel_changed_any(self, before, after, &PANEL_CONTENT_KEYS)
    }

    fn config_schema_version(&self) -> u32 {
        CONFIG_SCHEMA_VERSION
    }

    fn motion(&self) -> MotionProfile {
        MotionProfile {
            axes: MotionAxes::ENTRANCE_AND_TEXT,
            entrance: motion::FADE,
            entrance_ms: motion::DEFAULT_ENTRANCE_MS,
            exit: motion::NO_MOTION,
            exit_ms: motion::DEFAULT_EXIT_MS,
            reveal_target_id: motion::STAGE_ID,
        }
    }

    fn default_design_size(&self) -> DesignSize {
        DesignSize {
            width: DESIGN_WIDTH_PX,
            height: DESIGN_HEIGHT_PX,
        }
    }

    fn default_margins(&self) -> ContentMargins {
        ContentMargins::NONE
    }

    fn look_defaults(&self) -> OverlayConfig {
        let mut defaults = config::shared_style_defaults(
            config::ACCENT_GREEN,
            config::FONT_INTER,
            metrics::GOAL_SIZING,
        );
        defaults.insert(config::LABEL.to_owned(), config::text(""));
        defaults.insert(config::VALUE.to_owned(), config::text("0"));
        defaults.insert(config::TARGET.to_owned(), config::text("100"));
        defaults
    }

    fn look_fields(&self) -> Vec<SectionedField> {
        let mut fields = vec![
            config::label_field(),
            config::value_field(),
            config::target_field(),
        ];
        fields.extend(config::shared_style_fields());
        fields
    }

    fn sizing(&self) -> Option<ElementSizing> {
        Some(metrics::GOAL_SIZING)
    }

    #[cfg(feature = "test-support")]
    fn style_declarations(&self) -> Vec<String> {
        metrics::GOAL.declarations()
    }

    fn page_assets(&self) -> PageAssets {
        PageAssets {
            markup: include_str!("../../assets/goal/index.html"),
            style: include_str!("../../assets/goal/overlay.css"),
            behavior: include_str!("../../assets/goal/overlay.js"),
        }
    }

    fn preview(&self, config: &OverlayConfig, _: forge_types::NamesLanguage) -> PreviewComposition {
        compose(PreviewShape::ProgressBar, self.sizing(), config)
    }
}
