use serde::{Deserialize, Serialize};

use crate::core::http;
use crate::error::{AppError, AppResult};

/// OAuth scope: Xbox Live sign-in plus `offline_access` so a refresh token is
/// issued and the session can be refreshed later.
const SCOPE: &str = "XboxLive.signin offline_access";

/// Microsoft endpoint overrides, injectable in tests.
#[derive(Debug, Clone)]
pub struct MicrosoftEndpoints {
    pub device_code: String,
    pub token: String,
    pub xbox_user_authenticate: String,
    pub xsts_authorize: String,
    pub minecraft_login: String,
    pub minecraft_profile: String,
}

impl Default for MicrosoftEndpoints {
    fn default() -> Self {
        Self {
            device_code: "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode"
                .into(),
            token: "https://login.microsoftonline.com/consumers/oauth2/v2.0/token".into(),
            xbox_user_authenticate: "https://user.auth.xboxlive.com/user/authenticate".into(),
            xsts_authorize: "https://xsts.auth.xboxlive.com/xsts/authorize".into(),
            minecraft_login: "https://api.minecraftservices.com/authentication/login_with_xbox"
                .into(),
            minecraft_profile: "https://api.minecraftservices.com/minecraft/profile".into(),
        }
    }
}

/// Resolves the Azure application `client_id` used for the Device Code Flow.
/// Order: runtime environment variable, compile-time env var, error.
pub fn microsoft_client_id() -> AppResult<String> {
    const ENV: &str = "WINLAUNCHER_MICROSOFT_CLIENT_ID";

    if let Ok(value) = std::env::var(ENV) {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_owned());
        }
    }
    if let Some(value) = option_env!("WINLAUNCHER_MICROSOFT_CLIENT_ID") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_owned());
        }
    }

    Err(AppError::config(format!(
        "Microsoft sign-in is not configured. Create an Azure application (public client, Device Code Flow enabled) and set the {ENV} environment variable to its client id, then restart WinLauncher."
    )))
}

/// Device code shown to the user (no secrets).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceCodeInfo {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    /// Polling interval requested by Microsoft (clamped to 1..=60 s).
    pub interval: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Full device code payload: the same as [`DeviceCodeInfo`] plus the raw
/// `device_code` that polling needs (kept out of the public response).
#[derive(Debug, Clone)]
pub struct DeviceCodeResponse {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
    pub message: Option<String>,
    pub device_code: String,
}

#[derive(Debug, Clone)]
pub struct MicrosoftOAuthTokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: u64,
}

/// Result of one token poll during the device code flow.
#[derive(Debug)]
pub enum DeviceTokenPoll {
    Pending,
    SlowDown,
    Tokens(MicrosoftOAuthTokens),
}

/// Result of the Xbox Live → XSTS → Minecraft login chain.
#[derive(Debug, Clone)]
pub struct MinecraftLogin {
    pub access_token: String,
    pub expires_in: u64,
    /// Xbox user hash, used as the `xuid` launch argument.
    pub uhs: String,
}

#[derive(Debug, Clone)]
pub struct MicrosoftProfile {
    /// Undashed Minecraft UUID from the profile service.
    pub uuid_undashed: String,
    pub name: String,
    pub skin_url: Option<String>,
}

pub struct MicrosoftAuth {
    endpoints: MicrosoftEndpoints,
    client_id_override: Option<String>,
}

impl MicrosoftAuth {
    pub fn new() -> Self {
        Self::with_endpoints(MicrosoftEndpoints::default())
    }

    pub fn with_endpoints(endpoints: MicrosoftEndpoints) -> Self {
        Self {
            endpoints,
            client_id_override: None,
        }
    }

    /// Test override that bypasses environment/compile-time configuration.
    pub fn with_client_id(mut self, client_id: impl Into<String>) -> Self {
        self.client_id_override = Some(client_id.into());
        self
    }

    pub fn client_id(&self) -> AppResult<String> {
        if let Some(client_id) = &self.client_id_override {
            return Ok(client_id.clone());
        }
        microsoft_client_id()
    }

    // -----------------------------------------------------------------
    // OAuth2 Device Code Flow
    // -----------------------------------------------------------------

