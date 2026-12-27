use forge_registry::ConfigChoice;

#[derive(Clone, Copy)]
pub enum FadeMode {
    Linear,
    EaseIn,
    EaseOut,
    EaseBoth,
    Overshoot,
    Zip,
}

impl ConfigChoice for FadeMode {
    const ALL: &'static [Self] = &[
        Self::Linear,
        Self::EaseIn,
        Self::EaseOut,
        Self::EaseBoth,
        Self::Overshoot,
        Self::Zip,
    ];
    const WIRE_NAMES: &'static [&'static str] = &[
        "linear",
        "easeIn",
        "easeOut",
        "easeBoth",
        "overshoot",
        "zip",
    ];

    fn wire_name(self) -> &'static str {
        Self::WIRE_NAMES[self as usize]
    }
}

#[derive(Clone, Copy)]
pub enum AngleRelativeTo {
    World,
    CurrentItemRotation,
    Model,
    PinPosition,
}

impl ConfigChoice for AngleRelativeTo {
    const ALL: &'static [Self] = &[
        Self::World,
        Self::CurrentItemRotation,
        Self::Model,
        Self::PinPosition,
    ];
    const WIRE_NAMES: &'static [&'static str] = &[
        "RelativeToWorld",
        "RelativeToCurrentItemRotation",
        "RelativeToModel",
        "RelativeToPinPosition",
    ];

    fn wire_name(self) -> &'static str {
        Self::WIRE_NAMES[self as usize]
    }
}

#[derive(Clone, Copy)]
pub enum SizeRelativeTo {
    World,
    CurrentItemSize,
}

impl ConfigChoice for SizeRelativeTo {
    const ALL: &'static [Self] = &[Self::World, Self::CurrentItemSize];
    const WIRE_NAMES: &'static [&'static str] = &["RelativeToWorld", "RelativeToCurrentItemSize"];

    fn wire_name(self) -> &'static str {
        Self::WIRE_NAMES[self as usize]
    }
}

#[derive(Clone, Copy)]
pub enum VertexPinType {
    Center,
    Random,
}

impl ConfigChoice for VertexPinType {
    const ALL: &'static [Self] = &[Self::Center, Self::Random];
    const WIRE_NAMES: &'static [&'static str] = &["Center", "Random"];

    fn wire_name(self) -> &'static str {
        Self::WIRE_NAMES[self as usize]
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn round_trips<C: ConfigChoice>() -> Vec<(&'static str, Option<&'static str>)> {
        C::WIRE_NAMES
            .iter()
            .map(|name| (*name, C::parse(name).map(ConfigChoice::wire_name)))
            .collect()
    }

    #[rstest]
    #[case::fade_mode(round_trips::<FadeMode>())]
    #[case::angle_relative_to(round_trips::<AngleRelativeTo>())]
    #[case::size_relative_to(round_trips::<SizeRelativeTo>())]
    #[case::vertex_pin_type(round_trips::<VertexPinType>())]
    fn parses_back_from_own_wire_name(#[case] trips: Vec<(&'static str, Option<&'static str>)>) {
        for (name, parsed) in trips {
            assert_eq!(parsed, Some(name));
        }
    }
}
