use forge_types::PlatformId;

const PLATFORM_SEPARATOR: char = ':';

pub(crate) fn platform_scoped(alias_key: &str) -> Option<(PlatformId, &str)> {
    let (token, handle) = alias_key.split_once(PLATFORM_SEPARATOR)?;
    PlatformId::from_canonical(token).map(|platform| (platform, handle))
}

pub(crate) fn handle_of(alias_key: &str) -> &str {
    platform_scoped(alias_key).map_or(alias_key, |(_, handle)| handle)
}