    pub async fn start_device_code(&self) -> AppResult<DeviceCodeResponse> {
        let client_id = self.client_id()?;
        let (status, text) = self
            .post_form(
                &self.endpoints.device_code,
                &[("client_id", &client_id), ("scope", SCOPE)],
            )
            .await?;

        if !status.is_success() {
            let error = parse_oauth_error(&text);
            return Err(AppError::auth(format!(
                "Microsoft refused the sign-in request ({}): {}",
                error.error,
                error.error_description.unwrap_or_default()
            )));
        }

        let payload: DeviceCodePayload = serde_json::from_str(&text)
            .map_err(|_| AppError::auth("Microsoft returned an invalid device code response."))?;
        Ok(DeviceCodeResponse {
            user_code: payload.user_code,
            verification_uri: payload.verification_uri,
            expires_in: payload.expires_in,
            interval: payload.interval.unwrap_or(5).clamp(1, 60),
            message: payload.message,
            device_code: payload.device_code,
        })
    }

    pub async fn poll_device_token(&self, device_code: &str) -> AppResult<DeviceTokenPoll> {
        let client_id = self.client_id()?;
        let (status, text) = self
            .post_form(
                &self.endpoints.token,
                &[
                    ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                    ("client_id", &client_id),
                    ("device_code", device_code),
                ],
            )
            .await?;

        if status.is_success() {
            let payload: TokenPayload = serde_json::from_str(&text)
                .map_err(|_| AppError::auth("Microsoft returned an invalid token response."))?;
            return Ok(DeviceTokenPoll::Tokens(MicrosoftOAuthTokens {
                access_token: payload.access_token,
                refresh_token: payload.refresh_token.filter(|token| !token.is_empty()),
                expires_in: payload.expires_in,
            }));
        }

        let error = parse_oauth_error(&text);
        match error.error.as_str() {
            "authorization_pending" => Ok(DeviceTokenPoll::Pending),
            "slow_down" => Ok(DeviceTokenPoll::SlowDown),
            "expired_token" => Err(AppError::auth(
                "The sign-in code expired. Start the sign-in again.",
            )),
            "authorization_declined" | "access_denied" => {
                Err(AppError::auth("The sign-in request was declined."))
            }
            "bad_verification_code" => Err(AppError::auth(
                "Microsoft rejected the sign-in code. Start the sign-in again.",
            )),
            other => Err(AppError::auth(format!(
                "Microsoft sign-in failed ({other}): {}",
                error.error_description.unwrap_or_default()
            ))),
        }
    }

    /// Exchanges a refresh token for fresh OAuth tokens.
    pub async fn refresh_tokens(&self, refresh_token: &str) -> AppResult<MicrosoftOAuthTokens> {
        let client_id = self.client_id()?;
        let (status, text) = self
            .post_form(
                &self.endpoints.token,
                &[
                    ("grant_type", "refresh_token"),
                    ("client_id", &client_id),
                    ("refresh_token", refresh_token),
                    ("scope", SCOPE),
                ],
            )
            .await?;

        if status.is_success() {
            let payload: TokenPayload = serde_json::from_str(&text)
                .map_err(|_| AppError::auth("Microsoft returned an invalid refresh response."))?;
            return Ok(MicrosoftOAuthTokens {
                access_token: payload.access_token,
                refresh_token: payload
                    .refresh_token
                    .filter(|token| !token.is_empty())
                    .or_else(|| Some(refresh_token.to_owned())),
                expires_in: payload.expires_in,
            });
        }

        let error = parse_oauth_error(&text);
        if error.error == "invalid_grant" {
            Err(AppError::auth(
                "The Microsoft session has expired. Sign in again on the Accounts tab.",
            ))
        } else {
            Err(AppError::auth(format!(
                "Microsoft session refresh failed ({}): {}",
                error.error,
                error.error_description.unwrap_or_default()
            )))
        }
    }

    // -----------------------------------------------------------------
    // Xbox Live → XSTS → Minecraft chain
    // -----------------------------------------------------------------

