use std::cmp::Ordering;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    core: (u64, u64, u64),
    pre: Vec<String>,
}

impl Version {
    pub(crate) fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (major, minor, patch) = self.core;
        write!(f, "{major}.{minor}.{patch}")?;
        if self.is_prerelease() {
            write!(f, "-{}", self.pre.join("."))?;
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core
            .cmp(&other.core)
            .then_with(|| compare_prerelease(&self.pre, &other.pre))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub fn parse_version(raw: &str) -> Option<Version> {
    let raw = raw.trim();
    let raw = raw.strip_prefix('v').unwrap_or(raw);
    let raw = raw.split('+').next().unwrap_or(raw);
    let (core, pre) = match raw.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (raw, None),
    };

    let mut parts = core.split('.');
    let major = numeric_component(parts.next()?)?;
    let minor = numeric_component(parts.next()?)?;
    let patch = numeric_component(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }

    let pre = match pre {
        None => Vec::new(),
        Some(pre) => {
            let ids: Vec<String> = pre.split('.').map(str::to_owned).collect();
            if ids.iter().any(String::is_empty) {
                return None;
            }
            ids
        }
    };

    Some(Version {
        core: (major, minor, patch),
        pre,
    })
}

fn numeric_component(raw: &str) -> Option<u64> {
    let digits_only = !raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit());
    let no_leading_zero = raw == "0" || !raw.starts_with('0');
    (digits_only && no_leading_zero)
        .then(|| raw.parse().ok())
        .flatten()
}

fn compare_prerelease(a: &[String], b: &[String]) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => {
            for (left, right) in a.iter().zip(b) {
                match compare_identifier(left, right) {
                    Ordering::Equal => continue,
                    other => return other,
                }
            }
            a.len().cmp(&b.len())
        }
    }
}

fn compare_identifier(a: &str, b: &str) -> Ordering {
    match (numeric_component(a), numeric_component(b)) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.cmp(b),
    }
}

pub fn is_newer(current: &Version, latest: &Version) -> bool {
    if !current.is_prerelease() && latest.is_prerelease() {
        return false;
    }
    latest > current
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::{Version, is_newer, parse_version};

    fn version(raw: &str) -> Version {
        parse_version(raw).unwrap()
    }

    mod parse_version {
        use super::*;

        #[rstest]
        #[case::padded(" 0.5.3 ")]
        #[case::v_prefix("v0.5.3")]
        #[case::build_metadata("0.5.3+build.9")]
        #[case::v_prefix_build("v0.5.3+build.9")]
        #[case::padded_v_prefix(" v0.5.3 ")]
        fn accepts_decorated_version(#[case] raw: &str) {
            assert_eq!(parse_version(raw), Some(version("0.5.3")));
        }

        #[test]
        fn keeps_prerelease_with_build_metadata() {
            assert_eq!(
                parse_version("v0.5.3-beta.1+build.9"),
                Some(version("0.5.3-beta.1")),
            );
        }

        #[rstest]
        #[case::empty("")]
        #[case::blank("   ")]
        #[case::one_part("0")]
        #[case::two_parts("0.5")]
        #[case::four_parts("0.5.3.1")]
        #[case::non_numeric("0.5.x")]
        #[case::negative("0.-5.3")]
        #[case::text("next release")]
        #[case::dashed_text("not-a-version")]
        #[case::overflow("18446744073709551616.0.0")]
        fn rejects_malformed(#[case] raw: &str) {
            assert!(parse_version(raw).is_none());
        }

        #[rstest]
        #[case::trailing_dash("0.5.3-")]
        #[case::trailing_dot("0.5.3-beta.")]
        #[case::leading_dot("0.5.3-.1")]
        #[case::double_dot("0.5.3-beta..1")]
        fn rejects_empty_prerelease_identifier(#[case] raw: &str) {
            assert!(parse_version(raw).is_none());
        }
    }

    mod display {
        use super::*;

        #[rstest]
        #[case::release("v0.6.2+130", "0.6.2")]
        #[case::prerelease("0.6.2-beta.1+130", "0.6.2-beta.1")]
        #[case::padded_rc(" 1.0.0-rc.2 ", "1.0.0-rc.2")]
        fn drops_build_metadata(#[case] raw: &str, #[case] shown: &str) {
            assert_eq!(version(raw).to_string(), shown);
        }

        #[rstest]
        #[case::release("v0.6.2+130")]
        #[case::prerelease("0.6.2-beta.1+130")]
        #[case::padded_rc(" 1.0.0-rc.2 ")]
        fn round_trips_through_parse(#[case] raw: &str) {
            let parsed = version(raw);

            assert_eq!(version(&parsed.to_string()), parsed);
        }
    }

    mod ordering {
        use super::*;

        #[rstest]
        #[case::patch("0.5.2", "0.5.3")]
        #[case::minor("0.5.9", "0.6.0")]
        #[case::major("0.9.9", "1.0.0")]
        #[case::prerelease_below_release("0.5.3-beta.1", "0.5.3")]
        #[case::numeric_identifier("0.5.3-beta.2", "0.5.3-beta.10")]
        #[case::alpha_below_beta("0.5.3-alpha.9", "0.5.3-beta.1")]
        #[case::longer_prerelease("1.0.0-alpha", "1.0.0-alpha.1")]
        #[case::numeric_below_alpha("1.0.0-1", "1.0.0-alpha")]
        fn follows_semver_precedence(#[case] lower: &str, #[case] higher: &str) {
            assert!(version(lower) < version(higher));
        }
    }

    mod is_newer {
        use super::*;

        #[rstest]
        #[case::next_beta("0.5.3-beta.1")]
        #[case::next_rc("0.6.0-rc.1")]
        #[case::next_major_alpha("1.0.0-alpha")]
        fn never_offers_prerelease_to_release_build(#[case] latest: &str) {
            assert!(!is_newer(&version("0.5.2"), &version(latest)));
        }

        #[rstest]
        #[case::higher_patch("0.5.3", true)]
        #[case::higher_major("1.0.0", true)]
        #[case::same("0.5.2", false)]
        #[case::same_with_build("v0.5.2+999", false)]
        #[case::lower("0.5.1", false)]
        fn offers_release_build_only_higher_release(#[case] latest: &str, #[case] offered: bool) {
            assert_eq!(is_newer(&version("0.5.2"), &version(latest)), offered);
        }

        #[rstest]
        #[case::next_prerelease("0.5.3-beta.2", true)]
        #[case::release("0.5.3", true)]
        #[case::later_prerelease("0.5.4-beta.1", true)]
        #[case::same("0.5.3-beta.1", false)]
        #[case::earlier_prerelease("0.5.3-alpha.9", false)]
        #[case::earlier_release("0.5.2", false)]
        fn offers_prerelease_build_later_versions(#[case] latest: &str, #[case] offered: bool) {
            assert_eq!(
                is_newer(&version("0.5.3-beta.1"), &version(latest)),
                offered
            );
        }
    }
}
