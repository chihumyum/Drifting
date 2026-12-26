//! Android's credential store: values sealed with a key in its Keystore, in
//! files of the app's own.
//!
//! The Keystore keeps keys and no passwords. So each value is a file
//! `<folder>/<service>/<key>.sealed`, written by [`Seal`], which is the app's
//! (`app/drifting-android`, `Vault.java`): AES-256-GCM with a key that never
//! leaves the phone's secure hardware. The service and the key's name are
//! sealed in with the value, so a file moved to another name opens nothing.
//!
//! When the Keystore has lost its key (the author reset it, or the files came
//! from another phone) nothing can read the values any more: they count as not
//! there, and the author signs in again.

use std::io::{self, Write as _};
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use super::{RawStore, Result, SecretError};

/// Seals bytes so that only this app, on this device, opens them.
pub trait Seal: Send + Sync {
    /// `owner` is no secret, but the same one must be given to open them.
    fn seal(&self, plain: &[u8], owner: &str) -> Result<Vec<u8>>;
    /// `None` when nobody can open them any more; an error when that is not
    /// known.
    fn unseal(&self, sealed: &[u8], owner: &str) -> Result<Option<Vec<u8>>>;
}

pub(crate) struct SealedFiles<S> {
    folder: PathBuf,
    service: String,
    seal: S,
}

/// One writer at a time, over every store of the process: they share files.
static WRITING: Mutex<()> = Mutex::new(());

impl<S: Seal> SealedFiles<S> {
    pub(crate) fn new(within: PathBuf, service: &str, seal: S) -> Self {
        Self {
            folder: within.join(service),
            service: service.to_owned(),
            seal,
        }
    }

    fn path(&self, key: &str) -> PathBuf {
        // `check_key` lets no separator through, and with the ending even
        // `..` is a name like any other.
        self.folder.join(format!("{key}.sealed"))
    }

    fn owner(&self, key: &str) -> String {
        format!("{}\n{key}", self.service)
    }
}

fn failed(operation: &'static str) -> impl Fn(io::Error) -> SecretError {
    move |e| SecretError::Platform {
        operation,
        code: e.raw_os_error().unwrap_or(0).into(),
    }
}

