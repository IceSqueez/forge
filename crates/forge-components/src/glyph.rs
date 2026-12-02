use std::path::Path;
use std::sync::Arc;

use gpui::{AbsoluteLength, AnyElement, ElementId, Rgba, img, prelude::*, svg};

use crate::icons::{Icon, icon};

#[derive(Clone)]
pub enum GlyphArt {
    Icon(Icon),
    Svg(&'static [u8]),
    Image(Arc<Path>),
}

pub fn glyph_art(
    art: &GlyphArt,
    size: impl Into<AbsoluteLength>,
    tint: Rgba,
    id: impl Into<ElementId>,
) -> AnyElement {
    let size: AbsoluteLength = size.into();
    match art {
        GlyphArt::Icon(glyph) => icon(*glyph, size, tint).into_any_element(),
        GlyphArt::Svg(bytes) => svg()
            .flex_none()
            .size(size)
            .data(bytes)
            .text_color(tint)
            .into_any_element(),
        GlyphArt::Image(path) => img(Arc::clone(path))
            .id(id)
            .flex_none()
            .size(size)
            .into_any_element(),
    }
}
