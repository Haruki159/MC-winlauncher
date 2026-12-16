//! Account management: Microsoft (device code flow), Ely.by (Yggdrasil) and
//! local offline accounts.
//!
//! Public account metadata lives in `accounts.json`; tokens are stored in the
//! OS keychain (or a restricted fallback file) and are never exposed to the
//! frontend or the logs. Offline accounts have no secret at all: their UUID is
//! the standard vanilla `OfflinePlayer:<name>` (UUID v3, MD5) value.

pub mod elyby;
pub mod injector;
pub mod microsoft;
pub mod store;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use elyby::{ElyByAuth, ElyByProfile, ElyBySession};
pub use injector::AuthlibInjector;
pub use microsoft::{DeviceCodeInfo, MicrosoftAuth, MicrosoftEndpoints, MicrosoftProfile};
pub use store::{AccountStore, AccountsFile, SecretStore};

use crate::core::events::EventSink;
use crate::core::launch::{offline_uuid, JvmInjector, LaunchAccount};
use crate::core::paths::AppPaths;
use crate::core::util::now_ms;
use crate::error::{AppError, AppResult};

/// Microsoft Minecraft tokens are refreshed this long before they expire.
const TOKEN_REFRESH_MARGIN_MS: u64 = 5 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountType {
    Microsoft,
    ElyBy,
    /// Local offline-mode profile: no session, standard `OfflinePlayer` UUID.
    Offline,
}

/// Public account metadata. Never contains tokens or passwords.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: Uuid,
    #[serde(rename = "type")]
    pub kind: AccountType,
    /// Minecraft profile name.
    pub username: String,
    /// Minecraft UUID in dashed form.
    pub uuid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_url: Option<String>,
    pub created_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<u64>,
}

/// OAuth tokens for one account. Kept out of the UI and logs; Debug output is
/// redacted so a stray `{:?}` can never leak tokens.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum AccountSecret {
    #[serde(rename = "microsoft")]
    Microsoft(MicrosoftSecret),
    #[serde(rename = "elyby")]
    ElyBy(ElyBySecret),
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicrosoftSecret {
    /// OAuth refresh token used to renew the session.
    pub ms_refresh_token: String,
    /// Minecraft services access token used at launch.
    pub mc_access_token: String,
    /// Epoch milliseconds when `mc_access_token` expires.
    pub mc_expires_at: u64,
    /// Xbox user hash (`xuid` launch argument).
    pub xuid: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElyBySecret {
    pub access_token: String,
    pub client_token: String,
}

impl fmt::Debug for AccountSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Microsoft(_) => formatter.write_str("AccountSecret::Microsoft(..redacted..)"),
            Self::ElyBy(_) => formatter.write_str("AccountSecret::ElyBy(..redacted..)"),
        }
    }
}

impl fmt::Debug for MicrosoftSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("MicrosoftSecret(..redacted..)")
    }
}

impl fmt::Debug for ElyBySecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ElyBySecret(..redacted..)")
    }
}

/// Broadcast on `launcher://accounts-changed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsSnapshot {
    pub accounts: Vec<Account>,
    pub active_account_id: Option<Uuid>,
}

/// Everything the launch command needs to start the game with an account.
#[derive(Debug, Clone)]
pub struct LaunchCredentials {
    pub account: LaunchAccount,
    /// Set for Ely.by accounts: authlib-injector JVM agent + prefetched metadata.
    pub injector: Option<JvmInjector>,
}

struct PendingMicrosoftLogin {
    device_code: String,
    interval: Duration,
    expires_at_ms: u64,
    cancelled: Arc<AtomicBool>,
    id: Uuid,
}

/// Account store and authentication orchestrator.
pub struct Accounts {
    store: AccountStore,
    secrets: SecretStore,
    microsoft: MicrosoftAuth,
    elyby: ElyByAuth,
    injector: AuthlibInjector,
    events: Arc<dyn EventSink>,
    pending_microsoft: Mutex<Option<PendingMicrosoftLogin>>,
}

impl Accounts {
    /// Builds the production account service backed by the app data directory.
    pub fn new(paths: &AppPaths, events: Arc<dyn EventSink>) -> Self {
        Self {
            store: AccountStore::load(paths.accounts_file()),
            secrets: SecretStore::system(paths.secrets_dir()),
            microsoft: MicrosoftAuth::new(),
            elyby: ElyByAuth::default(),
            injector: AuthlibInjector::new(paths.authlib_injector_dir()),
            events,
            pending_microsoft: Mutex::new(None),
        }
    }

    /// Advanced constructor used by tests to inject endpoints and storage.
    pub fn with_components(
        store: AccountStore,
        secrets: SecretStore,
        microsoft: MicrosoftAuth,
        elyby: ElyByAuth,
        injector: AuthlibInjector,
        events: Arc<dyn EventSink>,
    ) -> Self {
        Self {
            store,
            secrets,
            microsoft,
            elyby,
            injector,
            events,
            pending_microsoft: Mutex::new(None),
        }
    }

    fn lock_pending(&self) -> MutexGuard<'_, Option<PendingMicrosoftLogin>> {
        self.pending_microsoft
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn emit_snapshot(&self) -> AccountsSnapshot {
        let snapshot = self.snapshot();
        self.events.accounts_changed(&snapshot);
        snapshot
    }

    pub fn snapshot(&self) -> AccountsSnapshot {
        let file = self.store.snapshot();
        AccountsSnapshot {
            accounts: file.accounts,
            active_account_id: file.active_account_id,
        }
    }

    pub fn active_account(&self) -> Option<Account> {
        let file = self.store.snapshot();
        file.active_account_id.and_then(|id| {
            file.accounts
                .iter()
                .find(|account| account.id == id)
                .cloned()
        })
    }

