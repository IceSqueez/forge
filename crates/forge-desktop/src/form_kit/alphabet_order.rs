pub(crate) fn alphabet_key(text: &str) -> Vec<(char, u8)> {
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
