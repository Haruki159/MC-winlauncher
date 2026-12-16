use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::core::fs::write_json_atomic;
use crate::error::{AppError, AppResult};

use super::Account;

/// Service name under which token secrets are stored in the OS keychain.
const KEYRING_SERVICE: &str = "WinLauncher";

/// Contents of `<data>/accounts.json`: public account metadata only. Tokens
/// live in the OS keychain (or the restricted fallback file) and never here.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccountsFile {
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub active_account_id: Option<Uuid>,
}

impl AccountsFile {
    /// The active id must always reference an existing account.
    fn sanitize(&mut self) {
        if let Some(active) = self.active_account_id {
            if !self.accounts.iter().any(|account| account.id == active) {
                self.active_account_id = self.accounts.first().map(|account| account.id);
            }
        }
    }
}

/// Public account storage backed by `accounts.json` with atomic writes.
pub struct AccountStore {
    path: PathBuf,
    inner: RwLock<AccountsFile>,
}

impl AccountStore {
    /// Loads the accounts file. A missing file yields an empty list; a corrupt
    /// file is moved aside to `accounts.json.bak` and replaced with an empty one.
    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let file = read_accounts(&path);
        Self {
            path,
            inner: RwLock::new(file),
        }
    }

    pub fn snapshot(&self) -> AccountsFile {
        self.read_guard().clone()
    }

    /// Applies `change` to a copy, persists it, then publishes it in memory.
    pub fn modify<F>(&self, change: F) -> AppResult<AccountsFile>
    where
        F: FnOnce(&mut AccountsFile),
    {
        let mut guard = self.write_guard();
        let mut next = guard.clone();
        change(&mut next);
        next.sanitize();
        write_json_atomic(&self.path, &next)?;
        *guard = next.clone();
        Ok(next)
    }

    fn read_guard(&self) -> RwLockReadGuard<'_, AccountsFile> {
        self.inner
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn write_guard(&self) -> RwLockWriteGuard<'_, AccountsFile> {
        self.inner
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn read_accounts(path: &Path) -> AccountsFile {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return AccountsFile::default()
        }
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "failed to read accounts, starting with none");
            return AccountsFile::default();
        }
    };

    match serde_json::from_str::<AccountsFile>(&raw) {
        Ok(mut file) => {
            file.sanitize();
            file
        }
        Err(error) => {
            let backup = path.with_extension("json.bak");
            tracing::warn!(
                %error,
                path = %path.display(),
                backup = %backup.display(),
                "accounts file is corrupted; backing it up and starting with none"
            );
            if let Err(rename_error) = std::fs::rename(path, &backup) {
                tracing::warn!(%rename_error, "failed to back up the corrupted accounts file");
            }
            AccountsFile::default()
        }
    }
}

// ---------------------------------------------------------------------------
// Secret storage: OS keychain first, restricted file fallback second
// ---------------------------------------------------------------------------

/// Storage backend for account secrets (serialized token bundles).
pub trait SecretBackend: Send + Sync {
    fn set(&self, account_id: &str, secret: &str) -> Result<(), String>;
    fn get(&self, account_id: &str) -> Result<Option<String>, String>;
    fn delete(&self, account_id: &str) -> Result<(), String>;
}

/// OS keychain backend: Windows Credential Manager, macOS Keychain, or the
/// Secret Service on Linux (compiled per target in `Cargo.toml`).
pub struct KeyringBackend;

impl SecretBackend for KeyringBackend {
    fn set(&self, account_id: &str, secret: &str) -> Result<(), String> {
        let entry =
            keyring::Entry::new(KEYRING_SERVICE, account_id).map_err(|error| error.to_string())?;
        entry
            .set_password(secret)
            .map_err(|error| error.to_string())
    }