    pub fn set_active(&self, id: Option<Uuid>) -> AppResult<AccountsSnapshot> {
        if let Some(id) = id {
            if !self
                .store
                .snapshot()
                .accounts
                .iter()
                .any(|account| account.id == id)
            {
                return Err(AppError::not_found(format!("account {id} was not found")));
            }
        }
        let file = self.store.modify(|file| {
            file.active_account_id = id;
            if let Some(active) = id {
                if let Some(account) = file
                    .accounts
                    .iter_mut()
                    .find(|account| account.id == active)
                {
                    account.last_used_at = Some(now_ms());
                }
            }
        })?;
        let snapshot = AccountsSnapshot {
            accounts: file.accounts,
            active_account_id: file.active_account_id,
        };
        self.events.accounts_changed(&snapshot);
        Ok(snapshot)
    }

    pub fn remove_account(&self, id: Uuid) -> AppResult<AccountsSnapshot> {
        let kind = self
            .store
            .snapshot()
            .accounts
            .iter()
            .find(|account| account.id == id)
            .map(|account| account.kind)
            .ok_or_else(|| AppError::not_found(format!("account {id} was not found")))?;
        // Offline accounts have no stored secret; for the others remove it
        // first so nothing is orphaned if this fails.
        if kind != AccountType::Offline {
            self.secrets.delete(&id.to_string())?;
        }

        let file = self.store.modify(|file| {
            file.accounts.retain(|account| account.id != id);
            if file.active_account_id == Some(id) {
                file.active_account_id = file.accounts.first().map(|account| account.id);
            }
        })?;
        let snapshot = AccountsSnapshot {
            accounts: file.accounts,
            active_account_id: file.active_account_id,
        };
        self.events.accounts_changed(&snapshot);
        Ok(snapshot)
    }

    // -----------------------------------------------------------------
    // Microsoft Device Code Flow
    // -----------------------------------------------------------------

    /// Starts the device code flow and stores the pending login state.
    pub async fn start_microsoft_login(&self) -> AppResult<DeviceCodeInfo> {
        let response = self.microsoft.start_device_code().await?;
        let pending = PendingMicrosoftLogin {
            device_code: response.device_code.clone(),
            interval: Duration::from_secs(response.interval.clamp(1, 60)),
            expires_at_ms: now_ms().saturating_add(response.expires_in.saturating_mul(1000)),
            cancelled: Arc::new(AtomicBool::new(false)),
            id: Uuid::new_v4(),
        };
        *self.lock_pending() = Some(pending);

        Ok(DeviceCodeInfo {
            user_code: response.user_code,
            verification_uri: response.verification_uri,
            expires_in: response.expires_in,
            interval: response.interval,
            message: response.message,
        })
    }

    pub fn cancel_microsoft_login(&self) {
        if let Some(pending) = self.lock_pending().as_ref() {
            pending.cancelled.store(true, Ordering::SeqCst);
        }
    }

    /// Polls the token endpoint until the user finishes signing in, then runs
    /// the Xbox Live → XSTS → Minecraft chain and stores the new account.
    pub async fn complete_microsoft_login(&self) -> AppResult<Account> {
        let (pending_id, device_code, interval, expires_at_ms, cancelled) = {
            let guard = self.lock_pending();
            let pending = guard.as_ref().ok_or_else(|| {
                AppError::auth("No Microsoft sign-in is in progress. Start it again.")
            })?;
            (
                pending.id,
                pending.device_code.clone(),
                pending.interval,
                pending.expires_at_ms,
                pending.cancelled.clone(),
            )
        };

        let result = self
            .poll_and_finish_microsoft(device_code, interval, expires_at_ms, &cancelled)
            .await;
        {
            let mut guard = self.lock_pending();
            if guard
                .as_ref()
                .is_some_and(|pending| pending.id == pending_id)
            {
                *guard = None;
            }
        }

        let (profile, secret) = result?;
        let account = self.upsert_account(
            AccountType::Microsoft,
            &profile.name,
            &profile.uuid_undashed,
            profile.skin_url,
            Some(&AccountSecret::Microsoft(secret)),
        )?;
        self.emit_snapshot();
        Ok(account)
    }

    async fn poll_and_finish_microsoft(
        &self,
        device_code: String,
        interval: Duration,
        expires_at_ms: u64,
        cancelled: &AtomicBool,
    ) -> AppResult<(MicrosoftProfile, MicrosoftSecret)> {
        let mut interval = interval.max(Duration::from_secs(1));
        let tokens = loop {
            sleep_cancellable(interval, cancelled).await?;
            if now_ms() >= expires_at_ms {
                return Err(AppError::auth(
                    "The Microsoft sign-in code expired. Start the sign-in again.",
                ));
            }
            match self.microsoft.poll_device_token(&device_code).await? {
                microsoft::DeviceTokenPoll::Pending => continue,
                microsoft::DeviceTokenPoll::SlowDown => {
                    interval = (interval + Duration::from_secs(5)).min(Duration::from_secs(60));
                    continue;
                }
                microsoft::DeviceTokenPoll::Tokens(tokens) => break tokens,
            }
        };

        let login = self.microsoft.login_minecraft(&tokens.access_token).await?;
        let profile = self.microsoft.fetch_profile(&login.access_token).await?;
        let secret = MicrosoftSecret {
            ms_refresh_token: tokens.refresh_token.unwrap_or_default(),
            mc_access_token: login.access_token,
            mc_expires_at: now_ms().saturating_add(login.expires_in.saturating_mul(1000)),
            xuid: login.uhs,
        };
        Ok((profile, secret))
    }

    // -----------------------------------------------------------------
    // Ely.by
    // -----------------------------------------------------------------