    pub async fn login_minecraft(&self, ms_access_token: &str) -> AppResult<MinecraftLogin> {
        // 1. Xbox Live user token.
        let xbl_body = serde_json::json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={ms_access_token}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        });
        let (status, text) = self
            .post_json(&self.endpoints.xbox_user_authenticate, &xbl_body)
            .await?;
        if !status.is_success() {
            return Err(AppError::auth(format!(
                "Xbox Live authentication failed (HTTP {}).",
                status.as_u16()
            )));
        }
        let xbl: XboxAuth = serde_json::from_str(&text)
            .map_err(|_| AppError::auth("Xbox Live returned an invalid response."))?;

        // 2. XSTS token for the Minecraft relying party.
        let xsts_body = serde_json::json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [ &xbl.token ] },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        });
        let (status, text) = self
            .post_json(&self.endpoints.xsts_authorize, &xsts_body)
            .await?;
        let xsts: XboxAuth = if status.is_success() {
            serde_json::from_str(&text)
                .map_err(|_| AppError::auth("Xbox Live returned an invalid XSTS response."))?
        } else {
            let error: XstsError = serde_json::from_str(&text).unwrap_or(XstsError { xerr: None });
            return Err(AppError::auth(xsts_error_message(&error).to_owned()));
        };

        let uhs = xsts
            .uhs()
            .ok_or_else(|| AppError::auth("Xbox Live did not return the user hash."))?;

        // 3. Exchange the XSTS token for a Minecraft services token.
        let identity = format!("XBL3.0 x={uhs};{}", xsts.token);
        let login_body = serde_json::json!({ "identityToken": identity });
        let (status, text) = self
            .post_json(&self.endpoints.minecraft_login, &login_body)
            .await?;
        if !status.is_success() {
            return Err(AppError::auth(format!(
                "Minecraft services rejected the Xbox session (HTTP {}).",
                status.as_u16()
            )));
        }
        let payload: MinecraftLoginPayload = serde_json::from_str(&text).map_err(|_| {
            AppError::auth("Minecraft services returned an invalid login response.")
        })?;

        Ok(MinecraftLogin {
            access_token: payload.access_token,
            expires_in: payload.expires_in,
            uhs: uhs.to_owned(),
        })
    }

    pub async fn fetch_profile(&self, mc_access_token: &str) -> AppResult<MicrosoftProfile> {
        let (status, text) = self
            .get_bearer(&self.endpoints.minecraft_profile, mc_access_token)
            .await?;
        match status.as_u16() {
            200 => {
                let profile: MinecraftProfilePayload = serde_json::from_str(&text).map_err(
                    |_| AppError::auth("Minecraft services returned an invalid profile response."),
                )?;
                let skin_url = profile
                    .skins
                    .unwrap_or_default()
                    .into_iter()
                    .find(|skin| skin.state == "ACTIVE")
                    .map(|skin| skin.url);
                Ok(MicrosoftProfile {
                    uuid_undashed: profile.id,
                    name: profile.name,
                    skin_url,
                })
            }
            404 => Err(AppError::auth(
                "This Microsoft account does not own Minecraft: Java Edition (no game profile was found).",
            )),
            _ => Err(AppError::auth(format!(
                "Minecraft services rejected the session token (HTTP {status})."
            ))),
        }
    }

    // -----------------------------------------------------------------
    // HTTP helpers (kept private; no secrets are logged)
    // -----------------------------------------------------------------

    async fn post_form(
        &self,
        url: &str,
        form: &[(&str, &str)],
    ) -> AppResult<(reqwest::StatusCode, String)> {
        let response = http::client()
            .post(url)
            .form(form)
            .send()
            .await
            .map_err(|error| AppError::network(format!("{url}: {error}")))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        Ok((status, text))
    }

    async fn post_json(
        &self,
        url: &str,
        json: &serde_json::Value,
    ) -> AppResult<(reqwest::StatusCode, String)> {
        let response = http::client()
            .post(url)
            .json(json)
            .header("Accept", "application/json")
            .header("x-xbl-contract-version", "1")
            .send()
            .await
            .map_err(|error| AppError::network(format!("{url}: {error}")))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        Ok((status, text))
    }

    async fn get_bearer(&self, url: &str, token: &str) -> AppResult<(reqwest::StatusCode, String)> {
        let response = http::client()
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|error| AppError::network(format!("{url}: {error}")))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        Ok((status, text))
    }
}