    fn get(&self, account_id: &str) -> Result<Option<String>, String> {
        let entry =
            keyring::Entry::new(KEYRING_SERVICE, account_id).map_err(|error| error.to_string())?;
        match entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn delete(&self, account_id: &str) -> Result<(), String> {
        let entry =
            keyring::Entry::new(KEYRING_SERVICE, account_id).map_err(|error| error.to_string())?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// File fallback: one JSON file per account under `<data>/secrets/`, readable
/// only by the current user (`0600` on Unix; on Windows the per-user AppData
/// ACL protects it).
pub struct FileBackend {
    dir: PathBuf,
}

impl FileBackend {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn path(&self, account_id: &str) -> PathBuf {
        let safe: String = account_id
            .chars()
            .filter(|character| character.is_ascii_alphanumeric() || *character == '-')
            .collect();
        self.dir.join(format!("{safe}.json"))
    }
}

#[derive(Serialize, Deserialize)]
struct StoredSecret {
    secret: String,
}

impl SecretBackend for FileBackend {
    fn set(&self, account_id: &str, secret: &str) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir)
            .map_err(|error| format!("{}: {error}", self.dir.display()))?;
        restrict_dir_permissions(&self.dir);

        let bytes = serde_json::to_vec(&StoredSecret {
            secret: secret.to_owned(),
        })
        .map_err(|error| error.to_string())?;
        let path = self.path(account_id);
        let temp = path.with_extension("json.tmp");

        if let Err(error) = write_restricted(&temp, &bytes) {
            let _ = std::fs::remove_file(&temp);
            return Err(format!("{}: {error}", temp.display()));
        }
        if let Err(error) = std::fs::rename(&temp, &path) {
            let _ = std::fs::remove_file(&temp);
            return Err(format!("{}: {error}", path.display()));
        }
        Ok(())
    }

    fn get(&self, account_id: &str) -> Result<Option<String>, String> {
        let path = self.path(account_id);
        let raw = match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let stored: StoredSecret =
            serde_json::from_str(&raw).map_err(|error| format!("{}: {error}", path.display()))?;
        Ok(Some(stored.secret))
    }

    fn delete(&self, account_id: &str) -> Result<(), String> {
        let path = self.path(account_id);
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }
}

#[cfg(unix)]
fn restrict_dir_permissions(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
}

#[cfg(not(unix))]
fn restrict_dir_permissions(_dir: &Path) {}

#[cfg(unix)]
fn write_restricted(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all().ok();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn write_restricted(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)
}

/// Chained secret storage: the OS keychain is used when it works, otherwise
/// secrets are written to the restricted fallback file. A secret is only ever
/// stored in one place: a successful keychain write removes a stale fallback.
pub struct SecretStore {
    primary: Arc<dyn SecretBackend>,
    fallback: Arc<dyn SecretBackend>,
}

impl SecretStore {
    /// System configuration: OS keychain with `<data>/secrets/` as fallback.
    pub fn system(fallback_dir: impl Into<PathBuf>) -> Self {
        Self::new(
            Arc::new(KeyringBackend),
            Arc::new(FileBackend::new(fallback_dir)),
        )
    }

    pub fn new(primary: Arc<dyn SecretBackend>, fallback: Arc<dyn SecretBackend>) -> Self {
        Self { primary, fallback }
    }

    pub fn set(&self, account_id: &str, secret: &str) -> AppResult<()> {
        match self.primary.set(account_id, secret) {
            Ok(()) => {
                // Drop a stale fallback copy so the secret exists in one place only.
                if let Err(error) = self.fallback.delete(account_id) {
                    tracing::warn!(%error, "failed to remove a stale fallback secret");
                }
                Ok(())
            }
            Err(primary_error) => {
                tracing::warn!(
                    %primary_error,
                    "OS keychain is unavailable; storing account credentials in the restricted fallback file"
                );
                self.fallback.set(account_id, secret).map_err(|fallback_error| {
                    AppError::Other(format!(
                        "Failed to store the account credentials: OS keychain error ({primary_error}); fallback file error ({fallback_error})"
                    ))
                })
            }
        }
    }

    pub fn get(&self, account_id: &str) -> AppResult<Option<String>> {
        match self.primary.get(account_id) {
            Ok(Some(secret)) => Ok(Some(secret)),
            Ok(None) => self.fallback.get(account_id).map_err(|error| {
                AppError::Other(format!(
                    "Failed to read the saved account credentials: {error}"
                ))
            }),
            Err(primary_error) => {
                tracing::warn!(%primary_error, "OS keychain is unavailable; reading from the fallback secrets file");
                self.fallback.get(account_id).map_err(|fallback_error| {
                    AppError::Other(format!(
                        "Failed to read the saved account credentials: OS keychain error ({primary_error}); fallback file error ({fallback_error})"
                    ))
                })
            }
        }
    }

