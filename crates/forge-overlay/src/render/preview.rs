use forge_types::{LATEST_DONATION_SLOT, NOW_PLAYING_SLOT, PlatformId, Variant};

use crate::catalog::descriptor::OverlayConfig;
use crate::catalog::source_box::{ContentMargins, DesignSize};
use crate::config;
use crate::metrics::{ALERT, BRIGHT_INK_RGB, CHAT, ElementSizing, SURFACE_RGB};

const PERCENT_SCALE: f32 = 100.0;
pub const TALLY_SEPARATOR: &str = " / ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewShape {
    BadgeBanner,
    Blank,
    BorderedFrame,
    Card,
    LatestCard,
    MessageFeed,
    ProgressBar,
    Strip,
}

impl PreviewShape {
    pub(crate) fn draws_card(self) -> bool {
        matches!(self, Self::BadgeBanner | Self::Card)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewAccent {
    Mauve,
    Sky,
    Green,
    Peach,
    Yellow,
    Red,
    Custom([u8; 3]),
}

impl PreviewAccent {
    pub fn name(self) -> Option<&'static str> {
        match self {
            Self::Mauve => Some(config::ACCENT_MAUVE),
            Self::Sky => Some(config::ACCENT_SKY),
            Self::Green => Some(config::ACCENT_GREEN),
            Self::Peach => Some(config::ACCENT_PEACH),
            Self::Yellow => Some(config::ACCENT_YELLOW),
            Self::Red => Some(config::ACCENT_RED),
            Self::Custom(_) => None,
        }
    }

    pub fn from_stored(stored: &str) -> Self {
        if let Some(channels) = config::hex_color_channels(stored) {
            return Self::Custom(channels);
        }
        match stored {
            config::ACCENT_SKY => Self::Sky,
            config::ACCENT_GREEN => Self::Green,
            config::ACCENT_PEACH => Self::Peach,
            config::ACCENT_YELLOW => Self::Yellow,
            config::ACCENT_RED => Self::Red,
            _ => Self::Mauve,
        }
    }

    pub fn channels(self) -> [u8; 3] {
        let hex = match self {
            Self::Custom(channels) => return channels,
            Self::Mauve => config::ACCENT_MAUVE_HEX,
            Self::Sky => config::ACCENT_SKY_HEX,
            Self::Green => config::ACCENT_GREEN_HEX,
            Self::Peach => config::ACCENT_PEACH_HEX,
            Self::Yellow => config::ACCENT_YELLOW_HEX,
            Self::Red => config::ACCENT_RED_HEX,
        };
        config::hex_color_channels(hex).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewFont {
    Sans,
    Mono,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewPosition {
    Top,
    Center,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewLineRole {
    Label,
    Headline,
    Subline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewMark {
    Donation,
    NowPlaying,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewSurface {
    pub rgb: [u8; 3],
    pub alpha: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewImageSide {
    Above,
    Below,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewImage {
    pub side: PreviewImageSide,
    pub height: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewTextOverflow {
    Wrap,
    Ellipsis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewCard {
    pub min_width: u32,
    pub min_height: u32,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub overflow: PreviewTextOverflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewLabelSide {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewLabel {
    pub side: PreviewLabelSide,
    pub offset_x: i16,
    pub offset_y: i16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewLine {
    pub role: PreviewLineRole,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewCanvas {
    pub width: u32,
    pub height: u32,
}

impl From<DesignSize> for PreviewCanvas {
    fn from(size: DesignSize) -> Self {
        Self {
            width: size.width,
            height: size.height,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewElement {
    pub text_size: Option<u32>,
    pub sizing: Option<ElementSizing>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreviewComposition {
    pub shape: PreviewShape,
    pub main_text_color: PreviewAccent,
    pub text_color: PreviewAccent,
    pub border_color: PreviewAccent,
    pub font: PreviewFont,
    pub position: PreviewPosition,
    pub canvas: PreviewCanvas,
    pub margins: ContentMargins,
    pub element: PreviewElement,
    pub lines: Vec<PreviewLine>,
    pub fill: Option<f32>,
    pub mark: Option<PreviewMark>,
    pub surface: Option<PreviewSurface>,
    pub image: Option<PreviewImage>,
    pub card: Option<PreviewCard>,
    pub label: Option<PreviewLabel>,
    pub author_ink: Option<[u8; 3]>,
    pub platform_icon: Option<&'static str>,
    pub fit_rows: bool,
}

impl PreviewComposition {
    pub fn picture_key(&self) -> Option<&'static str> {
        match self.shape {
            PreviewShape::BadgeBanner | PreviewShape::Card => Some(config::IMAGE),
            PreviewShape::MessageFeed => self.platform_icon,
            PreviewShape::Blank
            | PreviewShape::BorderedFrame
            | PreviewShape::LatestCard
            | PreviewShape::ProgressBar
            | PreviewShape::Strip => None,
        }
    }
}

pub(crate) fn compose(
    shape: PreviewShape,
    sizing: Option<ElementSizing>,
    config: &OverlayConfig,
) -> PreviewComposition {
    PreviewComposition {
        shape,
        main_text_color: main_text_color_of(config),
        text_color: color_of(config, config::TEXT_COLOR),
        border_color: color_of(config, config::BORDER_COLOR),
        font: font_of(config),
        position: position_of(shape, config),
        canvas: DesignSize::read(config, DesignSize::BROWSER_SOURCE_DEFAULT).into(),
        margins: ContentMargins::read(config, ContentMargins::NONE),
        element: element_of(sizing, config),
        lines: lines_of(shape, config),
        fill: fill_of(shape, config),
        mark: mark_of(shape, config),
        surface: surface_of(shape, config),
        image: image_of(shape, config),
        card: card_of(shape, config),
        label: label_of(shape, config),
        author_ink: author_ink_of(shape, config),
        platform_icon: platform_icon_of(shape, config),
        fit_rows: shape == PreviewShape::MessageFeed
            && config::read_str(config, config::ROW_WIDTH) == config::ROW_WIDTH_FIT,
    }
}

fn platform_icon_key(platform: PlatformId) -> &'static str {
    match platform {
        PlatformId::Twitch => config::TWITCH_ICON,
        PlatformId::YouTube => config::YOUTUBE_ICON,
        PlatformId::Kick => config::KICK_ICON,
    }
}

fn platform_icon_of(shape: PreviewShape, config: &OverlayConfig) -> Option<&'static str> {
    if shape != PreviewShape::MessageFeed {
        return None;
    }
    let chosen = |key: &&'static str| !config::read_str(config, key).is_empty();
    PlatformId::from_wire(config::read_str(config, config::PLATFORM))
        .map(platform_icon_key)
        .filter(chosen)
        .or_else(|| config::PLATFORM_ICON_KEYS.into_iter().find(chosen))
}

fn author_ink_of(shape: PreviewShape, config: &OverlayConfig) -> Option<[u8; 3]> {
    if shape != PreviewShape::MessageFeed {
        return None;
    }
    config::hex_color_channels(config::read_str(config, config::AUTHOR_COLOR).trim())
}

fn label_of(shape: PreviewShape, config: &OverlayConfig) -> Option<PreviewLabel> {
    if shape != PreviewShape::BorderedFrame {
        return None;
    }
    let side = match config::read_str(config, config::LABEL_SIDE) {
        config::LABEL_SIDE_CENTER => PreviewLabelSide::Center,
        config::LABEL_SIDE_RIGHT => PreviewLabelSide::Right,
        _ => PreviewLabelSide::Left,
    };
    Some(PreviewLabel {
        side,
        offset_x: label_offset(config, config::LABEL_OFFSET_X),
        offset_y: label_offset(config, config::LABEL_OFFSET_Y),
    })
}

fn label_offset(config: &OverlayConfig, key: &str) -> i16 {
    config
        .get(key)
        .and_then(Variant::as_int)
        .map(|offset| offset.clamp(config::LABEL_OFFSET_MIN_PX, config::LABEL_OFFSET_MAX_PX))
        .and_then(|offset| i16::try_from(offset).ok())
        .unwrap_or_default()
}

fn surface_of(shape: PreviewShape, config: &OverlayConfig) -> Option<PreviewSurface> {
    let fallback_alpha = match shape {
        PreviewShape::BadgeBanner | PreviewShape::Card => ALERT.surface_alpha,
        PreviewShape::MessageFeed => CHAT.surface_alpha,
        PreviewShape::Blank
        | PreviewShape::BorderedFrame
        | PreviewShape::LatestCard
        | PreviewShape::ProgressBar
        | PreviewShape::Strip => return None,
    };
    let percent = config
        .get(config::BACKGROUND_OPACITY)
        .and_then(Variant::as_int)
        .map(|percent| {
            percent.clamp(
                config::BACKGROUND_OPACITY_MIN_PERCENT,
                config::BACKGROUND_OPACITY_MAX_PERCENT,
            )
        })
        .and_then(|percent| u8::try_from(percent).ok());
    Some(PreviewSurface {
        rgb: config::hex_color_channels(config::read_str(config, config::BACKGROUND_COLOR))
            .unwrap_or(SURFACE_RGB),
        alpha: percent.map_or(fallback_alpha, |percent| f32::from(percent) / PERCENT_SCALE),
    })
}

fn image_of(shape: PreviewShape, config: &OverlayConfig) -> Option<PreviewImage> {
    if !shape.draws_card() || config::read_str(config, config::IMAGE).is_empty() {
        return None;
    }
    let side = match config::read_str(config, config::IMAGE_POSITION) {
        config::IMAGE_POSITION_BELOW => PreviewImageSide::Below,
        config::IMAGE_POSITION_LEFT => PreviewImageSide::Left,
        config::IMAGE_POSITION_RIGHT => PreviewImageSide::Right,
        _ => PreviewImageSide::Above,
    };
    Some(PreviewImage {
        side,
        height: u16::try_from(bounded_px(
            config,
            config::IMAGE_HEIGHT,
            config::IMAGE_HEIGHT_MIN_PX,
            config::IMAGE_HEIGHT_MAX_PX,
        )?)
        .ok()?,
    })
}

fn card_of(shape: PreviewShape, config: &OverlayConfig) -> Option<PreviewCard> {
    if !shape.draws_card() {
        return None;
    }
    let extent = |key| {
        bounded_px(
            config,
            key,
            config::CARD_SIZE_UNBOUNDED_PX,
            config::CARD_SIZE_MAX_PX,
        )
        .unwrap_or_default()
    };
    let cap = |key| Some(extent(key)).filter(|&px| i64::from(px) != config::CARD_SIZE_UNBOUNDED_PX);
    Some(PreviewCard {
        min_width: extent(config::CARD_MIN_WIDTH),
        min_height: extent(config::CARD_MIN_HEIGHT),
        max_width: cap(config::CARD_MAX_WIDTH),
        max_height: cap(config::CARD_MAX_HEIGHT),
        overflow: match config::read_str(config, config::TEXT_OVERFLOW) {
            config::TEXT_OVERFLOW_ELLIPSIS => PreviewTextOverflow::Ellipsis,
            _ => PreviewTextOverflow::Wrap,
        },
    })
}

fn main_text_color_of(config: &OverlayConfig) -> PreviewAccent {
    let stored = config::read_str(config, config::MAIN_TEXT_COLOR);
    PreviewAccent::Custom(config::hex_color_channels(stored).unwrap_or(BRIGHT_INK_RGB))
}

fn color_of(config: &OverlayConfig, key: &str) -> PreviewAccent {
    PreviewAccent::from_stored(config::read_str(config, key))
}

fn font_of(config: &OverlayConfig) -> PreviewFont {
    match config::read_str(config, config::FONT) {
        config::FONT_JETBRAINS_MONO => PreviewFont::Mono,
        _ => PreviewFont::Sans,
    }
}

fn position_of(shape: PreviewShape, config: &OverlayConfig) -> PreviewPosition {
    if !matches!(
        shape,
        PreviewShape::MessageFeed | PreviewShape::BorderedFrame
    ) {
        return PreviewPosition::Center;
    }
    if config::read_str(config, config::POSITION) == config::POSITION_TOP {
        PreviewPosition::Top
    } else {
        PreviewPosition::Bottom
    }
}

fn element_of(sizing: Option<ElementSizing>, config: &OverlayConfig) -> PreviewElement {
    let Some(sizing) = sizing else {
        return PreviewElement {
            text_size: None,
            sizing: None,
        };
    };

    PreviewElement {
        sizing: Some(sizing),
        text_size: Some(
            bounded_px(
                config,
                config::TEXT_SIZE,
                config::TEXT_SIZE_MIN_PX,
                config::TEXT_SIZE_MAX_PX,
            )
            .unwrap_or_else(|| sizing.default_text_size_px()),
        ),
    }
}

fn bounded_px(config: &OverlayConfig, key: &str, min: i64, max: i64) -> Option<u32> {
    let stored = config.get(key).and_then(Variant::as_int)?.clamp(min, max);
    u32::try_from(stored).ok()
}

fn lines_of(shape: PreviewShape, config: &OverlayConfig) -> Vec<PreviewLine> {
    match shape {
        PreviewShape::Blank => Vec::new(),
        PreviewShape::MessageFeed => message_lines(config),
        PreviewShape::ProgressBar => progress_lines(config),
        PreviewShape::LatestCard => latest_lines(config),
        _ => paired_lines(config, config::HEADLINE, config::SUBLINE),
    }
}

fn message_lines(config: &OverlayConfig) -> Vec<PreviewLine> {
    let badges = line(
        PreviewLineRole::Label,
        config::read_str(config, config::BADGES),
    );
    badges
        .into_iter()
        .chain(paired_lines(config, config::AUTHOR, config::MESSAGE))
        .collect()
}

fn latest_lines(config: &OverlayConfig) -> Vec<PreviewLine> {
    let label = line(
        PreviewLineRole::Label,
        config::read_str(config, config::LABEL),
    );
    label
        .into_iter()
        .chain(paired_lines(config, config::HEADLINE, config::SUBLINE))
        .collect()
}

fn mark_of(shape: PreviewShape, config: &OverlayConfig) -> Option<PreviewMark> {
    if shape != PreviewShape::LatestCard {
        return None;
    }
    match config::read_str(config, config::SLOT) {
        LATEST_DONATION_SLOT => Some(PreviewMark::Donation),
        NOW_PLAYING_SLOT => Some(PreviewMark::NowPlaying),
        _ => None,
    }
}

fn paired_lines(config: &OverlayConfig, headline: &str, subline: &str) -> Vec<PreviewLine> {
    [
        (PreviewLineRole::Headline, headline),
        (PreviewLineRole::Subline, subline),
    ]
    .into_iter()
    .filter_map(|(role, key)| line(role, config::read_str(config, key)))
    .collect()
}

fn progress_lines(config: &OverlayConfig) -> Vec<PreviewLine> {
    let value = config::read_str(config, config::VALUE);
    let target = config::read_str(config, config::TARGET);
    let tally = if value.is_empty() || target.is_empty() {
        String::new()
    } else {
        format!("{value}{TALLY_SEPARATOR}{target}")
    };

    [
        line(
            PreviewLineRole::Headline,
            config::read_str(config, config::LABEL),
        ),
        line(PreviewLineRole::Subline, &tally),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn line(role: PreviewLineRole, text: &str) -> Option<PreviewLine> {
    (!text.is_empty()).then(|| PreviewLine {
        role,
        text: text.to_owned(),
    })
}

fn fill_of(shape: PreviewShape, config: &OverlayConfig) -> Option<f32> {
    if shape != PreviewShape::ProgressBar {
        return None;
    }
    let value: f32 = config::read_str(config, config::VALUE)
        .trim()
        .parse()
        .ok()?;
    let target: f32 = config::read_str(config, config::TARGET)
        .trim()
        .parse()
        .ok()?;
    (target > 0.0).then(|| (value / target).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use forge_types::Variant;
    use rstest::rstest;

    use super::*;
    use crate::catalog::descriptor::OverlayKindDescriptor;
    use crate::kinds::{alert::AlertOverlayKind, frame::FrameOverlayKind};

    fn one_text(key: &str, value: &str) -> OverlayConfig {
        OverlayConfig::from([(key.to_owned(), config::text(value))])
    }

    fn texts(pairs: &[(&str, &str)]) -> OverlayConfig {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), config::text(value)))
            .collect()
    }

    fn line_texts(shape: PreviewShape, config: &OverlayConfig) -> Vec<String> {
        compose(shape, None, config)
            .lines
            .into_iter()
            .map(|line| line.text)
            .collect()
    }

    mod colors {
        use super::*;

        #[test]
        fn each_offered_accent_maps_to_distinct_swatch() {
            let accents: Vec<PreviewAccent> = config::ACCENT_OPTIONS
                .iter()
                .map(|name| {
                    compose(
                        PreviewShape::Strip,
                        None,
                        &one_text(config::TEXT_COLOR, name),
                    )
                    .text_color
                })
                .collect();

            for (index, accent) in accents.iter().enumerate() {
                for other in accents.iter().skip(index + 1) {
                    assert_ne!(accent, other, "{:?}", config::ACCENT_OPTIONS[index]);
                }
            }
        }

        #[test]
        fn read_from_their_own_keys() {
            let config = texts(&[(config::TEXT_COLOR, "red"), (config::BORDER_COLOR, "sky")]);

            let composition = compose(PreviewShape::Strip, None, &config);

            assert_eq!(
                (composition.text_color, composition.border_color),
                (PreviewAccent::Red, PreviewAccent::Sky)
            );
        }
    }

    mod position {
        use super::*;

        #[rstest]
        #[case::feed_top(PreviewShape::MessageFeed, config::POSITION_TOP, PreviewPosition::Top)]
        #[case::feed_bottom(
            PreviewShape::MessageFeed,
            config::POSITION_BOTTOM,
            PreviewPosition::Bottom
        )]
        #[case::frame_top(
            PreviewShape::BorderedFrame,
            config::POSITION_TOP,
            PreviewPosition::Top
        )]
        #[case::frame_bottom(
            PreviewShape::BorderedFrame,
            config::POSITION_BOTTOM,
            PreviewPosition::Bottom
        )]
        fn positioned_shape_places_stored_edge(
            #[case] shape: PreviewShape,
            #[case] stored: &str,
            #[case] expected: PreviewPosition,
        ) {
            assert_eq!(
                compose(shape, None, &one_text(config::POSITION, stored)).position,
                expected
            );
        }

        #[rstest]
        #[case::absent(OverlayConfig::new())]
        #[case::retired_center(one_text(config::POSITION, "center"))]
        #[case::unknown_value(one_text(config::POSITION, "diagonal"))]
        #[case::wrong_type(OverlayConfig::from([(config::POSITION.to_owned(), Variant::Int(0))]))]
        fn positioned_shape_falls_back_to_bottom(
            #[case] config: OverlayConfig,
            #[values(PreviewShape::MessageFeed, PreviewShape::BorderedFrame)] shape: PreviewShape,
        ) {
            assert_eq!(
                compose(shape, None, &config).position,
                PreviewPosition::Bottom
            );
        }

        #[rstest]
        fn unpositioned_shape_centers_stored_position(
            #[values(
                PreviewShape::BadgeBanner,
                PreviewShape::Strip,
                PreviewShape::ProgressBar
            )]
            shape: PreviewShape,
            #[values(config::POSITION_TOP, config::POSITION_BOTTOM, "center")] stored: &str,
        ) {
            assert_eq!(
                compose(shape, None, &one_text(config::POSITION, stored)).position,
                PreviewPosition::Center
            );
        }
    }

    mod appearance {
        use super::*;

        fn unknown_values() -> OverlayConfig {
            texts(&[
                (config::TEXT_COLOR, "teal"),
                (config::BORDER_COLOR, "teal"),
                (config::FONT, "Comic Sans"),
            ])
        }

        fn wrong_types() -> OverlayConfig {
            OverlayConfig::from([
                (config::TEXT_COLOR.to_owned(), Variant::Int(3)),
                (config::BORDER_COLOR.to_owned(), Variant::Int(3)),
                (config::FONT.to_owned(), Variant::Bool(true)),
            ])
        }

        #[rstest]
        #[case::absent(OverlayConfig::new())]
        #[case::unknown_value(unknown_values())]
        #[case::wrong_type(wrong_types())]
        fn colors_fall_back_to_neutral_accent(#[case] config: OverlayConfig) {
            let composition = compose(PreviewShape::Strip, None, &config);

            assert_eq!(
                (composition.text_color, composition.border_color),
                (PreviewAccent::Mauve, PreviewAccent::Mauve)
            );
        }

        #[rstest]
        #[case::absent(OverlayConfig::new())]
        #[case::unknown_value(unknown_values())]
        #[case::wrong_type(wrong_types())]
        fn font_falls_back_to_sans(#[case] config: OverlayConfig) {
            assert_eq!(
                compose(PreviewShape::Strip, None, &config).font,
                PreviewFont::Sans
            );
        }
    }

    mod lines {
        use super::*;

        #[rstest]
        #[case::both_set(
            AlertOverlayKind.default_config(),
            vec![PreviewLineRole::Headline, PreviewLineRole::Subline]
        )]
        #[case::empty_headline(FrameOverlayKind.default_config(), vec![PreviewLineRole::Subline])]
        #[case::nothing_set(OverlayConfig::new(), Vec::new())]
        fn composes_only_non_empty_lines_headline_first(
            #[case] config: OverlayConfig,
            #[case] expected: Vec<PreviewLineRole>,
        ) {
            let roles: Vec<PreviewLineRole> = compose(PreviewShape::Strip, None, &config)
                .lines
                .iter()
                .map(|line| line.role)
                .collect();

            assert_eq!(roles, expected);
        }

        #[rstest]
        #[case::message_feed(PreviewShape::MessageFeed, &["PixelPal", "hey chat!"])]
        #[case::progress_bar(PreviewShape::ProgressBar, &["Sub goal", "42 / 100"])]
        #[case::badge_banner(
            PreviewShape::BadgeBanner,
            &["Thanks for the sub!", "Three months subscribed"]
        )]
        fn shape_reads_its_kind_keys(#[case] shape: PreviewShape, #[case] expected: &[&str]) {
            let config = texts(&[
                (config::HEADLINE, "Thanks for the sub!"),
                (config::SUBLINE, "Three months subscribed"),
                (config::AUTHOR, "PixelPal"),
                (config::MESSAGE, "hey chat!"),
                (config::LABEL, "Sub goal"),
                (config::VALUE, "42"),
                (config::TARGET, "100"),
            ]);

            assert_eq!(line_texts(shape, &config), expected);
        }

        #[test]
        fn keeps_tokens_unexpanded() {
            let config = one_text(config::HEADLINE, "%user% just subscribed!");

            let composition = compose(PreviewShape::Strip, None, &config);

            assert_eq!(
                composition.lines.first().map(|line| line.text.as_str()),
                Some("%user% just subscribed!")
            );
        }
    }

    mod progress {
        use super::*;

        #[rstest]
        #[case::both("42", "100", &["Sub goal", "42 / 100"])]
        #[case::no_value("", "100", &["Sub goal"])]
        #[case::no_target("42", "", &["Sub goal"])]
        #[case::neither("", "", &["Sub goal"])]
        fn drops_tally_unless_both_numbers_set(
            #[case] value: &str,
            #[case] target: &str,
            #[case] expected: &[&str],
        ) {
            let config = texts(&[
                (config::LABEL, "Sub goal"),
                (config::VALUE, value),
                (config::TARGET, target),
            ]);

            assert_eq!(line_texts(PreviewShape::ProgressBar, &config), expected);
        }

        #[rstest]
        #[case::quarter("25", "100", 0.25)]
        #[case::at_target("100", "100", 1.0)]
        #[case::past_target("250", "100", 1.0)]
        #[case::below_zero("-5", "100", 0.0)]
        #[case::padded(" 42 ", "100", 0.42)]
        fn fill_is_clamped_share(#[case] value: &str, #[case] target: &str, #[case] expected: f32) {
            let config = texts(&[(config::VALUE, value), (config::TARGET, target)]);

            assert_eq!(
                compose(PreviewShape::ProgressBar, None, &config).fill,
                Some(expected)
            );
        }

        #[rstest]
        #[case::zero_target("42", "0")]
        #[case::negative_target("42", "-100")]
        #[case::non_numeric_value("many", "100")]
        #[case::non_numeric_target("42", "lots")]
        #[case::unset_value("", "100")]
        #[case::unset_target("42", "")]
        fn fill_unset_when_unreadable(#[case] value: &str, #[case] target: &str) {
            let config = texts(&[(config::VALUE, value), (config::TARGET, target)]);

            assert_eq!(compose(PreviewShape::ProgressBar, None, &config).fill, None);
        }

        #[rstest]
        fn fill_absent_for_shape_without_track(
            #[values(
                PreviewShape::BadgeBanner,
                PreviewShape::BorderedFrame,
                PreviewShape::MessageFeed,
                PreviewShape::Strip
            )]
            shape: PreviewShape,
        ) {
            let config = texts(&[(config::VALUE, "42"), (config::TARGET, "100")]);

            assert_eq!(compose(shape, None, &config).fill, None);
        }
    }

    mod message_feed {
        use super::*;

        #[rstest]
        #[case::hex("#102030", Some([0x10, 0x20, 0x30]))]
        #[case::padded_hex(" #102030 ", Some([0x10, 0x20, 0x30]))]
        #[case::empty("", None)]
        #[case::unexpanded_token("%user_color%", None)]
        fn author_ink_follows_stored_color(
            #[case] stored: &str,
            #[case] expected: Option<[u8; 3]>,
        ) {
            let config = one_text(config::AUTHOR_COLOR, stored);

            assert_eq!(
                compose(PreviewShape::MessageFeed, None, &config).author_ink,
                expected
            );
        }

        #[test]
        fn author_ink_absent_for_non_feed_shape() {
            let config = one_text(config::AUTHOR_COLOR, "#102030");

            assert_eq!(compose(PreviewShape::Strip, None, &config).author_ink, None);
        }

        #[test]
        fn composes_badges_as_label_line() {
            let config = texts(&[
                (config::BADGES, "mod"),
                (config::AUTHOR, "PixelPal"),
                (config::MESSAGE, "hey"),
            ]);

            let lines: Vec<(PreviewLineRole, String)> =
                compose(PreviewShape::MessageFeed, None, &config)
                    .lines
                    .into_iter()
                    .map(|line| (line.role, line.text))
                    .collect();

            assert_eq!(
                lines,
                vec![
                    (PreviewLineRole::Label, "mod".to_owned()),
                    (PreviewLineRole::Headline, "PixelPal".to_owned()),
                    (PreviewLineRole::Subline, "hey".to_owned()),
                ]
            );
        }
    }
}
