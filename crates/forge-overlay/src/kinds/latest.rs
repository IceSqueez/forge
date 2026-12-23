use forge_types::LATEST_DONATION_SLOT;

use forge_types::{MessageCode, NamesLanguage};

use crate::catalog::descriptor::{
    ContentFeed, DeliveryDisposition, OverlayConfig, OverlayKindDescriptor, SectionedField,
};
use crate::catalog::latest::{SLOT_OPTIONS, latest_content, sample_latest_value};
use crate::catalog::source_box::{ContentMargins, DesignSize};
use crate::config;
use crate::files::assets::PageAssets;
use crate::messages;
use crate::metrics;
use crate::metrics::ElementSizing;
use crate::motion::{self, MotionAxes, MotionProfile};
use crate::render::preview::{PreviewComposition, PreviewShape, compose};

pub const KIND_ID: &str = "overlay.latest";

pub(crate) const CONFIG_SCHEMA_VERSION: u32 = 3;

const DESIGN_WIDTH_PX: u32 = 600;
const DESIGN_HEIGHT_PX: u32 = 96;

pub struct LatestOverlayKind;

impl OverlayKindDescriptor for LatestOverlayKind {
    fn id(&self) -> &str {
        KIND_ID
    }

    fn label(&self) -> MessageCode {
        messages::LATEST_LABEL
    }

    fn summary(&self) -> MessageCode {
        messages::LATEST_SUMMARY
    }

    fn icon_name(&self) -> &str {
        "history"
    }

    fn delivery_disposition(&self) -> DeliveryDisposition {
        DeliveryDisposition::Replace
    }

    fn order_sensitive(&self) -> bool {
        false
    }

    fn content_feed(&self) -> ContentFeed {
        ContentFeed::LatestSlot
    }

    fn config_schema_version(&self) -> u32 {
        CONFIG_SCHEMA_VERSION
    }

    fn motion(&self) -> MotionProfile {
        MotionProfile {
            axes: MotionAxes::ENTRANCE_AND_TEXT,
            entrance: motion::SLIDE_UP,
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
            config::ACCENT_PEACH,
            config::FONT_INTER,
            metrics::LATEST_SIZING,
        );
        defaults.extend([
            (config::SLOT.to_owned(), config::text(LATEST_DONATION_SLOT)),
            (config::PLATFORM.to_owned(), config::text("")),
            (config::LABEL.to_owned(), config::text("Last donation")),
            (config::HEADLINE.to_owned(), config::text("%user_name%")),
            (
                config::SUBLINE.to_owned(),
                config::text("%amount_formatted%"),
            ),
            (
                config::PLACEHOLDER.to_owned(),
                config::text("No donations yet"),
            ),
        ]);
        defaults
    }

    fn look_fields(&self) -> Vec<SectionedField> {
        let mut fields = vec![
            config::label_field(),
            config::headline_field("e.g. %user_name%"),
            config::subline_field("e.g. %amount_formatted%"),
            config::placeholder_field(),
            config::slot_field(SLOT_OPTIONS),
            config::platform_scope_field(),
        ];
        fields.extend(config::shared_style_fields());
        fields
    }

    fn speaks(&self) -> bool {
        false
    }

    fn sizing(&self) -> Option<ElementSizing> {
        Some(metrics::LATEST_SIZING)
    }

    #[cfg(feature = "test-support")]
    fn style_declarations(&self) -> Vec<String> {
        metrics::LATEST.declarations()
    }

    fn page_assets(&self) -> PageAssets {
        PageAssets {
            markup: include_str!("../../assets/latest/index.html"),
            style: include_str!("../../assets/latest/overlay.css"),
            behavior: include_str!("../../assets/latest/overlay.js"),
        }
    }

    fn preview(&self, config: &OverlayConfig, language: NamesLanguage) -> PreviewComposition {
        let sample = sample_latest_value(config::read_str(config, config::SLOT));
        let mut shown = config.clone();
        shown.extend(latest_content(self, config, Some(&sample), language));
        compose(PreviewShape::LatestCard, self.sizing(), &shown)
    }
}
