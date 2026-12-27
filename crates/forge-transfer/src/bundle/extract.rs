use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::bundle::digest::DigestingReader;
use crate::bundle::layout::{ArchiveScope, EntryShape, confined_relative_path, entry_name};
use crate::bundle::manifest::ContentEntry;
use crate::error::TransferError;
use forge_durable::create_private;

pub(crate) struct Extractor {
    root: PathBuf,
    scope: ArchiveScope,
    expected: Option<HashMap<String, ContentEntry>>,
    written: HashSet<String>,
    unpacked_bytes: u64,
    entries: usize,
}

impl Extractor {
    pub(crate) fn new(
        root: PathBuf,
        scope: ArchiveScope,
        expected: Option<Vec<ContentEntry>>,
    ) -> Self {
        Self {
            root,
            scope,
            expected: expected.map(|contents| {
                contents
                    .into_iter()
                    .map(|entry| (entry.path.clone(), entry))
                    .collect()
            }),
            written: HashSet::new(),
            unpacked_bytes: 0,
            entries: 0,
        }
    }

    pub(crate) fn extract<R: Read>(
        &mut self,
        entry: &mut tar::Entry<'_, R>,
    ) -> Result<(), TransferError> {
        self.entries += 1;
        let limits = self.scope.limits();
        if self.entries > limits.entries {
            return Err(TransferError::TooManyEntries {
                limit: limits.entries,
            });
        }
        let entry_type = entry.header().entry_type();
        let raw = entry.path().map_err(TransferError::damaged)?.into_owned();
        let shape = if entry_type.is_file() {
            EntryShape::File
        } else if entry_type.is_dir() {
            EntryShape::Dir
        } else {
            return Err(TransferError::UnsafeEntry {
                path: raw.to_string_lossy().into_owned(),
                reason: "only regular files and folders are allowed",
            });
        };
        let relative = confined_relative_path(&raw, shape, self.scope)?;
        match shape {
            EntryShape::Dir => {
                std::fs::create_dir_all(self.root.join(&relative))?;
                Ok(())
            }
            EntryShape::File => {
                let size = entry.size();
                self.extract_file(entry, size, &relative)
            }
        }
    }

    fn extract_file(
        &mut self,
        entry: impl Read,
        size: u64,
        relative: &Path,
    ) -> Result<(), TransferError> {
        let name = entry_name(relative).ok_or_else(|| TransferError::UnsafeEntry {
            path: relative.to_string_lossy().into_owned(),
            reason: "name is not valid UTF-8",
        })?;
        self.admit(&name, size)?;
        let recorded = self.recorded(&name, size)?;

        let destination = self.root.join(relative);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = create_private(&destination)?;
        let mut reader = DigestingReader::new(entry, size);
        io::copy(&mut reader, &mut file).map_err(TransferError::damaged)?;
        file.flush()?;
        file.sync_all()?;
        if !reader.is_complete() {
            return Err(TransferError::damaged(format!("'{name}' is truncated")));
        }
        let digest = reader.finish_hex();
        if recorded.is_some_and(|recorded| recorded.sha256_hex != digest) {
            return Err(TransferError::DigestMismatch { path: name });
        }
        Ok(())
    }

    fn admit(&mut self, name: &str, size: u64) -> Result<(), TransferError> {
        if !self.written.insert(name.to_owned()) {
            return Err(TransferError::UnsafeEntry {
                path: name.to_owned(),
                reason: "the archive holds this file twice",
            });
        }
        let limits = self.scope.limits();
        if size > limits.entry_bytes {
            return Err(TransferError::EntryTooLarge {
                path: name.to_owned(),
                size,
                limit: limits.entry_bytes,
            });
        }
        self.unpacked_bytes = self.unpacked_bytes.saturating_add(size);
        if self.unpacked_bytes > limits.unpacked_bytes {
            return Err(TransferError::ArchiveTooLarge {
                limit: limits.unpacked_bytes,
            });
        }
        Ok(())
    }

    fn recorded(&self, name: &str, size: u64) -> Result<Option<ContentEntry>, TransferError> {
        let Some(expected) = &self.expected else {
            return Ok(None);
        };
        let recorded =
            expected
                .get(name)
                .cloned()
                .ok_or_else(|| TransferError::ContentsMismatch {
                    path: name.to_owned(),
                })?;
        if recorded.size != size {
            return Err(TransferError::DigestMismatch {
                path: name.to_owned(),
            });
        }
        Ok(Some(recorded))
    }

