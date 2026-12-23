use std::path::PathBuf;

#[cfg(windows)]
const EXAMPLE_HOME: &str = r"C:\Users\streamer";
#[cfg(not(windows))]
const EXAMPLE_HOME: &str = "/home/streamer";

pub fn local_path(relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(PathBuf::from(EXAMPLE_HOME), |path, segment| {
            path.join(segment)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_path_is_absolute_and_ends_with_the_relative_segments() {
        let path = local_path("sounds/fanfare.wav");

        assert!(path.is_absolute(), "{}", path.display());
        assert!(path.ends_with(PathBuf::from("sounds").join("fanfare.wav")));
    }
}
