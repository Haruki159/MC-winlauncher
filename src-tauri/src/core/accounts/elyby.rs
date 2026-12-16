use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::core::http;
use crate::error::{AppError, AppResult};

const ELYBY_BASE_URL: &str = "https://authserver.ely.by";

/// Ely.by Yggdrasil client. Base URL is injectable for tests.
#[derive(Debug, Clone)]
pub struct ElyByAuth {
    base_url: String,
}

impl Default for ElyByAuth {
    fn default() -> Self {
        Self {
            base_url: ELYBY_BASE_URL.to_owned(),
        }
    }
}

impl ElyByAuth {
    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
        }
    }

    async fn post_json(
        &self,
        path: &str,
        json: &serde_json::Value,
    ) -> AppResult<(reqwest::StatusCode, String)> {
        let url = format!("{}{path}", self.base_url);
        let response = http::client()
            .post(&url)
            .json(json)
            .send()
            .await
            .map_err(|error| AppError::network(format!("{url}: {error}")))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        Ok((status, text))
    }

    /// `POST /auth/authenticate` with login/password.
    pub async fn authenticate(&self, username: &str, password: &str) -> AppResult<ElyBySession> {
        let body = serde_json::json!({
            "username": username,
            "password": password,
            "clientToken": Uuid::new_v4().to_string(),
            "requestUser": true,
        });
        let (status, text) = self.post_json("/auth/authenticate", &body).await?;
        self.parse_session_response(status, &text, true)
    }

    /// `POST /auth/refresh`; `selected_profile` (profile UUID) can be given
    /// when a login returned multiple profiles and the user picked one.
    pub async fn refresh(
        &self,
        access_token: &str,
        client_token: &str,
        selected_profile: Option<&str>,
    ) -> AppResult<ElyBySession> {
        let mut body = serde_json::json!({
            "accessToken": access_token,
            "clientToken": client_token,
            "requestUser": true,
        });
        if let Some(profile_id) = selected_profile {
            body["selectedProfile"] = serde_json::json!({ "id": profile_id });
        }
        let (status, text) = self.post_json("/auth/refresh", &body).await?;
        self.parse_session_response(status, &text, false)
    }

    /// `POST /auth/validate` — `Ok(true)` when the token is valid, `Ok(false)`
    /// when it was rejected (HTTP 400/401/403). Other statuses are errors.
    pub async fn validate(&self, access_token: &str, client_token: &str) -> AppResult<bool> {
        let body = serde_json::json!({
            "accessToken": access_token,
            "clientToken": client_token,
        });
        let (status, _text) = self.post_json("/auth/validate", &body).await?;
        match status.as_u16() {
            200 | 204 => Ok(true),
            400 | 401 | 403 => Ok(false),
            code => Err(AppError::auth(format!(
                "Ely.by token validation failed (HTTP {code})."
            ))),
        }
    }

    /// `POST /api/profiles/minecraft` — batch profile lookup by username.
    pub async fn profiles_by_names(&self, names: &[&str]) -> AppResult<Vec<ElyByProfile>> {
        let url = format!("{}/api/profiles/minecraft", self.base_url);
        let payload =
            serde_json::to_vec(names).map_err(|error| AppError::Other(error.to_string()))?;
        let response = http::client()
            .post(&url)
            .header("Content-Type", "application/json")
            .body(payload)
            .send()
            .await
            .map_err(|error| AppError::network(format!("{url}: {error}")))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(AppError::auth(format!(
                "Ely.by profile lookup failed (HTTP {}).",
                status.as_u16()
            )));
        }
        serde_json::from_str::<Vec<ElyByProfile>>(&text)
            .map_err(|_| AppError::auth("Ely.by returned invalid profile data."))
    }

    fn parse_session_response(
        &self,
        status: reqwest::StatusCode,
        text: &str,
        is_login: bool,
    ) -> AppResult<ElyBySession> {
        if status.is_success() {
            let session: SessionPayload = serde_json::from_str(text)
                .map_err(|_| AppError::auth("Ely.by returned an invalid session response."))?;
            if session.access_token.trim().is_empty() || session.client_token.trim().is_empty() {
                return Err(AppError::auth("Ely.by returned an incomplete session."));
            }
            return Ok(ElyBySession {
                access_token: session.access_token,
                client_token: session.client_token,
                selected_profile: session.selected_profile,
                available_profiles: session.available_profiles.unwrap_or_default(),
            });
        }

        let detail = serde_json::from_str::<ElyByError>(text).ok();
        match detail {
            Some(detail) => {
                let message = normalize_error_message(&detail.error_message);
                let context = if is_login {
                    "Ely.by sign-in failed"
                } else {
                    "The Ely.by session could not be refreshed"
                };
                Err(AppError::auth(format!("{context}: {message}")))
            }
            None => Err(AppError::auth(format!(
                "Ely.by responded with HTTP {}.",
                status.as_u16()
            ))),
        }
    }
}

