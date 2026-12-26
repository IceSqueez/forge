use forge_storage::Language;

const EN_FTL: &str = include_str!("../locales/en/audio_screens.ftl");
const UK_FTL: &str = include_str!("../locales/uk/audio_screens.ftl");

pub const fn locale_fragment(lang: Language) -> &'static str {
    match lang {
        Language::En => EN_FTL,
        Language::Uk => UK_FTL,
    }
}