    pub async fn login_elyby(&self, username: &str, password: &str) -> AppResult<Account> {
        let login = username.trim();
        if login.is_empty() {
            return Err(AppError::auth("Enter your Ely.by username or email."));
        }
        if password.trim().is_empty() {
            return Err(AppError::auth("Enter your Ely.by password."));
        }

        let session = self.elyby.authenticate(login, password).await?;
        let profile = self.pick_elyby_profile(&session).await?;

        let account = self.upsert_account(
            AccountType::ElyBy,
            &profile.name,
            &profile.id,
            None,
            Some(&AccountSecret::ElyBy(ElyBySecret {
                access_token: session.access_token,
                client_token: session.client_token,
            })),
        )?;
        self.emit_snapshot();
        Ok(account)
    }

    /// Resolves the profile: the selected one, or (when login returned several
    /// profiles) the first one confirmed through the refresh endpoint.
    async fn pick_elyby_profile(&self, session: &ElyBySession) -> AppResult<ElyByProfile> {
        if let Some(profile) = &session.selected_profile {
            return Ok(profile.clone());
        }
        let Some(first) = session.available_profiles.first() else {
            return Err(AppError::auth(
                "This Ely.by account has no Minecraft profile.",
            ));
        };
        if session.available_profiles.len() == 1 {
            return Ok(first.clone());
        }
        // Multiple profiles: select the first one via the Yggdrasil refresh.
        let refreshed = self
            .elyby
            .refresh(
                &session.access_token,
                &session.client_token,
                Some(&first.id),
            )
            .await?;
        refreshed
            .selected_profile
            .ok_or_else(|| AppError::auth("Ely.by did not confirm the selected profile."))
    }

    // -----------------------------------------------------------------
    // Offline (local) accounts
    // -----------------------------------------------------------------

    /// Adds a local offline-mode account and makes it active. The UUID is the
    /// standard Minecraft offline UUID (UUID v3 of `OfflinePlayer:<name>`), so
    /// single-player worlds and offline-mode servers recognise the profile.
    /// No secret is stored; re-adding the same nickname updates the entry.
    pub fn add_offline_account(&self, username: &str) -> AppResult<Account> {
        let name = validate_offline_username(username)?;
        let uuid = offline_uuid(&name);
        let account = self.upsert_account(AccountType::Offline, &name, &uuid, None, None)?;
        self.emit_snapshot();
        Ok(account)
    }

    // -----------------------------------------------------------------
    // Token refresh
    // -----------------------------------------------------------------

    pub async fn refresh_account(&self, id: Uuid) -> AppResult<Account> {
        let account = self
            .store
            .snapshot()
            .accounts
            .into_iter()
            .find(|account| account.id == id)
            .ok_or_else(|| AppError::not_found(format!("account {id} was not found")))?;

        let updated = match account.kind {
            AccountType::Microsoft => self.refresh_microsoft_account(&account).await?,
            AccountType::ElyBy => self.refresh_elyby_account(&account).await?,
            AccountType::Offline => {
                return Err(AppError::auth(
                    "Offline accounts have no session to refresh.",
                ));
            }
        };

        self.emit_snapshot();
        Ok(updated)
    }

    async fn refresh_microsoft_account(&self, account: &Account) -> AppResult<Account> {
        let AccountSecret::Microsoft(secret) =
            self.load_secret(&account.id, AccountType::Microsoft)?
        else {
            return Err(AppError::auth(
                "Saved credentials do not match the account type.",
            ));
        };
        let tokens = self
            .microsoft
            .refresh_tokens(&secret.ms_refresh_token)
            .await?;
        let refresh_token = tokens
            .refresh_token
            .unwrap_or_else(|| secret.ms_refresh_token.clone());
        let (profile, new_secret) = self
            .complete_microsoft_chain(&tokens.access_token, refresh_token)
            .await?;
        self.save_secret(&account.id, &AccountSecret::Microsoft(new_secret))?;
        self.update_account_profile(
            account.id,
            &profile.name,
            &profile.uuid_undashed,
            profile.skin_url,
        )
    }

    async fn refresh_elyby_account(&self, account: &Account) -> AppResult<Account> {
        let AccountSecret::ElyBy(secret) = self.load_secret(&account.id, AccountType::ElyBy)?
        else {
            return Err(AppError::auth(
                "Saved credentials do not match the account type.",
            ));
        };
        let session = self
            .elyby
            .refresh(&secret.access_token, &secret.client_token, None)
            .await?;
        let profile = self.pick_elyby_profile(&session).await?;
        self.save_secret(
            &account.id,
            &AccountSecret::ElyBy(ElyBySecret {
                access_token: session.access_token,
                client_token: session.client_token,
            }),
        )?;
        self.update_account_profile(
            account.id,
            &profile.name,
            &profile.id,
            account.skin_url.clone(),
        )
    }

    // -----------------------------------------------------------------
    // Launch credentials
    // -----------------------------------------------------------------