    pub fn delete(&self, account_id: &str) -> AppResult<()> {
        let primary_result = self.primary.delete(account_id);
        let fallback_result = self.fallback.delete(account_id);

        if let Err(error) = primary_result {
            // Keychain may simply be unavailable on this machine; the fallback
            // deletion is what matters then.
            tracing::warn!(%error, "OS keychain entry could not be removed");
        }
        fallback_result.map_err(|error| {
            AppError::Other(format!(
                "Failed to remove the saved account credentials: {error}"
            ))
        })
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// In-memory secret backend for tests.
    #[derive(Default)]
    pub struct MemoryBackend {
        values: Mutex<HashMap<String, String>>,
    }

    impl MemoryBackend {
        pub fn contains(&self, account_id: &str) -> bool {
            self.values.lock().expect("lock").contains_key(account_id)
        }
    }

    impl SecretBackend for MemoryBackend {
        fn set(&self, account_id: &str, secret: &str) -> Result<(), String> {
            self.values
                .lock()
                .expect("lock")
                .insert(account_id.to_owned(), secret.to_owned());
            Ok(())
        }

        fn get(&self, account_id: &str) -> Result<Option<String>, String> {
            Ok(self.values.lock().expect("lock").get(account_id).cloned())
        }

        fn delete(&self, account_id: &str) -> Result<(), String> {
            self.values.lock().expect("lock").remove(account_id);
            Ok(())
        }
    }

    /// Secret backend that always fails, like a machine without a keychain.
    pub struct FailingBackend;

    impl SecretBackend for FailingBackend {
        fn set(&self, _account_id: &str, _secret: &str) -> Result<(), String> {
            Err("keychain unavailable".to_owned())
        }

        fn get(&self, _account_id: &str) -> Result<Option<String>, String> {
            Err("keychain unavailable".to_owned())
        }

        fn delete(&self, _account_id: &str) -> Result<(), String> {
            Err("keychain unavailable".to_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{FailingBackend, MemoryBackend};
    use super::*;
    use crate::core::accounts::AccountType;

    fn sample_account(name: &str) -> Account {
        Account {
            id: Uuid::new_v4(),
            kind: AccountType::ElyBy,
            username: name.to_owned(),
            uuid: "5627dd98-e6be-3c21-b8a8-e92344183641".to_owned(),
            skin_url: None,
            created_at: 1,
            last_used_at: None,
        }
    }

    #[test]
    fn account_store_persists_accounts_and_repairs_the_active_id() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("accounts.json");
        let store = AccountStore::load(&path);
        assert_eq!(store.snapshot(), AccountsFile::default());

        let first = sample_account("Steve");
        let second = sample_account("Alex");
        store
            .modify(|file| {
                file.accounts.push(first.clone());
                file.accounts.push(second.clone());
                file.active_account_id = Some(second.id);
            })
            .expect("saved");

        let reloaded = AccountStore::load(&path);
        assert_eq!(
            reloaded.snapshot().accounts,
            vec![first.clone(), second.clone()]
        );
        assert_eq!(reloaded.snapshot().active_account_id, Some(second.id));

        // Removing the active account makes sanitize fall back to the first one.
        let file = reloaded
            .modify(|file| file.accounts.retain(|account| account.id != second.id))
            .expect("removed");
        assert_eq!(file.active_account_id, Some(first.id));

        let raw = std::fs::read_to_string(&path).expect("read accounts.json");
        assert!(raw.contains("activeAccountId"));
        assert!(!raw.contains("accessToken") && !raw.contains("refreshToken"));
    }

    #[test]
    fn corrupt_accounts_file_is_backed_up() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("accounts.json");
        std::fs::write(&path, "{ not json").expect("write corrupt file");

        let store = AccountStore::load(&path);

        assert_eq!(store.snapshot(), AccountsFile::default());
        assert!(dir.path().join("accounts.json.bak").is_file());
    }

    #[test]
    fn file_backend_roundtrip_and_delete() {
        let dir = tempfile::tempdir().expect("temp dir");
        let backend = FileBackend::new(dir.path().join("secrets"));

        assert_eq!(backend.get("abc").expect("get missing"), None);
        backend.set("abc", "{\"token\":\"secret\"}").expect("set");
        assert_eq!(
            backend.get("abc").expect("get"),
            Some("{\"token\":\"secret\"}".to_owned())
        );
        assert!(dir.path().join("secrets").join("abc.json").is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("secrets").join("abc.json"))
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(
                mode, 0o600,
                "fallback secrets must only be readable by the owner"
            );
        }

        backend.delete("abc").expect("delete");
        assert_eq!(backend.get("abc").expect("get after delete"), None);
        backend
            .delete("abc")
            .expect("deleting a missing secret is fine");
    }

    #[test]
    fn secrets_prefer_the_keychain_and_clean_up_stale_fallback_copies() {
        let dir = tempfile::tempdir().expect("temp dir");
        let primary = Arc::new(MemoryBackend::default());
        let fallback = FileBackend::new(dir.path().join("secrets"));
        let store = SecretStore::new(primary.clone(), Arc::new(fallback));

        store.set("account-1", "top-secret").expect("stored");
        assert_eq!(
            primary.get("account-1").expect("primary"),
            Some("top-secret".to_owned())
        );
        assert_eq!(
            store.get("account-1").expect("read"),
            Some("top-secret".to_owned())
        );
        // Nothing was written to the fallback file.
        assert!(!dir.path().join("secrets").join("account-1.json").exists());

        store.delete("account-1").expect("deleted");
        assert!(!primary.contains("account-1"));
        assert_eq!(store.get("account-1").expect("read after delete"), None);
    }

    #[test]
    fn secrets_fall_back_to_the_restricted_file_when_the_keychain_fails() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = SecretStore::new(
            Arc::new(FailingBackend),
            Arc::new(FileBackend::new(dir.path().join("secrets"))),
        );

        store
            .set("account-2", "fallback-secret")
            .expect("stored via fallback");
        assert!(dir.path().join("secrets").join("account-2.json").is_file());
        assert_eq!(
            store.get("account-2").expect("read"),
            Some("fallback-secret".to_owned())
        );

        store.delete("account-2").expect("deleted");
        assert_eq!(store.get("account-2").expect("read after delete"), None);
        assert!(!dir.path().join("secrets").join("account-2.json").exists());
    }

