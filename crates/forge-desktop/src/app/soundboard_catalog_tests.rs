use forge_storage::Language;

use crate::app::i18n::app_catalogs;

fn catalog_entry(locale: &str, key: &str) -> String {
    let language = locale.parse::<Language>().unwrap();
    let catalog = app_catalogs(language).join("\n");
    let head = format!("{key} =");
    let mut lines = catalog.lines().skip_while(|line| !line.starts_with(&head));
    let mut entry = lines
        .next()
        .unwrap_or_else(|| panic!("{locale} catalog is missing {key}"))
        .to_owned();
    for line in lines {
        if line.trim().is_empty() || !line.starts_with(char::is_whitespace) {
            break;
        }
        entry.push('\n');
        entry.push_str(line);
    }
    entry
}

#[test]
fn every_media_message_is_defined_in_both_catalogs_with_the_arguments_the_code_passes() {
    for (key, arguments) in [
        ("soundboard_error_source_missing", &["name"][..]),
        ("soundboard_error_clip_gone", &[][..]),
        ("soundboard_import_unsupported", &["file"][..]),
        (
            "soundboard_import_type_mismatch",
            &["file", "named", "detected"][..],
        ),
        (
            "soundboard_import_too_large",
            &["file", "size", "limit"][..],
        ),
        ("soundboard_pad_source_missing", &[][..]),
        ("soundboard_pad_source_missing_hint", &[][..]),
        ("soundboard_pad_adopt_blocked", &[][..]),
        ("soundboard_pad_not_in_library", &[][..]),
        ("soundboard_footer_unadopted", &["count"][..]),
        ("soundboard_footer_adopt_action", &["count"][..]),
        ("soundboard_footer_adopt_busy", &[][..]),
        ("soundboard_adopt_copied", &["count"][..]),
        ("soundboard_adopt_refused", &["count"][..]),
        ("soundboard_adopt_missing", &["count"][..]),
        ("soundboard_adopt_unfinished", &["count"][..]),
        ("soundboard_adopt_nothing", &[][..]),
    ] {
        for locale in ["en", "uk"] {
            let entry = catalog_entry(locale, key);
            for argument in arguments {
                assert!(
                    entry.contains(&format!("${argument}")),
                    "{locale} catalog defines {key} without ${argument}"
                );
            }
        }
    }
}

#[test]
fn every_counted_adoption_message_offers_the_plural_categories_its_locale_needs() {
    for key in [
        "soundboard_footer_unadopted",
        "soundboard_footer_adopt_action",
    ] {
        for (locale, categories) in [
            ("en", &["[one]", "*[other]"][..]),
            ("uk", &["[one]", "[few]", "[many]", "*[other]"][..]),
        ] {
            let entry = catalog_entry(locale, key);
            assert!(
                entry.contains("$count ->"),
                "{locale} catalog states {key} without selecting on $count"
            );
            for category in categories {
                assert!(
                    entry.contains(category),
                    "{locale} catalog defines {key} without the {category} plural form"
                );
            }
        }
    }
}
