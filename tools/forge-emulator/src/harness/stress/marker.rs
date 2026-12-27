const OPEN: &str = "~q";
const CLOSE: char = '~';

pub fn marker(seq: u64) -> String {
    format!("{OPEN}{seq}{CLOSE}")
}

pub fn find_marker(text: &str) -> Option<u64> {
    let mut rest = text;
    while let Some(start) = rest.find(OPEN) {
        let after = &rest[start + OPEN.len()..];
        let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits > 0 && after[digits..].starts_with(CLOSE) {
            return after[..digits].parse().ok();
        }
        rest = after;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    mod marker {
        use super::*;

        #[rstest]
        #[case::zero(0)]
        #[case::small(7)]
        #[case::max(u64::MAX)]
        fn yields_sequence_from(#[case] seq: u64) {
            let text = format!("gg {} wp", marker(seq));
            assert_eq!(find_marker(&text), Some(seq));
        }

        #[rstest]
        #[case::empty("")]
        #[case::no_digits("~q~")]
        #[case::unterminated("~q12")]
        #[case::non_digit("~qx1~")]
        #[case::no_opening_tilde("q12~")]
        #[case::space_after_tilde("~ q12~")]
        #[case::overflowing_sequence("~q99999999999999999999~")]
        fn yields_none_for(#[case] text: &str) {
            assert_eq!(find_marker(text), None);
        }

        #[rstest]
        #[case::shared_tilde("~q~q41~", 41)]
        #[case::separate_word("~q1x ~q2~", 2)]
        fn finds_well_formed_marker_after_malformed_one(#[case] text: &str, #[case] seq: u64) {
            assert_eq!(find_marker(text), Some(seq));
        }
    }
}
