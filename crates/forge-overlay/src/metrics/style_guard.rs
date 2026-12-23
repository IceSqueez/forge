use super::{
    AlertMetrics, AxisBound, BORDER_COLOR_PROPERTY, BRIGHT_INK_RGB, ChatMetrics, ElementSizing,
    FrameMetrics, GoalMetrics, LatestMetrics, MAIN_TEXT_COLOR_PROPERTY, MARGIN_BOTTOM_PROPERTY,
    MARGIN_LEFT_PROPERTY, MARGIN_RIGHT_PROPERTY, MARGIN_TOP_PROPERTY, SURFACE_RGB,
    TEXT_SIZE_PROPERTY, TickerMetrics,
};

pub const TEXT_SCALE_PROPERTY: &str = "--text-scale";

const WIDTH_AXIS: &str = "width";
const HEIGHT_AXIS: &str = "height";
const WHOLE_BOX: &str = "100%";
const NO_MARGIN: &str = "0px";
const HEX_DIGIT_BITS: u32 = 4;
const GOAL_SEPARATOR_MARGIN: f32 = 4.0;

impl ElementSizing {
    pub fn declarations(self) -> Vec<String> {
        let mut out = vec![text_scale(self.base_text_size), content_margins()];
        if let Some(bound) = self.width {
            out.push(axis_extent(WIDTH_AXIS, bound));
        }
        if let Some(bound) = self.height {
            out.push(axis_extent(HEIGHT_AXIS, bound));
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleGuard {
    pub kind_id: String,
    pub declarations: Vec<String>,
}

impl StyleGuard {
    pub(crate) fn of(kind_id: &str, mut declarations: Vec<String>, sizing: ElementSizing) -> Self {
        declarations.extend(sizing.declarations());
        Self {
            kind_id: kind_id.to_owned(),
            declarations,
        }
    }
}

impl AlertMetrics {
    pub fn declarations(&self) -> Vec<String> {
        vec![
            scaled_length("gap", self.gap),
            scaled_length_pair("padding", self.padding_block, self.padding_inline),
            colored_border("border", self.border),
            scaled_length("border-radius", self.radius),
            scaled_length("height", self.icon_size),
            border_color_fill(),
            main_text_ink(),
            scaled_length("font-size", self.headline_size),
            scaled_length("font-size", self.subline_size),
            surface(self.surface_alpha),
        ]
    }
}

impl ChatMetrics {
    pub fn declarations(&self) -> Vec<String> {
        vec![
            scaled_length("gap", self.row_gap),
            scaled_length_pair("padding", self.row_padding_block, self.row_padding_inline),
            scaled_length("border-radius", self.row_radius),
            scaled_length("height", self.platform_icon_size),
            scaled_length("font-size", self.badges_size),
            scaled_length("font-size", self.author_size),
            scaled_length("font-size", self.message_size),
            opaque_ink(BRIGHT_INK_RGB),
            main_text_ink(),
            surface(self.surface_alpha),
        ]
    }
}

impl FrameMetrics {
    pub fn declarations(&self) -> Vec<String> {
        vec![
            scaled_length("margin", self.inset),
            colored_border("border", self.border),
            length("border-radius", self.radius),
            length("left", self.label_inset_inline),
            scaled_negative_length("bottom", self.label_overhang),
            scaled_length("gap", self.label_gap),
            scaled_length_pair(
                "padding",
                self.label_padding_block,
                self.label_padding_inline,
            ),
            colored_border("border", self.label_border),
            length("border-radius", self.label_radius),
            main_text_ink(),
            scaled_length("font-size", self.headline_size),
            scaled_length("font-size", self.subline_size),
            surface(self.surface_alpha),
        ]
    }
}

impl GoalMetrics {
    pub fn declarations(&self) -> Vec<String> {
        vec![
            scaled_length("gap", self.gap),
            scaled_length_pair("padding", self.padding_block, self.padding_inline),
            colored_border("border", self.border),
            scaled_length("border-radius", self.radius),
            scaled_length("font-size", self.label_size),
            scaled_length("height", self.track_height),
            length("border-radius", self.track_radius),
            scaled_length("font-size", self.figure_size),
            format!("margin: 0 {};", scaled(GOAL_SEPARATOR_MARGIN)),
            main_text_ink(),
            translucent_ink("color", self.separator_alpha),
            translucent_ink("background", self.track_wash_alpha),
            surface(self.surface_alpha),
        ]
    }
}

impl LatestMetrics {
    pub fn declarations(&self) -> Vec<String> {
        vec![
            scaled_length("gap", self.gap),
            scaled_length_pair("padding", self.padding_block, self.padding_inline),
            colored_border("border", self.border),
            scaled_length("border-radius", self.radius),
            scaled_length("width", self.icon_size),
            scaled_length("height", self.icon_size),
            scaled_length("gap", self.line_gap),
            scaled_length("font-size", self.label_size),
            scaled_length("font-size", self.headline_size),
            scaled_length("font-size", self.subline_size),
            scaled_length("margin-left", self.subline_margin),
            main_text_ink(),
            translucent_ink("color", self.subline_alpha),
            surface(self.surface_alpha),
        ]
    }
}

impl TickerMetrics {
    pub fn declarations(&self) -> Vec<String> {
        vec![
            scaled_length("gap", self.gap),
            scaled_length_pair("padding", self.padding_block, self.padding_inline),
            colored_border("border-top", self.edge_border),
            colored_border("border-bottom", self.edge_border),
            scaled_length("width", self.mark_width),
            scaled_length("height", self.mark_height),
            scaled_length("border-radius", self.mark_radius),
            main_text_ink(),
            scaled_length("font-size", self.headline_size),
            scaled_length("font-size", self.subline_size),
            surface(self.surface_alpha),
        ]
    }
}

fn length(property: &str, value: f32) -> String {
    format!("{property}: {value}px;")
}

fn scaled(value: f32) -> String {
    format!("calc({value}px * var({TEXT_SCALE_PROPERTY}))")
}

fn scaled_length(property: &str, value: f32) -> String {
    format!("{property}: {};", scaled(value))
}

fn scaled_negative_length(property: &str, value: f32) -> String {
    format!("{property}: calc(-{value}px * var({TEXT_SCALE_PROPERTY}));")
}

fn scaled_length_pair(property: &str, block: f32, inline: f32) -> String {
    format!("{property}: {} {};", scaled(block), scaled(inline))
}

fn text_scale(base: f32) -> String {
    format!("{TEXT_SCALE_PROPERTY}: calc(var({TEXT_SIZE_PROPERTY}, {base}) / {base});")
}

const CARD_MAX_PROPERTY_PREFIX: &str = "--card-max-";

fn axis_extent(axis: &str, bound: AxisBound) -> String {
    match bound {
        AxisBound::Exact => format!("{axis}: {WHOLE_BOX};"),
        AxisBound::AtMost => format!("max-{axis}: {WHOLE_BOX};"),
        AxisBound::AtMostCardMax => format!(
            "max-{axis}: min(var({CARD_MAX_PROPERTY_PREFIX}{axis}, {WHOLE_BOX}), {WHOLE_BOX});"
        ),
    }
}

fn content_margins() -> String {
    let sides = [
        MARGIN_TOP_PROPERTY,
        MARGIN_RIGHT_PROPERTY,
        MARGIN_BOTTOM_PROPERTY,
        MARGIN_LEFT_PROPERTY,
    ]
    .map(|property| format!("var({property}, {NO_MARGIN})"))
    .join(" ");
    format!("padding: {sides};")
}

fn colored_border(property: &str, width: f32) -> String {
    format!("{property}: {width}px solid var({BORDER_COLOR_PROPERTY});")
}

fn border_color_fill() -> String {
    format!("background-color: var({BORDER_COLOR_PROPERTY});")
}

fn main_text_ink() -> String {
    format!("color: var({MAIN_TEXT_COLOR_PROPERTY});")
}

fn opaque_ink([red, green, blue]: [u8; 3]) -> String {
    format!(
        "color: #{:x}{:x}{:x};",
        red >> HEX_DIGIT_BITS,
        green >> HEX_DIGIT_BITS,
        blue >> HEX_DIGIT_BITS
    )
}

fn translucent_ink(property: &str, alpha: f32) -> String {
    let [red, green, blue] = BRIGHT_INK_RGB;
    format!("{property}: rgba({red}, {green}, {blue}, {alpha});")
}

fn surface(alpha: f32) -> String {
    let [red, green, blue] = SURFACE_RGB;
    format!("background: rgba({red}, {green}, {blue}, {alpha});")
}