    /// Resolves fresh launch data for the active account. Microsoft tokens are
    /// refreshed when expired; Ely.by credentials are validated and refreshed,
    /// and the authlib-injector agent arguments are prepared.
    pub async fn resolve_launch_credentials(&self) -> AppResult<LaunchCredentials> {
        let account = self.active_account().ok_or_else(|| {
            AppError::auth("No account is selected. Add an account on the Accounts tab to play.")
        })?;

        let credentials = match account.kind {
            AccountType::Microsoft => {
                let AccountSecret::Microsoft(mut secret) =
                    self.load_secret(&account.id, AccountType::Microsoft)?
                else {
                    return Err(AppError::auth(
                        "Saved credentials do not match the account type.",
                    ));
                };

                if now_ms().saturating_add(TOKEN_REFRESH_MARGIN_MS) >= secret.mc_expires_at {
                    let tokens = self
                        .microsoft
                        .refresh_tokens(&secret.ms_refresh_token)
                        .await?;
                    let refresh_token = tokens
                        .refresh_token
                        .unwrap_or_else(|| secret.ms_refresh_token.clone());
                    let (profile, new_secret) = self
                        .complete_microsoft_chain(&tokens.access_token, refresh_token)
                        .await?;
                    self.save_secret(&account.id, &AccountSecret::Microsoft(new_secret.clone()))?;
                    let _ = self.update_account_profile(
                        account.id,
                        &profile.name,
                        &profile.uuid_undashed,
                        profile.skin_url,
                    )?;
                    secret = new_secret;
                }

                LaunchCredentials {
                    account: LaunchAccount {
                        username: account.username,
                        uuid: account.uuid,
                        access_token: secret.mc_access_token,
                        user_type: "msa".to_owned(),
                        xuid: Some(secret.xuid),
                        client_id: None,
                    },
                    injector: None,
                }
            }
            AccountType::ElyBy => {
                let AccountSecret::ElyBy(secret) =
                    self.load_secret(&account.id, AccountType::ElyBy)?
                else {
                    return Err(AppError::auth(
                        "Saved credentials do not match the account type.",
                    ));
                };

                let mut username = account.username.clone();
                let mut uuid = account.uuid.clone();
                let mut secret = secret;

                if !self
                    .elyby
                    .validate(&secret.access_token, &secret.client_token)
                    .await?
                {
                    let session = self
                        .elyby
                        .refresh(&secret.access_token, &secret.client_token, None)
                        .await?;
                    let profile = self.pick_elyby_profile(&session).await?;
                    secret = ElyBySecret {
                        access_token: session.access_token,
                        client_token: session.client_token,
                    };
                    self.save_secret(&account.id, &AccountSecret::ElyBy(secret.clone()))?;
                    username = profile.name.clone();
                    uuid = profile.id.clone();
                    let _ = self.update_account_profile(
                        account.id,
                        &profile.name,
                        &profile.id,
                        account.skin_url.clone(),
                    )?;
                }

                let injector = self.injector.prepare().await?;
                LaunchCredentials {
                    account: LaunchAccount {
                        username,
                        uuid,
                        access_token: secret.access_token,
                        user_type: "mojang".to_owned(),
                        xuid: None,
                        client_id: None,
                    },
                    injector: Some(injector),
                }
            }
            AccountType::Offline => LaunchCredentials {
                account: LaunchAccount {
                    username: account.username.clone(),
                    uuid: account.uuid.clone(),
                    // Vanilla ignores the token in offline mode; `0` and
                    // `legacy` are the conventional placeholder values.
                    access_token: "0".to_owned(),
                    user_type: "legacy".to_owned(),
                    xuid: None,
                    client_id: None,
                },
                injector: None,
            },
        };

        self.touch_last_used(account.id);
        Ok(credentials)
    }

    // -----------------------------------------------------------------
    // Internals
    // -----------------------------------------------------------------

    async fn complete_microsoft_chain(
        &self,
        ms_access_token: &str,
        ms_refresh_token: String,
    ) -> AppResult<(MicrosoftProfile, MicrosoftSecret)> {
        let login = self.microsoft.login_minecraft(ms_access_token).await?;
        let profile = self.microsoft.fetch_profile(&login.access_token).await?;
        let secret = MicrosoftSecret {
            ms_refresh_token,
            mc_access_token: login.access_token,
            mc_expires_at: now_ms().saturating_add(login.expires_in.saturating_mul(1000)),
            xuid: login.uhs,
        };
        Ok((profile, secret))
    }

    fn save_secret(&self, id: &Uuid, secret: &AccountSecret) -> AppResult<()> {
        let serialized = serde_json::to_string(secret)?;
        self.secrets.set(&id.to_string(), &serialized)
    }

    fn load_secret(&self, id: &Uuid, kind: AccountType) -> AppResult<AccountSecret> {
        let raw = self
            .secrets
            .get(&id.to_string())?
            .ok_or_else(|| {
                AppError::auth(
                    "Saved credentials for this account are missing. Sign in again on the Accounts tab.",
                )
            })?;
        let secret: AccountSecret = serde_json::from_str(&raw).map_err(|_| {
            AppError::auth(
                "Saved credentials for this account are corrupted. Sign in again on the Accounts tab.",
            )
        })?;
        match (kind, &secret) {
            (AccountType::Microsoft, AccountSecret::Microsoft(_))
            | (AccountType::ElyBy, AccountSecret::ElyBy(_)) => Ok(secret),
            _ => Err(AppError::auth(
                "Saved credentials do not match the account type. Sign in again.",
            )),
        }
    }

    fn touch_last_used(&self, id: Uuid) {
        let result = self.store.modify(|file| {
            if let Some(account) = file.accounts.iter_mut().find(|account| account.id == id) {
                account.last_used_at = Some(now_ms());
            }
        });
        match result {
            Ok(file) => {
                let snapshot = AccountsSnapshot {
                    accounts: file.accounts,
                    active_account_id: file.active_account_id,
                };
                self.events.accounts_changed(&snapshot);
            }
            Err(error) => tracing::warn!(%error, "failed to update the account's last-used time"),
        }
    }

    /// Inserts a new account or updates the existing one with the same provider
    /// and Minecraft UUID, and makes it active.
    fn upsert_account(
        &self,
        kind: AccountType,
        username: &str,
        uuid_raw: &str,
        skin_url: Option<String>,
        secret: Option<&AccountSecret>,
    ) -> AppResult<Account> {
        let uuid = format_uuid(uuid_raw)?;
        let now = now_ms();
        let existing = self
            .store
            .snapshot()
            .accounts
            .into_iter()
            .find(|account| account.kind == kind && account.uuid.eq_ignore_ascii_case(&uuid));
        let id = existing
            .as_ref()
            .map(|account| account.id)
            .unwrap_or_else(Uuid::new_v4);

        // Offline accounts carry no secret at all; only online providers store
        // session tokens.
        if let Some(secret) = secret {
            self.save_secret(&id, secret)?;
        }

        let account = Account {
            id,
            kind,
            username: username.to_owned(),
            uuid,
            skin_url,
            created_at: existing
                .as_ref()
                .map(|account| account.created_at)
                .unwrap_or(now),
            last_used_at: Some(now),
        };
        self.store.modify(|file| {
            if let Some(slot) = file.accounts.iter_mut().find(|account| account.id == id) {
                *slot = account.clone();
            } else {
                file.accounts.push(account.clone());
            }
            file.active_account_id = Some(id);
        })?;
        Ok(account)
    }

