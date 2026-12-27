use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

pub(crate) const MASK_GLYPH: &str = "\u{2022}";

pub(crate) fn mask_graphemes(text: &str) -> String {
    MASK_GLYPH.repeat(text.graphemes(true).count())
}

pub(crate) fn mask_offset(text: &str, byte_offset: usize) -> usize {
    let clusters_before = text
        .grapheme_indices(true)
        .take_while(|(idx, _)| *idx < byte_offset)
        .count();
    clusters_before * MASK_GLYPH.len()
}

pub(crate) fn content_offset_for_mask(text: &str, mask_offset: usize) -> usize {
    let cluster_index = mask_offset / MASK_GLYPH.len();
    text.grapheme_indices(true)
        .map(|(idx, _)| idx)
        .nth(cluster_index)
        .unwrap_or(text.len())
}

pub(crate) fn previous_grapheme_boundary(text: &str, offset: usize) -> usize {
    text.grapheme_indices(true)
        .rev()
        .find_map(|(idx, _)| (idx < offset).then_some(idx))
        .unwrap_or(0)
}

pub(crate) fn next_grapheme_boundary(text: &str, offset: usize) -> usize {
    text.grapheme_indices(true)
        .find_map(|(idx, _)| (idx > offset).then_some(idx))
        .unwrap_or(text.len())
}

pub(crate) fn offset_to_utf16(text: &str, offset: usize) -> usize {
    let mut utf16_offset = 0;
    let mut utf8_count = 0;
    for ch in text.chars() {
        if utf8_count >= offset {
            break;
        }
        utf8_count += ch.len_utf8();
        utf16_offset += ch.len_utf16();
    }
    utf16_offset
}

pub(crate) fn offset_from_utf16(text: &str, offset: usize) -> usize {
    let mut utf8_offset = 0;
    let mut utf16_count = 0;
    for ch in text.chars() {
        if utf16_count >= offset {
            break;
        }
        utf16_count += ch.len_utf16();
        utf8_offset += ch.len_utf8();
    }
    utf8_offset
}

pub(crate) fn range_to_utf16(text: &str, range: &Range<usize>) -> Range<usize> {
    offset_to_utf16(text, range.start)..offset_to_utf16(text, range.end)
}

pub(crate) fn range_from_utf16(text: &str, range_utf16: &Range<usize>) -> Range<usize> {
    offset_from_utf16(text, range_utf16.start)..offset_from_utf16(text, range_utf16.end)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const FAMILY_ZWJ: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";

    fn mixed() -> String {
        format!("a{FAMILY_ZWJ}e\u{301}z")
    }

    #[rstest]
    #[case::empty("", 0)]
    #[case::ascii("abc", 3)]
    #[case::zwj_family(FAMILY_ZWJ, 1)]
    #[case::combining_accent("e\u{301}", 1)]
    #[case::crlf("\r\n", 1)]
    fn mask_shows_one_glyph_per_perceived_character(#[case] text: &str, #[case] clusters: usize) {
        assert_eq!(mask_graphemes(text).chars().count(), clusters);
    }

    #[test]
    fn every_grapheme_boundary_round_trips_through_mask_offset() {
        let text = mixed();
        let boundaries: Vec<usize> = text
            .grapheme_indices(true)
            .map(|(at, _)| at)
            .chain([text.len()])
            .collect();

        let round_tripped: Vec<usize> = boundaries
            .iter()
            .map(|&boundary| content_offset_for_mask(&text, mask_offset(&text, boundary)))
            .collect();

        assert_eq!(round_tripped, boundaries);
    }

    mod mask_offset {
        use super::*;

        #[rstest]
        #[case::at_start(0, 0)]
        #[case::after_one_cluster(1, 1)]
        #[case::after_zwj_family(1 + FAMILY_ZWJ.len(), 2)]
        #[case::inside_zwj_family(1 + "\u{1F468}".len(), 2)]
        fn counts_clusters_up_to_caret_cluster_end(#[case] caret: usize, #[case] glyphs: usize) {
            assert_eq!(mask_offset(&mixed(), caret), glyphs * MASK_GLYPH.len());
        }
    }

    mod content_offset_for_mask {
        use super::*;

        #[test]
        fn offset_inside_glyph_lands_on_its_cluster() {
            assert_eq!(content_offset_for_mask("abc", MASK_GLYPH.len() + 1), 1);
        }

        #[test]
        fn offset_past_end_lands_at_text_end() {
            assert_eq!(content_offset_for_mask("ab", 99 * MASK_GLYPH.len()), 2);
        }
    }
}