/// `None` when there is no such file.
fn there<T>(done: io::Result<T>, operation: &'static str) -> Result<Option<T>> {
    match done {
        Ok(done) => Ok(Some(done)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(failed(operation)(e)),
    }
}

impl<S: Seal> RawStore for SealedFiles<S> {
    fn get(&self, key: &str) -> Result<Option<String>> {
        let Some(sealed) = there(std::fs::read(self.path(key)), "read")? else {
            return Ok(None);
        };
        match self.seal.unseal(&sealed, &self.owner(key))? {
            Some(plain) => String::from_utf8(plain)
                .map(Some)
                .map_err(|_| SecretError::Encoding),
            None => {
                // Not said to be there by `exists` either.
                tracing::warn!("a stored secret can no longer be opened and is removed");
                self.delete(key)?;
                Ok(None)
            }
        }
    }

    fn exists(&self, key: &str) -> Result<bool> {
        there(std::fs::metadata(self.path(key)), "read").map(|found| found.is_some())
    }

    fn set(&self, key: &str, value: &str) -> Result<()> {
        let sealed = self.seal.seal(value.as_bytes(), &self.owner(key))?;
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        let (path, write) = (self.path(key), failed("write"));
        let part = self.folder.join(format!("{key}.part"));
        std::fs::create_dir_all(&self.folder).map_err(&write)?;
        // Whole or not at all: the old value stays until the new one is on
        // the disk.
        std::fs::File::create(&part)
            .and_then(|mut file| {
                file.write_all(&sealed)?;
                file.sync_all()
            })
            .map_err(&write)?;
        std::fs::rename(&part, &path).map_err(&write)
    }

    fn delete(&self, key: &str) -> Result<()> {
        let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
        there(std::fs::remove_file(self.path(key)), "delete").map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU8, Ordering};

    /// A seal that is one byte added to each, and a lock that can be changed.
    #[derive(Default)]
    struct Toy(AtomicU8);

    impl Seal for &Toy {
        fn seal(&self, plain: &[u8], owner: &str) -> Result<Vec<u8>> {
            let lock = self.0.load(Ordering::SeqCst);
            let mut sealed = vec![lock];
            sealed.extend(owner.bytes().chain([0]));
            sealed.extend(plain.iter().map(|b| b.wrapping_add(1)));
            Ok(sealed)
        }
        fn unseal(&self, sealed: &[u8], owner: &str) -> Result<Option<Vec<u8>>> {
            let lock = self.0.load(Ordering::SeqCst);
            if lock == u8::MAX {
                return Err(SecretError::Platform {
                    operation: "read",
                    code: 0,
                });
            }
            let mut from = vec![lock];
            from.extend(owner.bytes().chain([0]));
            Ok(sealed
                .strip_prefix(&from[..])
                .map(|body| body.iter().map(|b| b.wrapping_sub(1)).collect()))
        }
    }

    #[test]
    fn values_are_kept_sealed_and_by_service() {
        let (dir, toy) = (tempfile::tempdir().unwrap(), Toy::default());
        let store = SealedFiles::new(dir.path().into(), "Drifting.test", &toy);
        let other = SealedFiles::new(dir.path().into(), "Drifting.other", &toy);
        assert_eq!(store.get("byok.openai"), Ok(None));
        assert_eq!(store.exists("byok.openai"), Ok(false));
        store.set("byok.openai", "sk-甲").unwrap();
        store.set("byok.openai", "sk-乙").unwrap();
        assert_eq!(store.get("byok.openai").unwrap().as_deref(), Some("sk-乙"));
        assert_eq!(store.exists("byok.openai"), Ok(true));
        assert_eq!(other.get("byok.openai"), Ok(None));
        let file = dir.path().join("Drifting.test/byok.openai.sealed");
        let kept = std::fs::read(&file).unwrap();
        assert!(!kept.windows(5).any(|w| w == b"sk-\xe4\xb9"));
        let left = std::fs::read_dir(file.parent().unwrap()).unwrap().count();
        assert_eq!(left, 1, "nothing half written stays");
        store.delete("byok.openai").unwrap();
        store.delete("byok.openai").unwrap();
        assert_eq!(store.get("byok.openai"), Ok(None));
    }

    #[test]
    fn a_name_of_dots_is_a_file_like_any_other() {
        let (dir, toy) = (tempfile::tempdir().unwrap(), Toy::default());
        let store = SealedFiles::new(dir.path().join("keys"), "Drifting.test", &toy);
        for key in [".", ".."] {
            store.set(key, "x").unwrap();
            assert_eq!(store.get(key).unwrap().as_deref(), Some("x"));
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_file_under_another_name_opens_nothing() {
        let (dir, toy) = (tempfile::tempdir().unwrap(), Toy::default());
        let store = SealedFiles::new(dir.path().into(), "Drifting.test", &toy);
        store.set("byok.openai", "sk").unwrap();
        let within = dir.path().join("Drifting.test");
        std::fs::rename(
            within.join("byok.openai.sealed"),
            within.join("byok.deepseek.sealed"),
        )
        .unwrap();
        assert_eq!(store.get("byok.deepseek"), Ok(None));
    }

    /// A lost key takes the value with it; a Keystore that does not answer
    /// takes nothing.
    #[test]
    fn what_no_one_can_open_is_not_there() {
        let (dir, toy) = (tempfile::tempdir().unwrap(), Toy::default());
        let store = SealedFiles::new(dir.path().into(), "Drifting.test", &toy);
        store.set("oauth.openai-codex", "token").unwrap();
        toy.0.store(u8::MAX, Ordering::SeqCst);
        assert!(store.get("oauth.openai-codex").is_err());
        assert_eq!(store.exists("oauth.openai-codex"), Ok(true));
        toy.0.store(7, Ordering::SeqCst);
        assert_eq!(store.get("oauth.openai-codex"), Ok(None));
        assert_eq!(store.exists("oauth.openai-codex"), Ok(false));
    }
}