#[derive(Debug, Clone, Deserialize)]
struct DeviceCodePayload {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: u64,
    #[serde(default)]
    interval: Option<u64>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct TokenPayload {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    expires_in: u64,
}

#[derive(Debug, Clone, Deserialize)]
struct OAuthErrorPayload {
    #[serde(default)]
    error: String,
    #[serde(default)]
    error_description: Option<String>,
}

fn parse_oauth_error(text: &str) -> OAuthErrorPayload {
    serde_json::from_str::<OAuthErrorPayload>(text).unwrap_or(OAuthErrorPayload {
        error: "unknown".to_owned(),
        error_description: None,
    })
}

#[derive(Debug, Clone, Deserialize)]
struct XboxAuth {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    display_claims: XboxDisplayClaims,
}

impl XboxAuth {
    fn uhs(&self) -> Option<&str> {
        self.display_claims
            .xui
            .first()
            .and_then(|claim| claim.uhs.as_deref())
    }
}

#[derive(Debug, Clone, Deserialize)]
struct XboxDisplayClaims {
    xui: Vec<XboxUserClaim>,
}

#[derive(Debug, Clone, Deserialize)]
struct XboxUserClaim {
    #[serde(rename = "uhs")]
    uhs: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct XstsError {
    #[serde(rename = "XErr")]
    xerr: Option<u64>,
}

fn xsts_error_message(error: &XstsError) -> &str {
    match error.xerr {
        Some(2148916233) => {
            "This Microsoft account has no Xbox profile. Sign in to xbox.com once and try again."
        }
        Some(2148916235) => "Xbox Live is not available in this account's country/region.",
        Some(2148916236) | Some(2148916237) => {
            "This account requires adult verification before it can play online."
        }
        Some(2148916238) => {
            "This is a child account. An adult must add it to a Microsoft family before it can play online."
        }
        Some(_) => "Xbox Live authorization failed (XErr).",
        None => "Xbox Live authorization failed.",
    }
}

#[derive(Debug, Clone, Deserialize)]
struct MinecraftLoginPayload {
    access_token: String,
    expires_in: u64,
}

#[derive(Debug, Clone, Deserialize)]
struct MinecraftProfilePayload {
    id: String,
    name: String,
    #[serde(default)]
    skins: Option<Vec<MinecraftSkin>>,
}

#[derive(Debug, Clone, Deserialize)]
struct MinecraftSkin {
    #[serde(default)]
    state: String,
    url: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::spawn_scripted_server;

    fn test_auth(server: &crate::core::test_support::ScriptedServer) -> MicrosoftAuth {
        let endpoints = MicrosoftEndpoints {
            device_code: format!("{}/devicecode", server.base_url),
            token: format!("{}/token", server.base_url),
            xbox_user_authenticate: format!("{}/xbl", server.base_url),
            xsts_authorize: format!("{}/xsts", server.base_url),
            minecraft_login: format!("{}/mclogin", server.base_url),
            minecraft_profile: format!("{}/mcprofile", server.base_url),
        };
        MicrosoftAuth::with_endpoints(endpoints).with_client_id("test-client-id")
    }

    #[tokio::test]
    async fn start_device_code_parses_and_clamps_the_poll_interval() {
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            200,
            r#"{"device_code":"dc-1","user_code":"ABCD-EFGH","verification_uri":"https://www.microsoft.com/link","expires_in":900,"interval":5,"message":"Go to https://www.microsoft.com/link and enter the code ABCD-EFGH"}"#,
        );

        let info = test_auth(&server)
            .start_device_code()
            .await
            .expect("device code");

        assert_eq!(info.user_code, "ABCD-EFGH");
        assert_eq!(info.device_code, "dc-1");
        assert_eq!(info.verification_uri, "https://www.microsoft.com/link");
        assert_eq!(info.expires_in, 900);
        assert_eq!(info.interval, 5);
        assert!(server.request_count() == 1);
    }

    #[tokio::test]
    async fn token_polling_handles_pending_slow_down_and_success() {
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            400,
            r#"{"error":"authorization_pending","error_description":"The user is pending"}"#,
        );
        server.push(
            400,
            r#"{"error":"slow_down","error_description":"Slowing you down"}"#,
        );
        server.push(
            200,
            r#"{"access_token":"ms-token","refresh_token":"refresh-me","expires_in":3600,"token_type":"Bearer"}"#,
        );

        let auth = test_auth(&server);
        assert!(matches!(
            auth.poll_device_token("dc-1").await.expect("first poll"),
            DeviceTokenPoll::Pending
        ));
        assert!(matches!(
            auth.poll_device_token("dc-1").await.expect("second poll"),
            DeviceTokenPoll::SlowDown
        ));
        match auth.poll_device_token("dc-1").await.expect("third poll") {
            DeviceTokenPoll::Tokens(tokens) => {
                assert_eq!(tokens.access_token, "ms-token");
                assert_eq!(tokens.refresh_token.as_deref(), Some("refresh-me"));
                assert_eq!(tokens.expires_in, 3600);
            }
            _ => panic!("expected tokens"),
        }
    }

