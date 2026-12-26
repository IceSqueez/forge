use forge_storage::Language;

const EN_FTL: &str = include_str!("../locales/en/binding_capture.ftl");
const UK_FTL: &str = include_str!("../locales/uk/binding_capture.ftl");

pub const fn locale_fragment(lang: Language) -> &'static str {
    match lang {
        Language::En => EN_FTL,
        Language::Uk => UK_FTL,
    }
}
