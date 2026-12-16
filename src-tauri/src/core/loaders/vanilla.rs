use async_trait::async_trait;

use crate::core::instances::LoaderKind;
use crate::core::loaders::{
    LoaderInstallContext, LoaderInstallResult, LoaderProvider, LoaderVersionInfo,
};
use crate::error::{AppError, AppResult};

/// Vanilla needs no loader installation; the installer handles the base game.
pub struct VanillaProvider;

#[async_trait]
impl LoaderProvider for VanillaProvider {
    fn kind(&self) -> LoaderKind {
        LoaderKind::Vanilla
    }

    async fn list_versions(&self, _mc_version: &str) -> AppResult<Vec<LoaderVersionInfo>> {
        Ok(Vec::new())
    }

    async fn install(&self, _ctx: &LoaderInstallContext<'_>) -> AppResult<LoaderInstallResult> {
        Err(AppError::invalid_input(
            "Vanilla does not require a loader installation",
        ))
    }
}
