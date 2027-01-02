use super::KoosutoCore;
use crate::{
    db::AppSettings, engine::EngineStatus, events::CoreEvent, flaresolverr::FlareSolverrConfig,
};
#[cfg(feature = "desktop-sidecar")]
use crate::{
    flaresolverr::{
        normalize_base_url, sidecar::FlareSolverrRuntimeStatus, FlareSolverrTestResult,
    },
    providers::suwayomi::ExtensionInfo,
    upscaler::UpscalerStatus,
};
use anyhow::Result;

impl KoosutoCore {
    #[cfg(feature = "desktop-sidecar")]
    pub async fn auto_start(&self) -> Result<()> {
        let settings = self.db.get_settings()?;
        let status = self.engine.status().await;
        if settings.engine_mode == "remote" {
            self.check_engine_health().await?;
        } else if status.assets.jre_installed
            && status.assets.suwayomi_installed
            && status.state == "stopped"
        {
            self.start_engine().await?;
        } else {
            self.sync_flaresolverr_runtime(&settings).await;
        }
        Ok(())
    }
    #[cfg(feature = "desktop-sidecar")]
    async fn sync_flaresolverr_runtime(&self, settings: &AppSettings) -> FlareSolverrRuntimeStatus {
        let remote_status = if settings.engine_mode == "remote" {
            self.suwayomi
                .get_remote_flaresolverr_status()
                .await
                .ok()
                .flatten()
                .map(|r| (r.enabled, r.url))
        } else {
            None
        };

        let flare_status = self
            .flare_manager
            .sync_with_remote(settings, remote_status)
            .await;
        let effective_settings = flare_status.effective_settings(settings);
        self.flaresolverr
            .update_config(FlareSolverrConfig::from_settings(&effective_settings))
            .await;
        let _ = self
            .events
            .send(CoreEvent::FlareSolverrStatus(flare_status.clone()));

        // Live-apply FlareSolverr ONLY to our local managed sidecar — NEVER to a remote server.
        if settings.engine_mode == "sidecar" {
            let engine_status = self.engine.status().await;
            if engine_status.mode == "sidecar" && engine_status.state == "running" {
                let _ = self
                    .suwayomi
                    .apply_flaresolverr_settings(&effective_settings)
                    .await;
            }
        }

        flare_status
    }

    pub async fn update_settings(&self, mut settings: AppSettings) -> Result<AppSettings> {
        if settings.remote_suwayomi_auth_mode == "ui_login" {
            settings.remote_suwayomi_password.clear();
        }
        let previous = FlareSolverrConfig::from_settings(&self.db.get_settings()?);
        let next = FlareSolverrConfig::from_settings(&settings);
        self.db.save_settings(&settings)?;
        let connection_changed = self.engine.sync_settings(&settings).await?;
        let _ = self.events.send(CoreEvent::SettingsChanged);
        // A privacy or appearance edit must never start sidecars or contact a remote server.
        if connection_changed || previous != next {
            #[cfg(feature = "desktop-sidecar")]
            if settings.engine_mode == "remote" {
                if connection_changed {
                    self.flare_manager.stop().await;
                    self.flare_manager.clear_remote_status().await;
                }
                self.check_engine_health().await?;
                return Ok(settings);
            } else {
                self.sync_flaresolverr_runtime(&settings).await;
            }
            #[cfg(not(feature = "desktop-sidecar"))]
            self.flaresolverr.update_config(next).await;
            let _ = self
                .events
                .send(CoreEvent::EngineStatus(self.engine.status().await));
        }
        Ok(settings)
    }

    #[cfg(feature = "desktop-sidecar")]
    pub async fn bootstrap_engine(&self) -> Result<EngineStatus> {
        let status = self.engine.bootstrap(&self.events).await?;

        // Bring up the freshly bootstrapped FlareSolverr only in local sidecar mode.
        if let Ok(settings) = self.db.get_settings() {
            if settings.engine_mode == "sidecar" {
                let _ = self.sync_flaresolverr_runtime(&settings).await;
            }
        }

        Ok(status)
    }

    #[cfg(feature = "desktop-sidecar")]
    pub async fn start_engine(&self) -> Result<EngineStatus> {
        let settings = self.db.get_settings()?;
        if settings.engine_mode == "remote" {
            return self.check_engine_health().await;
        }

        let flare_status = self.flare_manager.sync_with_remote(&settings, None).await;
        let _ = self
            .events
            .send(CoreEvent::FlareSolverrStatus(flare_status.clone()));
        let effective_settings = flare_status.effective_settings(&settings);
        let status = self.engine.start(&effective_settings, &self.events).await?;

        if !settings.extension_repos.is_empty() {
            let _ = self
                .suwayomi
                .set_extension_repos(&settings.extension_repos)
                .await;
        }
        let _ = self
            .suwayomi
            .apply_flaresolverr_settings(&effective_settings)
            .await;

        Ok(status)
    }

    #[cfg(feature = "desktop-sidecar")]
    pub async fn get_flaresolverr_status(&self) -> Result<FlareSolverrRuntimeStatus> {
        let settings = self.db.get_settings()?;
        if settings.engine_mode == "remote" {
            let eng = self.engine.status().await;
            if eng.state == "remote" && eng.server_version.is_some() {
                return Ok(self.sync_flaresolverr_runtime(&settings).await);
            }
        }
        Ok(self.flare_manager.cached_status(&settings).await)
    }