    #[test]
    fn secrets_report_a_clear_error_when_both_backends_fail() {
        struct FailingFallback;
        impl SecretBackend for FailingFallback {
            fn set(&self, _account_id: &str, _secret: &str) -> Result<(), String> {
                Err("disk is read-only".to_owned())
            }
            fn get(&self, _account_id: &str) -> Result<Option<String>, String> {
                Err("disk is read-only".to_owned())
            }
            fn delete(&self, _account_id: &str) -> Result<(), String> {
                Err("disk is read-only".to_owned())
            }
        }

        let store = SecretStore::new(Arc::new(FailingBackend), Arc::new(FailingFallback));
        let error = store
            .set("account-3", "x")
            .expect_err("must fail")
            .to_string();
        assert!(
            error.contains("keychain unavailable"),
            "unexpected: {error}"
        );
        assert!(error.contains("disk is read-only"), "unexpected: {error}");
        assert!(store.get("account-3").is_err());
        assert!(store.delete("account-3").is_err());
    }

    #[test]
    fn fallback_copy_is_removed_once_the_keychain_accepts_the_secret() {
        let dir = tempfile::tempdir().expect("temp dir");
        let fallback = FileBackend::new(dir.path().join("secrets"));
        // Simulate a stale fallback entry from a time the keychain was unavailable.
        fallback.set("account-4", "old").expect("seed fallback");
        let store = SecretStore::new(
            Arc::new(MemoryBackend::default()),
            Arc::new(FileBackend::new(dir.path().join("secrets"))),
        );

        store.set("account-4", "fresh").expect("stored in keychain");

        assert!(!dir.path().join("secrets").join("account-4.json").exists());
        assert_eq!(
            store.get("account-4").expect("read"),
            Some("fresh".to_owned())
        );
    }

    #[test]
    #[ignore = "touches the OS keychain (Windows Credential Manager); run explicitly"]
    fn keyring_roundtrip_on_the_os_backend() {
        let account_id = Uuid::new_v4().to_string();
        let backend = KeyringBackend;
        let secret = r#"{"kind":"elyby","accessToken":"live-keyring-check"}"#;

        backend.set(&account_id, secret).expect("keychain set");
        assert_eq!(
            backend.get(&account_id).expect("keychain get").as_deref(),
            Some(secret),
            "the OS keychain must round-trip the stored secret"
        );
        backend.delete(&account_id).expect("keychain delete");
        assert_eq!(
            backend.get(&account_id).expect("keychain get after delete"),
            None
        );
    }
}