fn normalize_error_message(raw: &str) -> &str {
    if raw.to_lowercase().contains("invalid credentials") {
        "Invalid username or password."
    } else {
        raw
    }
}

/// A Minecraft profile as Ely.by reports it (`id` is undashed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElyByProfile {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct ElyBySession {
    pub access_token: String,
    pub client_token: String,
    pub selected_profile: Option<ElyByProfile>,
    pub available_profiles: Vec<ElyByProfile>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionPayload {
    access_token: String,
    #[serde(default)]
    client_token: String,
    #[serde(default)]
    selected_profile: Option<ElyByProfile>,
    #[serde(default)]
    available_profiles: Option<Vec<ElyByProfile>>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ElyByError {
    #[serde(default)]
    error_message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::test_support::spawn_scripted_server;

    fn auth_for(server: &crate::core::test_support::ScriptedServer) -> ElyByAuth {
        ElyByAuth::with_base_url(server.base_url.clone())
    }

    #[tokio::test]
    async fn authenticate_parses_the_selected_profile() {
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            200,
            r#"{"accessToken":"ely-token","clientToken":"client-token-1","selectedProfile":{"id":"5627dd98e6be3c21b8a8e92344183641","name":"Steve"},"availableProfiles":[{"id":"5627dd98e6be3c21b8a8e92344183641","name":"Steve"}]}"#,
        );

        let session = auth_for(&server)
            .authenticate("steve@example.com", "hunter2")
            .await
            .expect("authenticated");
        assert_eq!(session.access_token, "ely-token");
        assert_eq!(session.client_token, "client-token-1");
        let profile = session.selected_profile.expect("profile");
        assert_eq!(profile.name, "Steve");
        assert_eq!(profile.id, "5627dd98e6be3c21b8a8e92344183641");
    }

    #[tokio::test]
    async fn authenticate_maps_bad_credentials_to_a_friendly_message() {
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            401,
            r#"{"error":"ForbiddenOperationException","errorMessage":"Invalid credentials. Invalid username or password."}"#,
        );
        let error = auth_for(&server)
            .authenticate("nobody", "wrong")
            .await
            .expect_err("bad credentials");
        assert!(
            error.to_string().contains("Invalid username or password"),
            "unexpected: {error}"
        );
    }

    #[tokio::test]
    async fn validate_distinguishes_valid_and_expired_tokens() {
        let server = spawn_scripted_server(vec![]).await;
        server.push(204, "");
        assert!(auth_for(&server).validate("t", "c").await.expect("valid"));

        let server2 = spawn_scripted_server(vec![]).await;
        server2.push(
            401,
            r#"{"error":"ForbiddenOperationException","errorMessage":"Invalid token."}"#,
        );
        assert!(!auth_for(&server2)
            .validate("t", "c")
            .await
            .expect("invalid"));
    }

    #[tokio::test]
    async fn refresh_returns_a_new_session_and_profiles_lookup_works() {
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            200,
            r#"{"accessToken":"ely-token-2","clientToken":"client-token-2","selectedProfile":{"id":"5627dd98e6be3c21b8a8e92344183641","name":"Steve"}}"#,
        );
        server.push(
            200,
            r#"[{"id":"5627dd98e6be3c21b8a8e92344183641","name":"Steve"}]"#,
        );

        let auth = auth_for(&server);
        let session = auth
            .refresh("old-token", "client-token-2", None)
            .await
            .expect("refreshed");
        assert_eq!(session.access_token, "ely-token-2");

        let profiles = auth.profiles_by_names(&["Steve"]).await.expect("profiles");
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name, "Steve");
    }

    #[tokio::test]
    async fn login_with_multiple_profiles_selects_via_refresh() {
        // Login returns two profiles and no selected profile; the launcher
        // picks one and calls refresh with `selectedProfile`.
        let server = spawn_scripted_server(vec![]).await;
        server.push(
            200,
            r#"{"accessToken":"t","clientToken":"c","availableProfiles":[{"id":"11111111","name":"Alpha"},{"id":"22222222","name":"Beta"}]}"#,
        );
        server.push(
            200,
            r#"{"accessToken":"t2","clientToken":"c","selectedProfile":{"id":"11111111","name":"Alpha"}}"#,
        );

        let auth = auth_for(&server);
        let login = auth.authenticate("user", "pass").await.expect("login");
        assert!(login.selected_profile.is_none());
        assert_eq!(login.available_profiles.len(), 2);

        let picked = auth
            .refresh(&login.access_token, &login.client_token, Some("11111111"))
            .await
            .expect("pick profile");
        assert_eq!(picked.selected_profile.expect("profile").name, "Alpha");
    }
}