    pub(crate) fn finish(self) -> Result<(), TransferError> {
        let Some(expected) = self.expected else {
            return Ok(());
        };
        match expected.keys().find(|name| !self.written.contains(*name)) {
            Some(missing) => Err(TransferError::ContentsMismatch {
                path: missing.clone(),
            }),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::limits::{
        MAX_SHARED_ARCHIVE_ENTRIES, MAX_SHARED_ENTRY_BYTES, MAX_SHARED_UNPACKED_BYTES,
    };

    const PACK_FILE: &str = "pack/documents.json";
    const SETUP_FILE: &str = "setup/documents.json";
    const BACKUP_FILE: &str = "forge/forge.db";

    fn header_only(name: &str, declared_size: u64) -> Vec<u8> {
        let mut header = tar::Header::new_gnu();
        header.set_path(name).unwrap();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(declared_size);
        header.set_mode(0o600);
        header.set_cksum();
        header.as_bytes().to_vec()
    }

    fn extract_declared(
        scope: ArchiveScope,
        name: &str,
        declared_size: u64,
        prepare: impl FnOnce(&mut Extractor),
    ) -> Result<(), TransferError> {
        let root = tempfile::tempdir().unwrap();
        let mut extractor = Extractor::new(root.path().to_path_buf(), scope, None);
        prepare(&mut extractor);
        let bytes = header_only(name, declared_size);
        let mut archive = tar::Archive::new(std::io::Cursor::new(bytes));
        let mut entries = archive.entries().unwrap();
        let mut entry = entries.next().unwrap().unwrap();
        extractor.extract(&mut entry)
    }

    mod entry_size_cap {
        use rstest::rstest;

        use super::*;

        #[rstest]
        #[case::pack(ArchiveScope::Pack, PACK_FILE)]
        #[case::setup(ArchiveScope::Setup, SETUP_FILE)]
        fn refuses_oversized_entry(#[case] scope: ArchiveScope, #[case] name: &str) {
            let refused = extract_declared(scope, name, MAX_SHARED_ENTRY_BYTES + 1, |_| {});

            assert!(
                matches!(refused, Err(TransferError::EntryTooLarge { limit, .. }) if limit == MAX_SHARED_ENTRY_BYTES),
                "{refused:?}"
            );
        }

        #[test]
        fn allows_oversized_entry_in_backup() {
            let backup = extract_declared(
                ArchiveScope::Backup,
                BACKUP_FILE,
                MAX_SHARED_ENTRY_BYTES + 1,
                |_| {},
            );

            assert!(
                !matches!(backup, Err(TransferError::EntryTooLarge { .. })),
                "{backup:?}"
            );
        }

        #[test]
        fn allows_entry_at_cap() {
            let at_cap = extract_declared(
                ArchiveScope::Pack,
                PACK_FILE,
                MAX_SHARED_ENTRY_BYTES,
                |_| {},
            );

            assert!(
                !matches!(at_cap, Err(TransferError::EntryTooLarge { .. })),
                "{at_cap:?}"
            );
        }
    }

    mod entry_count_cap {
        use rstest::rstest;

        use super::*;

        fn extract_with_entries_before(
            scope: ArchiveScope,
            name: &str,
            seen: usize,
        ) -> Result<(), TransferError> {
            extract_declared(scope, name, 0, |extractor| {
                extractor.entries = seen;
            })
        }

        #[rstest]
        #[case::pack(ArchiveScope::Pack, PACK_FILE)]
        #[case::setup(ArchiveScope::Setup, SETUP_FILE)]
        fn refuses_entry_past_cap(#[case] scope: ArchiveScope, #[case] name: &str) {
            let refused = extract_with_entries_before(scope, name, MAX_SHARED_ARCHIVE_ENTRIES);

            assert!(
                matches!(refused, Err(TransferError::TooManyEntries { limit }) if limit == MAX_SHARED_ARCHIVE_ENTRIES),
                "{refused:?}"
            );
        }

        #[test]
        fn allows_entry_past_cap_in_backup() {
            let backup = extract_with_entries_before(
                ArchiveScope::Backup,
                BACKUP_FILE,
                MAX_SHARED_ARCHIVE_ENTRIES,
            );

            assert!(backup.is_ok(), "{backup:?}");
        }

        #[test]
        fn allows_last_entry_inside_cap() {
            let inside = extract_with_entries_before(
                ArchiveScope::Pack,
                PACK_FILE,
                MAX_SHARED_ARCHIVE_ENTRIES - 1,
            );

            assert!(inside.is_ok(), "{inside:?}");
        }
    }

    mod unpacked_size_cap {
        use super::*;

        #[test]
        fn refuses_pack_past_cap() {
            let over = extract_declared(ArchiveScope::Pack, PACK_FILE, 1, |extractor| {
                extractor.unpacked_bytes = MAX_SHARED_UNPACKED_BYTES;
            });

            assert!(
                matches!(over, Err(TransferError::ArchiveTooLarge { limit }) if limit == MAX_SHARED_UNPACKED_BYTES),
                "{over:?}"
            );
        }
    }
}
