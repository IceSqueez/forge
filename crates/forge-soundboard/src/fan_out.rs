use forge_types::OutputDevice;

pub(crate) fn fan_out_targets(primary: &OutputDevice, also_headphones: bool) -> Vec<OutputDevice> {
    let mut targets = vec![primary.clone()];
    if also_headphones && !matches!(primary, OutputDevice::Default) {
        targets.push(OutputDevice::Default);
    }
    targets
}

#[cfg(test)]
mod tests {
    use forge_types::OutputDevice;
    use rstest::rstest;

    use super::fan_out_targets;

    fn by_id() -> OutputDevice {
        OutputDevice::ById { id: "dev-1".into() }
    }

    fn by_name() -> OutputDevice {
        OutputDevice::ByName {
            name: "Speakers".into(),
        }
    }

    #[rstest]
    #[case::default_without_headphones(OutputDevice::Default, false, vec![OutputDevice::Default])]
    #[case::default_with_headphones(OutputDevice::Default, true, vec![OutputDevice::Default])]
    #[case::by_id_without_headphones(by_id(), false, vec![by_id()])]
    #[case::by_id_with_headphones(by_id(), true, vec![by_id(), OutputDevice::Default])]
    #[case::by_name_without_headphones(by_name(), false, vec![by_name()])]
    #[case::by_name_with_headphones(by_name(), true, vec![by_name(), OutputDevice::Default])]
    fn adds_default_device_only_for_non_default_primary_with_headphones(
        #[case] primary: OutputDevice,
        #[case] headphones: bool,
        #[case] expected: Vec<OutputDevice>,
    ) {
        assert_eq!(fan_out_targets(&primary, headphones), expected);
    }
}