    fn update_account_profile(
        &self,
        id: Uuid,
        username: &str,
        uuid_raw: &str,
        skin_url: Option<String>,
    ) -> AppResult<Account> {
        let uuid = format_uuid(uuid_raw)?;
        let file = self.store.modify(|file| {
            if let Some(account) = file.accounts.iter_mut().find(|account| account.id == id) {
                account.username = username.to_owned();
                account.uuid = uuid;
                account.skin_url = skin_url;
            }
        })?;
        file.accounts
            .into_iter()
            .find(|account| account.id == id)
            .ok_or_else(|| AppError::not_found(format!("account {id} was not found")))
    }
}

/// Validates an offline nickname using the vanilla Minecraft rule: 3–16 ASCII
/// letters, digits or underscores (surrounding whitespace is trimmed).
pub fn validate_offline_username(raw: &str) -> AppResult<String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(AppError::invalid_input("Enter an offline nickname."));
    }
    if !(3..=16).contains(&name.len())
        || !name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
    {
        return Err(AppError::invalid_input(
            "Offline nickname must be 3–16 characters: Latin letters, digits or underscore.",
        ));
    }
    Ok(name.to_owned())
}

/// Formats a 32-hex-digit UUID as `8-4-4-4-12` lowercase; already dashed input
/// is normalized too.
pub fn format_uuid(raw: &str) -> AppResult<String> {
    let hex: String = raw
        .chars()
        .filter(|character| *character != '-')
        .collect::<String>()
        .to_ascii_lowercase();
    if hex.len() != 32 || !hex.chars().all(|character| character.is_ascii_hexdigit()) {
        return Err(AppError::auth(format!(
            "Unexpected Minecraft UUID format: {raw}"
        )));
    }
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

async fn sleep_cancellable(total: Duration, cancelled: &AtomicBool) -> AppResult<()> {
    let step = Duration::from_millis(200);
    let mut remaining = total;
    loop {
        if cancelled.load(Ordering::SeqCst) {
            return Err(AppError::auth("Microsoft sign-in was cancelled."));
        }
        if remaining.is_zero() {
            return Ok(());
        }
        let chunk = remaining.min(step);
        tokio::time::sleep(chunk).await;
        remaining = remaining.saturating_sub(chunk);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::accounts::store::test_support::{FailingBackend, MemoryBackend};
    use crate::core::accounts::store::SecretBackend;
    use crate::core::events::{EventSink, GameLogEvent, GameStatusEvent, ProgressUpdate};
    use crate::core::instances::Instance;
    use crate::core::settings::Settings;
    use crate::core::test_support::{spawn_file_server, spawn_scripted_server};
    use std::sync::Mutex as StdMutex;

    #[derive(Default)]
    struct RecordingSink {
        snapshots: StdMutex<Vec<AccountsSnapshot>>,
    }

    impl EventSink for RecordingSink {
        fn instances_changed(&self, _instances: &[Instance]) {}
        fn settings_changed(&self, _settings: &Settings) {}
        fn progress(&self, _update: &ProgressUpdate) {}
        fn game_status(&self, _status: &GameStatusEvent) {}
        fn game_log(&self, _log: &GameLogEvent) {}
        fn accounts_changed(&self, snapshot: &AccountsSnapshot) {
            self.snapshots.lock().expect("lock").push(snapshot.clone());
        }
    }

    #[test]
    fn formats_uuid_like_minecraft_expects() {
        assert_eq!(
            format_uuid("5627dd98e6be3c21b8a8e92344183641").expect("format"),
            "5627dd98-e6be-3c21-b8a8-e92344183641"
        );
        assert_eq!(
            format_uuid("5627DD98-E6BE-3C21-B8A8-E92344183641").expect("format"),
            "5627dd98-e6be-3c21-b8a8-e92344183641"
        );
        assert!(format_uuid("nope").is_err());
        assert!(format_uuid("1234").is_err());
    }

    #[test]
    fn secrets_debug_is_redacted() {
        let secret = AccountSecret::ElyBy(ElyBySecret {
            access_token: "top-secret-token".into(),
            client_token: "client".into(),
        });
        let debug = format!("{secret:?}");
        assert!(!debug.contains("top-secret-token"));
        assert!(debug.contains("redacted"));
    }

    #[tokio::test]
    async fn elyby_login_creates_an_active_account_and_stores_secret() {
        let dir = tempfile::tempdir().expect("temp dir");
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            200,
            r#"{"accessToken":"ely-token-1","clientToken":"client-1","selectedProfile":{"id":"5627dd98e6be3c21b8a8e92344183641","name":"Steve"},"availableProfiles":[{"id":"5627dd98e6be3c21b8a8e92344183641","name":"Steve"}]}"#,
        );

        let primary = Arc::new(MemoryBackend::default());
        let sink = Arc::new(RecordingSink::default());
        let accounts = Accounts::with_components(
            AccountStore::load(dir.path().join("accounts.json")),
            SecretStore::new(primary.clone(), Arc::new(FailingBackend)),
            MicrosoftAuth::with_endpoints(MicrosoftEndpoints::default()).with_client_id("test"),
            ElyByAuth::with_base_url(server.base_url.clone()),
            AuthlibInjector::new(dir.path().join("aj")),
            sink.clone(),
        );

        let account = accounts
            .login_elyby("steve@example.com", "password")
            .await
            .expect("login");
        assert_eq!(account.kind, AccountType::ElyBy);
        assert_eq!(account.username, "Steve");
        assert_eq!(account.uuid, "5627dd98-e6be-3c21-b8a8-e92344183641");
        assert_eq!(accounts.snapshot().active_account_id, Some(account.id));
        assert!(
            primary.contains(&account.id.to_string()),
            "secret must be stored"
        );

        // A second login for the same Ely.by profile (same UUID + provider)
        // updates the existing account instead of creating a duplicate.
        let server2 = spawn_scripted_server(vec![]).await;
        server2.push(
            200,
            r#"{"accessToken":"ely-token-2","clientToken":"client-2","selectedProfile":{"id":"5627dd98e6be3c21b8a8e92344183641","name":"Steve"},"availableProfiles":[]}"#,
        );
        let store2 = AccountStore::load(dir.path().join("accounts.json"));
        let account2 = Accounts::with_components(
            store2,
            SecretStore::new(primary.clone(), Arc::new(FailingBackend)),
            MicrosoftAuth::new(),
            ElyByAuth::with_base_url(server2.base_url.clone()),
            AuthlibInjector::new(dir.path().join("aj")),
            Arc::new(RecordingSink::default()),
        )
        .login_elyby("steve@example.com", "password")
        .await
        .expect("login again");

        assert_eq!(
            account2.id, account.id,
            "same provider + UUID must not duplicate"
        );
        assert_eq!(account2.username, "Steve");
        assert_eq!(
            AccountStore::load(dir.path().join("accounts.json"))
                .snapshot()
                .accounts
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn resolve_launch_for_elyby_refreshes_invalid_tokens_and_injects_authlib_injector() {
        let dir = tempfile::tempdir().expect("temp dir");
        let jar_bytes = b"authlib-injector jar";
        let release = serde_json::json!({
            "version": "1.2.8",
            "download_url": "{{BASE}}/jar",
            "checksums": { "sha256": crate::core::util::sha256_hex(jar_bytes) }
        })
        .to_string();
        let metadata =
            serde_json::json!({ "meta": { "serverName": "Ely.by" }, "skinDomains": ["ely.by"] })
                .to_string();
        let files = spawn_file_server(&[
            ("/latest.json", release.as_bytes()),
            ("/jar", jar_bytes),
            ("/metadata", metadata.as_bytes()),
        ])
        .await;

        let elyby = spawn_scripted_server(vec![]).await;
        elyby.push(
            401,
            r#"{"error":"ForbiddenOperationException","errorMessage":"Invalid token."}"#,
        );
        elyby.push(
            200,
            r#"{"accessToken":"ely-fresh","clientToken":"client-1","selectedProfile":{"id":"5627dd98e6be3c21b8a8e92344183641","name":"Steve"}}"#,
        );

        let store = AccountStore::load(dir.path().join("accounts.json"));
        store
            .modify(|file| {
                file.accounts.push(Account {
                    id: Uuid::new_v4(),
                    kind: AccountType::ElyBy,
                    username: "OldName".into(),
                    uuid: "5627dd98-e6be-3c21-b8a8-e92344183641".into(),
                    skin_url: None,
                    created_at: 1,
                    last_used_at: None,
                });
                file.active_account_id = Some(file.accounts[0].id);
            })
            .expect("seed");
        let account_id = store.snapshot().accounts[0].id;
        let primary = Arc::new(MemoryBackend::default());
        let secret = serde_json::to_string(&AccountSecret::ElyBy(ElyBySecret {
            access_token: "old-token".into(),
            client_token: "client-1".into(),
        }))
        .expect("serialize");
        primary
            .set(&account_id.to_string(), &secret)
            .expect("seed secret");

        let accounts = Accounts::with_components(
            store,
            SecretStore::new(primary.clone(), Arc::new(FailingBackend)),
            MicrosoftAuth::new(),
            ElyByAuth::with_base_url(elyby.base_url.clone()),
            AuthlibInjector::with_urls(
                dir.path().join("aj"),
                format!("{}/latest.json", files.base_url),
                format!("{}/metadata", files.base_url),
                "ely.by",
            ),
            Arc::new(RecordingSink::default()),
        );

        let credentials = accounts
            .resolve_launch_credentials()
            .await
            .expect("resolve");

        assert_eq!(credentials.account.username, "Steve");
        assert_eq!(credentials.account.user_type, "mojang");
        assert_eq!(credentials.account.access_token, "ely-fresh");
        let injector = credentials.injector.expect("injector for Ely.by");
        assert_eq!(injector.api_root, "ely.by");
        assert!(injector.jar.is_file());

        // The refreshed secret was persisted.
        let stored = primary
            .get(&account_id.to_string())
            .expect("stored refresh");
        let restored: AccountSecret =
            serde_json::from_str(&stored.expect("present")).expect("valid secret");
        match restored {
            AccountSecret::ElyBy(secret) => assert_eq!(secret.access_token, "ely-fresh"),
            _ => panic!("expected ElyBy secret"),
        }
    }

    #[tokio::test]
    async fn microsoft_login_full_device_code_flow() {
        let dir = tempfile::tempdir().expect("temp dir");
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            200,
            r#"{"device_code":"dc-abc","user_code":"QWER-TYUI","verification_uri":"https://www.microsoft.com/link","expires_in":900,"interval":1}"#,
        );
        server.push(
            400,
            r#"{"error":"authorization_pending","error_description":"pending"}"#,
        );
        server.push(
            200,
            r#"{"access_token":"ms-oauth-token","refresh_token":"ms-refresh","expires_in":3600}"#,
        );
        server.push(
            200,
            r#"{"Token":"xbl-token","DisplayClaims":{"xui":[{"uhs":"xuid-1"}]}}"#,
        );
        server.push(
            200,
            r#"{"Token":"xsts-token","DisplayClaims":{"xui":[{"uhs":"xuid-1"}]}}"#,
        );
        server.push(
            200,
            r#"{"access_token":"mc-token-final","expires_in":86400}"#,
        );
        server.push(
            200,
            r#"{"id":"5627dd98e6be3c21b8a8e92344183641","name":"Steve","skins":[]}"#,
        );

        let primary = Arc::new(MemoryBackend::default());
        let endpoints = MicrosoftEndpoints {
            device_code: format!("{}/devicecode", server.base_url),
            token: format!("{}/token", server.base_url),
            xbox_user_authenticate: format!("{}/xbl", server.base_url),
            xsts_authorize: format!("{}/xsts", server.base_url),
            minecraft_login: format!("{}/mclogin", server.base_url),
            minecraft_profile: format!("{}/mcprofile", server.base_url),
        };
        let accounts = Accounts::with_components(
            AccountStore::load(dir.path().join("accounts.json")),
            SecretStore::new(primary.clone(), Arc::new(FailingBackend)),
            MicrosoftAuth::with_endpoints(endpoints).with_client_id("test-client"),
            ElyByAuth::default(),
            AuthlibInjector::new(dir.path().join("aj")),
            Arc::new(RecordingSink::default()),
        );

        let code = accounts.start_microsoft_login().await.expect("device code");
        assert_eq!(code.user_code, "QWER-TYUI");

        let started = std::time::Instant::now();
        let account = accounts.complete_microsoft_login().await.expect("login");
        assert!(
            started.elapsed().as_secs() >= 2,
            "polling must wait two intervals (pending then success)"
        );
        assert_eq!(account.kind, AccountType::Microsoft);
        assert_eq!(account.username, "Steve");
        assert_eq!(accounts.snapshot().active_account_id, Some(account.id));
        assert!(primary.contains(&account.id.to_string()));

        // Secret contains the Minecraft token and xuid for launch.
        let stored = primary
            .get(&account.id.to_string())
            .expect("stored")
            .expect("present");
        let restored: AccountSecret = serde_json::from_str(&stored).expect("valid secret");
        match restored {
            AccountSecret::Microsoft(secret) => {
                assert_eq!(secret.mc_access_token, "mc-token-final");
                assert_eq!(secret.ms_refresh_token, "ms-refresh");
                assert_eq!(secret.xuid, "xuid-1");
            }
            _ => panic!("expected Microsoft secret"),
        }
        assert_eq!(server.request_count(), 7);
    }

    #[tokio::test]
    async fn resolve_for_microsoft_refreshes_an_expired_minecraft_token() {
        let dir = tempfile::tempdir().expect("temp dir");
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            200,
            r#"{"access_token":"ms-oauth-new","refresh_token":"ms-refresh-new","expires_in":3600}"#,
        );
        server.push(
            200,
            r#"{"Token":"xbl-token","DisplayClaims":{"xui":[{"uhs":"xuid-9"}]}}"#,
        );
        server.push(
            200,
            r#"{"Token":"xsts-token","DisplayClaims":{"xui":[{"uhs":"xuid-9"}]}}"#,
        );
        server.push(
            200,
            r#"{"access_token":"mc-token-fresh","expires_in":86400}"#,
        );
        server.push(
            200,
            r#"{"id":"5627dd98e6be3c21b8a8e92344183641","name":"Steve"}"#,
        );

        let store = AccountStore::load(dir.path().join("accounts.json"));
        let account_id = Uuid::new_v4();
        store
            .modify(|file| {
                file.accounts.push(Account {
                    id: account_id,
                    kind: AccountType::Microsoft,
                    username: "Steve".into(),
                    uuid: "5627dd98-e6be-3c21-b8a8-e92344183641".into(),
                    skin_url: None,
                    created_at: 1,
                    last_used_at: None,
                });
                file.active_account_id = Some(account_id);
            })
            .expect("seed");

        let primary = Arc::new(MemoryBackend::default());
        let expired_secret = serde_json::to_string(&AccountSecret::Microsoft(MicrosoftSecret {
            ms_refresh_token: "ms-refresh-old".into(),
            mc_access_token: "mc-token-expired".into(),
            mc_expires_at: 1, // long expired
            xuid: "xuid-9".into(),
        }))
        .expect("serialize");
        primary
            .set(&account_id.to_string(), &expired_secret)
            .expect("seed");

        let endpoints = MicrosoftEndpoints {
            device_code: format!("{}/d", server.base_url),
            token: format!("{}/token", server.base_url),
            xbox_user_authenticate: format!("{}/xbl", server.base_url),
            xsts_authorize: format!("{}/xsts", server.base_url),
            minecraft_login: format!("{}/mclogin", server.base_url),
            minecraft_profile: format!("{}/mcprofile", server.base_url),
        };
        let accounts = Accounts::with_components(
            store,
            SecretStore::new(primary.clone(), Arc::new(FailingBackend)),
            MicrosoftAuth::with_endpoints(endpoints).with_client_id("test-client"),
            ElyByAuth::default(),
            AuthlibInjector::new(dir.path().join("aj")),
            Arc::new(RecordingSink::default()),
        );

        let credentials = accounts
            .resolve_launch_credentials()
            .await
            .expect("resolve");
        assert_eq!(credentials.account.access_token, "mc-token-fresh");
        assert_eq!(credentials.account.user_type, "msa");
        assert_eq!(credentials.account.xuid.as_deref(), Some("xuid-9"));
        assert!(credentials.injector.is_none());

        let stored = primary
            .get(&account_id.to_string())
            .expect("stored")
            .expect("present");
        let AccountSecret::Microsoft(secret) =
            serde_json::from_str::<AccountSecret>(&stored).expect("valid secret")
        else {
            panic!("expected Microsoft secret");
        };
        assert_eq!(secret.mc_access_token, "mc-token-fresh");
    }

    #[tokio::test]
    async fn launching_without_an_account_is_a_clear_error() {
        let dir = tempfile::tempdir().expect("temp dir");
        let accounts = Accounts::with_components(
            AccountStore::load(dir.path().join("accounts.json")),
            SecretStore::new(Arc::new(MemoryBackend::default()), Arc::new(FailingBackend)),
            MicrosoftAuth::new(),
            ElyByAuth::default(),
            AuthlibInjector::new(dir.path().join("aj")),
            Arc::new(RecordingSink::default()),
        );

        let error = accounts
            .resolve_launch_credentials()
            .await
            .expect_err("no account");
        assert!(
            error.to_string().contains("No account is selected"),
            "unexpected: {error}"
        );
    }

    #[tokio::test]
    async fn removing_the_active_account_selects_the_first_remaining() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = AccountStore::load(dir.path().join("accounts.json"));
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        store
            .modify(|file| {
                file.accounts.push(Account {
                    id: first,
                    kind: AccountType::ElyBy,
                    username: "Alpha".into(),
                    uuid: "5627dd98-e6be-3c21-b8a8-e92344183641".into(),
                    skin_url: None,
                    created_at: 1,
                    last_used_at: None,
                });
                file.accounts.push(Account {
                    id: second,
                    kind: AccountType::ElyBy,
                    username: "Beta".into(),
                    uuid: "5627dd98-e6be-3c21-b8a8-e92344183642".into(),
                    skin_url: None,
                    created_at: 2,
                    last_used_at: None,
                });
                file.active_account_id = Some(first);
            })
            .expect("seed");

        let accounts = Accounts::with_components(
            store,
            SecretStore::new(
                Arc::new(MemoryBackend::default()),
                Arc::new(MemoryBackend::default()),
            ),
            MicrosoftAuth::new(),
            ElyByAuth::default(),
            AuthlibInjector::new(dir.path().join("aj")),
            Arc::new(RecordingSink::default()),
        );

        let snapshot = accounts.remove_account(first).expect("removed");
        assert_eq!(snapshot.active_account_id, Some(second));
        assert_eq!(snapshot.accounts.len(), 1);
        assert!(accounts
            .remove_account(Uuid::new_v4())
            .expect_err("unknown account")
            .to_string()
            .contains("was not found"));
    }

    #[test]
    fn offline_nickname_is_validated_with_the_vanilla_rule() {
        assert_eq!(
            validate_offline_username("  Steve ").expect("valid"),
            "Steve"
        );
        assert!(validate_offline_username("A_1").is_ok());
        assert!(validate_offline_username("sixteen_chars_16").is_ok());
        for invalid in [
            "",
            "   ",
            "ab",
            "seventeen_chars_17",
            "bad name",
            "a-b",
            "имя",
        ] {
            assert!(
                validate_offline_username(invalid).is_err(),
                "{invalid:?} must be rejected"
            );
        }
    }

    #[tokio::test]
    async fn offline_account_uses_the_offline_uuid_and_needs_no_secret() {
        let dir = tempfile::tempdir().expect("temp dir");
        let sink = Arc::new(RecordingSink::default());
        // Both secret backends fail: an offline account must never touch them.
        let accounts = Accounts::with_components(
            AccountStore::load(dir.path().join("accounts.json")),
            SecretStore::new(Arc::new(FailingBackend), Arc::new(FailingBackend)),
            MicrosoftAuth::new(),
            ElyByAuth::default(),
            AuthlibInjector::new(dir.path().join("aj")),
            sink.clone(),
        );

        let account = accounts.add_offline_account("  Steve ").expect("add");
        assert_eq!(account.kind, AccountType::Offline);
        assert_eq!(account.username, "Steve");
        // Java `UUID.nameUUIDFromBytes("OfflinePlayer:Steve")`.
        assert_eq!(account.uuid, "5627dd98-e6be-3c21-b8a8-e92344183641");
        assert_eq!(accounts.snapshot().active_account_id, Some(account.id));
        assert_eq!(sink.snapshots.lock().expect("lock").len(), 1);

        // Launch data: legacy user type, placeholder token, no injector.
        let credentials = accounts
            .resolve_launch_credentials()
            .await
            .expect("resolve");
        assert_eq!(credentials.account.username, "Steve");
        assert_eq!(credentials.account.uuid, account.uuid);
        assert_eq!(credentials.account.user_type, "legacy");
        assert_eq!(credentials.account.access_token, "0");
        assert!(credentials.account.xuid.is_none());
        assert!(credentials.injector.is_none());

        // There is no session to refresh.
        let error = accounts
            .refresh_account(account.id)
            .await
            .expect_err("offline has no refresh");
        assert!(
            error
                .to_string()
                .contains("Offline accounts have no session"),
            "unexpected: {error}"
        );

        // Re-adding the same nickname updates the entry instead of duplicating.
        let again = accounts.add_offline_account("Steve").expect("re-add");
        assert_eq!(again.id, account.id);
        assert_eq!(accounts.snapshot().accounts.len(), 1);

        // Different nicknames get their own offline UUIDs.
        let alex = accounts.add_offline_account("Alex").expect("add Alex");
        assert_eq!(alex.uuid, "36532b5e-c442-3dbb-a24c-c7e55d0f979a");
        assert_ne!(alex.id, account.id);
        assert_eq!(accounts.snapshot().accounts.len(), 2);

        // Removal works without touching secret storage.
        let snapshot = accounts.remove_account(account.id).expect("remove");
        assert_eq!(snapshot.accounts.len(), 1);
        assert_eq!(snapshot.active_account_id, Some(alex.id));
    }
}
