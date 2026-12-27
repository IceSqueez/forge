#![cfg(target_os = "linux")]

use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::io::Errno;
use tokio::io::unix::AsyncFd;

use crate::backend::owned_fd_readiness::register_readiness;

pub(crate) const INPUT_DIR: &str = "/dev/input";
pub(crate) const EVENT_NODE_PREFIX: &str = "event";
const WATCH_BUFFER_BYTES: usize = 4096;

pub(crate) enum InputDirChange {
    Appeared(Vec<PathBuf>),
    Rescan,
}

pub(crate) trait InputDirChanges {
    fn dir(&self) -> &Path;

    async fn next_change(&mut self) -> std::io::Result<InputDirChange>;
}

pub(crate) struct InputDirWatcher {
    dir: PathBuf,
    fd: AsyncFd<OwnedFd>,
    buf: Vec<MaybeUninit<u8>>,
}

impl InputDirWatcher {
    pub(crate) fn new(dir: &Path) -> std::io::Result<Self> {
        let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
        inotify::add_watch(
            &fd,
            dir,
            WatchFlags::CREATE | WatchFlags::ATTRIB | WatchFlags::MOVED_TO,
        )?;
        Ok(Self {
            dir: dir.to_path_buf(),
            fd: register_readiness(fd)?,
            buf: vec![MaybeUninit::uninit(); WATCH_BUFFER_BYTES],
        })
    }
}

impl InputDirChanges for InputDirWatcher {
    fn dir(&self) -> &Path {
        &self.dir
    }

    async fn next_change(&mut self) -> std::io::Result<InputDirChange> {
        loop {
            let mut guard = self.fd.readable().await?;
            let mut appeared = Vec::new();
            let mut overflowed = false;
            let mut drained = false;
            {
                let mut reader = inotify::Reader::new(guard.get_inner(), &mut self.buf);
                loop {
                    match reader.next() {
                        Ok(event) => {
                            overflowed |= event.events().contains(ReadFlags::QUEUE_OVERFLOW);
                            if let Some(path) = event
                                .file_name()
                                .and_then(|name| name.to_str().ok())
                                .filter(|name| name.starts_with(EVENT_NODE_PREFIX))
                                .map(|name| self.dir.join(name))
                            {
                                appeared.push(path);
                            }
                            if reader.is_buffer_empty() {
                                break;
                            }
                        }
                        Err(Errno::AGAIN) => {
                            drained = true;
                            break;
                        }
                        Err(Errno::INTR) => continue,
                        Err(e) => return Err(e.into()),
                    }
                }
            }
            if drained {
                guard.clear_ready();
            }

            if overflowed {
                return Ok(InputDirChange::Rescan);
            }
            if !appeared.is_empty() {
                return Ok(InputDirChange::Appeared(appeared));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use super::*;

    const WAIT: Duration = Duration::from_secs(30);
    const INOTIFY_QUEUE_LIMIT: &str = "/proc/sys/fs/inotify/max_queued_events";

    struct InputDir {
        root: tempfile::TempDir,
        input: PathBuf,
        node: PathBuf,
    }

    fn input_dir() -> InputDir {
        let root = tempfile::tempdir().unwrap();
        let input = root.path().join("input");
        std::fs::create_dir(&input).unwrap();
        let node = input.join("event7");
        InputDir { root, input, node }
    }

    async fn next_change(watcher: &mut InputDirWatcher) -> InputDirChange {
        tokio::time::timeout(WAIT, watcher.next_change())
            .await
            .unwrap()
            .unwrap()
    }

    async fn appeared(watcher: &mut InputDirWatcher) -> Vec<PathBuf> {
        match next_change(watcher).await {
            InputDirChange::Appeared(paths) => paths,
            InputDirChange::Rescan => panic!("expected Appeared, got Rescan"),
        }
    }

    fn set_mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    mod watcher {
        use super::*;

        #[tokio::test]
        async fn reports_created_event_node() {
            let dir = input_dir();
            let mut watcher = InputDirWatcher::new(&dir.input).unwrap();

            std::fs::File::create(&dir.node).unwrap();

            assert_eq!(appeared(&mut watcher).await, vec![dir.node]);
        }

        #[tokio::test]
        async fn reports_event_node_whose_permissions_change() {
            let dir = input_dir();
            std::fs::File::create(&dir.node).unwrap();
            let mut watcher = InputDirWatcher::new(&dir.input).unwrap();

            set_mode(&dir.node, 0o640);

            assert_eq!(appeared(&mut watcher).await, vec![dir.node]);
        }

        #[tokio::test]
        async fn reports_event_node_moved_in() {
            let dir = input_dir();
            let staging = dir.root.path().join("staging");
            std::fs::create_dir(&staging).unwrap();
            let staged = staging.join("event7");
            std::fs::File::create(&staged).unwrap();
            let mut watcher = InputDirWatcher::new(&dir.input).unwrap();

            std::fs::rename(&staged, &dir.node).unwrap();

            assert_eq!(appeared(&mut watcher).await, vec![dir.node]);
        }

        #[tokio::test]
        async fn ignores_non_event_entries() {
            let dir = tempfile::tempdir().unwrap();
            let mut watcher = InputDirWatcher::new(dir.path()).unwrap();

            std::fs::File::create(dir.path().join("mouse0")).unwrap();
            std::fs::create_dir(dir.path().join("by-id")).unwrap();
            std::fs::File::create(dir.path().join("event2")).unwrap();

            assert_eq!(
                appeared(&mut watcher).await,
                vec![dir.path().join("event2")]
            );
        }

        #[tokio::test]
        async fn asks_for_rescan_when_queue_overflows() {
            let dir = tempfile::tempdir().unwrap();
            let entries = [dir.path().join("mouse0"), dir.path().join("mouse1")];
            for entry in &entries {
                std::fs::File::create(entry).unwrap();
            }
            let limit: usize = std::fs::read_to_string(INOTIFY_QUEUE_LIMIT)
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            let mut watcher = InputDirWatcher::new(dir.path()).unwrap();

            for change in 0..=limit {
                set_mode(&entries[change % entries.len()], 0o600);
            }

            assert!(matches!(
                next_change(&mut watcher).await,
                InputDirChange::Rescan
            ));
        }
    }
}