    #[tokio::test]
    async fn declined_or_expired_codes_produce_friendly_errors() {
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            400,
            r#"{"error":"authorization_declined","error_description":"declined"}"#,
        );
        let auth = test_auth(&server);
        let error = auth.poll_device_token("dc-1").await.expect_err("declined");
        assert!(
            error.to_string().contains("declined"),
            "unexpected: {error}"
        );

        let server2 = spawn_scripted_server(vec![]).await;
        server2.push(
            400,
            r#"{"error":"expired_token","error_description":"boo"}"#,
        );
        let error = test_auth(&server2)
            .poll_device_token("dc-1")
            .await
            .expect_err("expired");
        assert!(error.to_string().contains("expired"), "unexpected: {error}");
    }

    #[tokio::test]
    async fn refresh_token_exchange_and_invalid_grant_mapping() {
        let server = spawn_scripted_server(vec![]).await;
        // Rotating refresh tokens: a brand new one replaces the old.
        server.push(
            200,
            r#"{"access_token":"new-ms-token","refresh_token":"new-refresh","expires_in":3600}"#,
        );
        let tokens = test_auth(&server)
            .refresh_tokens("old-refresh")
            .await
            .expect("refresh");
        assert_eq!(tokens.access_token, "new-ms-token");
        assert_eq!(tokens.refresh_token.as_deref(), Some("new-refresh"));

        let server2 = spawn_scripted_server(vec![]).await;
        server2.push(
            400,
            r#"{"error":"invalid_grant","error_description":"The provided value for the input parameter 'refresh_token' is not valid."}"#,
        );
        let error = test_auth(&server2)
            .refresh_tokens("bad")
            .await
            .expect_err("invalid grant");
        assert!(error.to_string().contains("expired"), "unexpected: {error}");
    }

    #[tokio::test]
    async fn full_xbox_to_minecraft_chain() {
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            200,
            r#"{"Token":"xbl-token","DisplayClaims":{"xui":[{"uhs":"user-hash-123"}]}}"#,
        );
        server.push(
            200,
            r#"{"Token":"xsts-token","DisplayClaims":{"xui":[{"uhs":"user-hash-123"}]}}"#,
        );
        server.push(
            200,
            r#"{"access_token":"mc-access-token","expires_in":86400}"#,
        );

        let login = test_auth(&server)
            .login_minecraft("ms-access-token")
            .await
            .expect("chain");

        assert_eq!(login.access_token, "mc-access-token");
        assert_eq!(login.expires_in, 86400);
        assert_eq!(login.uhs, "user-hash-123");
        assert_eq!(server.request_count(), 3);
    }

    #[tokio::test]
    async fn xsts_child_account_error_is_reported() {
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            200,
            r#"{"Token":"xbl-token","DisplayClaims":{"xui":[{"uhs":"user-hash"}]}}"#,
        );
        server.push(
            401,
            r#"{"XErr":2148916238,"Message":"Child account","Redirect":"https://start.ui.xboxlive.com/Family/Activate"}"#,
        );

        let error = test_auth(&server)
            .login_minecraft("ms-access-token")
            .await
            .expect_err("child account");
        assert!(
            error.to_string().contains("child account"),
            "unexpected: {error}"
        );
    }

    #[tokio::test]
    async fn profile_lookup_parses_skin_and_reports_missing_ownership() {
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            200,
            r#"{"id":"5627dd98e6be3c21b8a8e92344183641","name":"Steve","skins":[{"id":"s1","state":"ACTIVE","url":"https://textures.example/steve.png","variant":"CLASSIC"}]}"#,
        );
        let profile = test_auth(&server)
            .fetch_profile("mc-token")
            .await
            .expect("profile");
        assert_eq!(profile.name, "Steve");
        assert_eq!(profile.uuid_undashed, "5627dd98e6be3c21b8a8e92344183641");
        assert_eq!(
            profile.skin_url.as_deref(),
            Some("https://textures.example/steve.png")
        );

        let server2 = spawn_scripted_server(vec![]).await;
        server2.push(
            404,
            r#"{"error":"NOT_FOUND","errorMessage":"The server has not found anything matching the request URI"}"#,
        );
        let error = test_auth(&server2)
            .fetch_profile("mc-token")
            .await
            .expect_err("no game");
        assert!(
            error.to_string().contains("does not own Minecraft"),
            "unexpected: {error}"
        );
    }
}