    #[cfg(feature = "desktop-sidecar")]
    pub async fn test_flaresolverr(&self, url: Option<String>) -> Result<FlareSolverrTestResult> {
        let settings = self.db.get_settings()?;
        if settings.engine_mode == "remote" {
            let status = self.sync_flaresolverr_runtime(&settings).await;
            if status.remote_active {
                return Ok(FlareSolverrTestResult {
                    ok: true,
                    version: None,
                    user_agent: None,
                    message:
                        "Remote Suwayomi is using FlareSolverr. The local service is disabled."
                            .into(),
                    managed: false,
                    effective_url: status.remote_url.unwrap_or_default(),
                });
            }
        }
        let configured_url = normalize_base_url(&settings.flaresolverr_url);
        let override_norm = url.as_deref().map(normalize_base_url);

        // Only start/reconfigure the bundled sidecar when testing the configured URL.
        // An ad-hoc URL override is probed without disturbing the active runtime config.
        let same_target = override_norm
            .as_deref()
            .map(|u| u == configured_url)
            .unwrap_or(true);

        if !same_target {
            let target = override_norm.unwrap_or_else(|| configured_url.clone());
            let mut result = self.flaresolverr.test_connection(Some(&target)).await;
            result.effective_url = target;
            return Ok(result);
        }

        let mut test_settings = settings.clone();
        if let Some(url) = override_norm {
            test_settings.flaresolverr_url = url;
        }
        let status = self.flare_manager.ensure_started(&test_settings).await;
        let _ = self
            .events
            .send(CoreEvent::FlareSolverrStatus(status.clone()));
        let mut result = self.flaresolverr.test_connection(Some(&status.url)).await;
        result.managed = status.managed;
        result.effective_url = status.url.clone();
        if !result.ok {
            if let Some(err) = &status.last_error {
                if !result.message.contains(err) {
                    result.message = format!("{} · {err}", result.message);
                }
            }
        }
        Ok(result)
    }

    #[cfg(feature = "desktop-sidecar")]
    pub async fn stop_engine(&self) -> Result<EngineStatus> {
        self.engine.stop(Some(&self.events)).await
    }

    pub async fn suwayomi_login(
        &self,
        url: String,
        username: String,
        password: String,
        remember: bool,
    ) -> Result<AppSettings> {
        let settings = self
            .engine
            .login(&self.db, &url, &username, &password, remember)
            .await?;
        #[cfg(feature = "desktop-sidecar")]
        let _ = self.sync_flaresolverr_runtime(&settings).await;
        let _ = self
            .events
            .send(CoreEvent::EngineStatus(self.engine.status().await));
        Ok(settings)
    }

    pub async fn suwayomi_logout(&self) -> Result<EngineStatus> {
        let settings = self.db.get_settings()?;
        self.engine.logout(&settings).await?;
        #[cfg(feature = "desktop-sidecar")]
        {
            self.flare_manager.clear_remote_status().await;
            let flare_status = self.flare_manager.cached_status(&settings).await;
            let _ = self
                .events
                .send(CoreEvent::FlareSolverrStatus(flare_status.clone()));
        }
        let status = self.engine.status().await;
        let _ = self.events.send(CoreEvent::EngineStatus(status.clone()));
        Ok(status)
    }

    pub async fn check_engine_health(&self) -> Result<EngineStatus> {
        let status = self.engine.health_check(&self.events).await?;
        #[cfg(feature = "desktop-sidecar")]
        if let Ok(settings) = self.db.get_settings() {
            if settings.engine_mode == "remote"
                && status.state == "remote"
                && status.server_version.is_some()
            {
                let _ = self.sync_flaresolverr_runtime(&settings).await;
            }
        }
        Ok(status)
    }

    /// 1-click chained setup: bootstrap JRE+Suwayomi if missing -> start sidecar -> add Keiyoushi index.pb if empty -> fetch extensions.
    #[cfg(feature = "desktop-sidecar")]
    pub async fn quick_setup_extensions(&self) -> Result<Vec<ExtensionInfo>> {
        let mut settings = self.db.get_settings()?;
        if settings.engine_mode == "remote" {
            return self.suwayomi.list_extensions().await;
        }

        let st = self.engine.status().await;
        let needs_flare = settings.flaresolverr_enabled
            && st.assets.flaresolverr_supported
            && !st.assets.flaresolverr_installed;
        if settings.engine_mode == "sidecar" {
            if !st.assets.jre_installed || !st.assets.suwayomi_installed || needs_flare {
                self.engine.bootstrap(&self.events).await?;
            }
        } else if needs_flare {
            self.engine.bootstrap(&self.events).await?;
        }

        let flare_status = self.flare_manager.ensure_started(&settings).await;
        let _ = self
            .events
            .send(CoreEvent::FlareSolverrStatus(flare_status.clone()));
        let effective_settings = flare_status.effective_settings(&settings);

        if settings.engine_mode == "sidecar" {
            let st2 = self.engine.status().await;
            if st2.state != "running" {
                self.engine.start(&effective_settings, &self.events).await?;
            }
        }

        if settings.extension_repos.is_empty() {
            settings.extension_repos = vec![
                "https://raw.githubusercontent.com/keiyoushi/extensions/repo/index.pb".to_string(),
            ];
            let _ = self.db.save_settings(&settings);
        }

        let _ = self
            .suwayomi
            .set_extension_repos(&settings.extension_repos)
            .await;
        let _ = self
            .suwayomi
            .apply_flaresolverr_settings(&effective_settings)
            .await;

        self.suwayomi.fetch_extensions().await
    }

    #[cfg(feature = "desktop-sidecar")]
    pub async fn install_ai_upscaler(&self) -> Result<UpscalerStatus> {
        self.upscaler.install(&self.events).await
    }
}
