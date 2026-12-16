use serde::{Serialize, Serializer};

/// Application-wide error type. Every Tauri command returns `AppResult<T>`.
///
/// Errors are serialized for the frontend as `{ code, message }`, so the UI can
/// localize known failure kinds while still being able to show the raw detail.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Network error: {0}")]
    Network(String),

    #[error("Authorization error: {0}")]
    Auth(String),

    #[error("{0}")]
    Config(String),

    #[error("{0}")]
    Other(String),
}

impl AppError {
    /// Stable machine-readable error kind shared with the frontend.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io(_) => "io",
            Self::Serde(_) => "serialization",
            Self::NotFound(_) => "notFound",
            Self::InvalidInput(_) => "invalidInput",
            Self::Network(_) => "network",
            Self::Auth(_) => "auth",
            Self::Config(_) => "config",
            Self::Other(_) => "other",
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound(message.into())
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::InvalidInput(message.into())
    }

    pub fn network(message: impl Into<String>) -> Self {
        Self::Network(message.into())
    }

    pub fn auth(message: impl Into<String>) -> Self {
        Self::Auth(message.into())
    }

    pub fn config(message: impl Into<String>) -> Self {
        Self::Config(message.into())
    }
}

impl From<anyhow::Error> for AppError {
    fn from(value: anyhow::Error) -> Self {
        Self::Other(value.to_string())
    }
}

#[derive(Serialize)]
struct ErrorPayload<'a> {
    code: &'a str,
    message: String,
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        ErrorPayload {
            code: self.code(),
            message: self.to_string(),
        }
        .serialize(serializer)
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_code_and_message() {
        let error = AppError::invalid_input("instance name must not be empty");
        let value = serde_json::to_value(&error).expect("error serializes");

        assert_eq!(value["code"], "invalidInput");
        assert_eq!(
            value["message"],
            "Invalid input: instance name must not be empty"
        );
    }

    #[test]
    fn each_variant_has_a_distinct_code() {
        assert_eq!(AppError::not_found("x").code(), "notFound");
        assert_eq!(AppError::Other("x".into()).code(), "other");
        assert_eq!(AppError::auth("x").code(), "auth");
        assert_eq!(AppError::config("x").code(), "config");
    }
}
