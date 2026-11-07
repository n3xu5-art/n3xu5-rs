//! Where a native client keeps its session token and sealed unlock: the OS keychain (Secret
//! Service, macOS Keychain, Windows Credential Manager), else mode-600 files in
//! `~/.config/n3xu5` when no keychain answers, as on a server. `N3XU5_KEEP=files` forces files,
//! which tests use so they never touch a real keychain.

use std::io::Write as _;
use std::path::PathBuf;

use crate::{Result, fail};

const SERVICE: &str = "n3xu5";

/// The keychain, or files: chosen once, per site.
#[derive(Debug, Clone)]
pub struct Keep {
    site: String,
    keychain: bool,
}

impl Keep {
    /// The keychain when it works, files otherwise.
    pub fn for_site(site: &str) -> Keep {
        let forced_files = std::env::var("N3XU5_KEEP").is_ok_and(|v| v == "files");
        let keychain = !forced_files && keyring::Entry::store_status().is_ok();
        Keep {
            site: site.to_string(),
            keychain,
        }
    }

    /// Where it keeps things, in words.
    pub fn place(&self) -> &'static str {
        if self.keychain {
            "the system keychain"
        } else {
            "~/.config/n3xu5"
        }
    }

    fn entry(&self, name: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, &format!("{} {name}", self.site))
            .map_err(|e| fail(format!("the keychain: {e}")))
    }

    fn path(&self, name: &str) -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));
        let site: String = self
            .site
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        base.join("n3xu5").join(format!("{site}.{name}"))
    }

    pub fn get(&self, name: &str) -> Result<Option<Vec<u8>>> {
        if self.keychain {
            return match self.entry(name)?.get_secret() {
                Ok(v) => Ok(Some(v)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(fail(format!("the keychain: {e}"))),
            };
        }
        match std::fs::read(self.path(name)) {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(fail(format!("reading {}: {e}", self.path(name).display()))),
        }
    }

    pub fn put(&self, name: &str, value: &[u8]) -> Result<()> {
        if self.keychain {
            return self
                .entry(name)?
                .set_secret(value)
                .map_err(|e| fail(format!("the keychain: {e}")));
        }
        let path = self.path(name);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| fail(format!("{}: {e}", dir.display())))?;
        }
        write_private(&path, value)
    }

    pub fn delete(&self, name: &str) -> Result<()> {
        if self.keychain {
            return match self.entry(name)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(fail(format!("the keychain: {e}"))),
            };
        }
        match std::fs::remove_file(self.path(name)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(fail(format!("{}: {e}", self.path(name).display()))),
        }
    }
}

/// A file only this user can read.
pub(crate) fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| fail(format!("writing {}: {e}", path.display())))?;
    file.write_all(bytes)
        .map_err(|e| fail(format!("writing {}: {e}", path.display())))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}
