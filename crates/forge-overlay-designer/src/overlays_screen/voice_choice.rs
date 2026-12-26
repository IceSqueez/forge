use forge_components::tr;
use forge_form_kit::ChoiceOption;

const DEFAULT_VOICE: &str = "";

pub(super) fn speech_voice_choices(voices: &[ChoiceOption], selected: &str) -> Vec<ChoiceOption> {
    let mut options = vec![ChoiceOption::new(
        DEFAULT_VOICE,
        tr!("overlays_voice_default"),
    )];
    options.extend(voices.iter().cloned());
    let listed = selected == DEFAULT_VOICE || voices.iter().any(|option| option.value == selected);
    if !listed {
        options.push(ChoiceOption::new(
            selected,
            tr!("overlays_voice_not_installed", voice = selected),
        ));
    }
    options
}
