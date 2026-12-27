use std::ops::Range;

use forge_components::{ActivePresentation, BORDER_THIN, FONT_XS, ForgePalette};
use forge_platform_core::{IntegrationNotice, NoticeSegment};
use forge_types::MessageRef;
use forge_ui_base::resolve_message;
use gpui::{
    App, ElementId, HighlightStyle, Hsla, InteractiveText, StyledText, UnderlineStyle, Window, div,
    prelude::*,
};

pub(crate) struct LinkedText {
    pub(crate) text: String,
    pub(crate) links: Vec<(Range<usize>, &'static str)>,
}

pub(crate) fn linked_text(body: &[NoticeSegment]) -> LinkedText {
    let mut text = String::new();
    let mut links = Vec::new();
    for segment in body {
        let start = text.len();
        text.push_str(&resolve_message(&MessageRef::from(segment.text().clone())).primary);
        if let NoticeSegment::Link { url, .. } = segment {
            links.push((start..text.len(), *url));
        }
    }
    LinkedText { text, links }
}

pub(crate) fn notice_line(
    id: impl Into<ElementId>,
    notice: &IntegrationNotice,
    palette: &ForgePalette,
    cx: &App,
    on_open: impl Fn(&'static str, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let linked = linked_text(notice.body);
    let link_color = Hsla::from(palette.info);
    let link_style = HighlightStyle {
        color: Some(link_color),
        underline: Some(UnderlineStyle {
            thickness: BORDER_THIN,
            color: Some(link_color),
            wavy: false,
        }),
        ..HighlightStyle::default()
    };
    let ranges: Vec<_> = linked
        .links
        .iter()
        .map(|(range, _)| range.clone())
        .collect();
    let urls: Vec<_> = linked.links.iter().map(|(_, url)| *url).collect();
    let highlights: Vec<_> = ranges
        .iter()
        .map(|range| (range.clone(), link_style))
        .collect();
    let styled = StyledText::new(linked.text).with_highlights(highlights);
    let text = InteractiveText::new(id, styled).on_click(ranges, move |index, window, cx| {
        if let Some(url) = urls.get(index) {
            on_open(url, window, cx);
        }
    });
    div()
        .w_full()
        .font_family(cx.body_family())
        .text_size(FONT_XS)
        .text_color(palette.text_muted)
        .child(text)
}
