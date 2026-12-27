pub fn alphabet_key(text: &str) -> Vec<(char, u8)> {
    text.to_lowercase()
        .chars()
        .filter(|letter| !matches!(letter, '\'' | '\u{2019}'))
        .map(|letter| match letter {
            'ґ' => ('г', 1),
            'є' => ('е', 1),
            'і' => ('и', 1),
            'ї' => ('и', 2),
            other => (other, 0),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::alphabet_key;

    mod alphabet_key {
        use super::*;

        const UKRAINIAN_UNSORTED: &[&str] = &[
            "Японська",
            "Італійська",
            "Китайська",
            "Іспанська",
            "Ісландська",
            "Ґуджараті",
            "Естонська",
            "Їдиш",
            "Йорданська",
            "Євейська",
            "Грецька",
            "Жемайтська",
            "Ірландська",
        ];
        const UKRAINIAN_SORTED: &[&str] = &[
            "Грецька",
            "Ґуджараті",
            "Естонська",
            "Євейська",
            "Жемайтська",
            "Ірландська",
            "Ісландська",
            "Іспанська",
            "Італійська",
            "Їдиш",
            "Йорданська",
            "Китайська",
            "Японська",
        ];
        const APOSTROPHE_UNSORTED: &[&str] = &["Вірменська", "В'єтнамська", "Валлійська"];
        const APOSTROPHE_SORTED: &[&str] = &["Валлійська", "В'єтнамська", "Вірменська"];
        const LATIN_UNSORTED: &[&str] = &["Spanish", "english", "German", "Icelandic", "Italian"];
        const LATIN_SORTED: &[&str] = &["english", "German", "Icelandic", "Italian", "Spanish"];

        #[rstest]
        #[case::ukrainian_letters(UKRAINIAN_UNSORTED, UKRAINIAN_SORTED)]
        #[case::apostrophe_ignored(APOSTROPHE_UNSORTED, APOSTROPHE_SORTED)]
        #[case::latin_case_folded(LATIN_UNSORTED, LATIN_SORTED)]
        fn orders_names_alphabetically(#[case] unsorted: &[&str], #[case] expected: &[&str]) {
            let mut names = unsorted.to_vec();

            names.sort_by_cached_key(|name| alphabet_key(name));

            assert_eq!(names, expected);
        }
    }
}
