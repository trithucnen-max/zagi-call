//! Priority-ordered AI ProviderRouter with automatic retry-once on malformed JSON and fallback.

use crate::ai::cli::{probe_cli, resolve_cli_binary, run_cli};
use crate::ai::http::run_http_api;
use crate::ai::provider::{
    AiConfig, AiError, AiRequest, AiResponse, ProviderKind, ProviderProbe, ProviderStatus,
};
use std::collections::HashMap;
use tokio::sync::watch;

/// Routes AI requests across local subscription CLIs and BYOK HTTP APIs.
#[derive(Clone, Debug)]
pub struct ProviderRouter {
    pub config: AiConfig,
    pub api_keys: HashMap<ProviderKind, String>,
}

impl ProviderRouter {
    pub fn new(config: AiConfig, api_keys: HashMap<ProviderKind, String>) -> Self {
        Self { config, api_keys }
    }

    /// Probes all configured providers in priority order for Settings -> AI display.
    pub async fn probe_all(&self) -> Vec<ProviderProbe> {
        let mut out = Vec::with_capacity(self.config.priority.len());
        for &kind in &self.config.priority {
            if kind.is_cli() {
                let custom = self.config.cli_paths.get(&kind).map(|p| p.as_path());
                let (status, resolved_path) = probe_cli(kind, custom).await;
                out.push(ProviderProbe {
                    kind,
                    label: kind.display_name().to_string(),
                    status,
                    resolved_path,
                });
            } else {
                let has_key = self
                    .api_keys
                    .get(&kind)
                    .map(|k| !k.trim().is_empty())
                    .unwrap_or(false);
                let status = if has_key {
                    ProviderStatus::Ready {
                        detail: "API key configured".into(),
                    }
                } else {
                    ProviderStatus::NoApiKey
                };
                out.push(ProviderProbe {
                    kind,
                    label: kind.display_name().to_string(),
                    status,
                    resolved_path: None,
                });
            }
        }
        out
    }

    /// Executes `req` trying providers in priority order (optionally preferring HTTP APIs for scheduled runs).
    /// Retries once on malformed JSON before falling back to the next provider.
    pub async fn complete(
        &self,
        req: &AiRequest,
        scheduled: bool,
        cancel: watch::Receiver<bool>,
    ) -> Result<AiResponse, AiError> {
        if !self.config.enabled {
            return Err(AiError::NotAvailable("AI features are disabled".into()));
        }
        if *cancel.borrow() {
            return Err(AiError::Cancelled);
        }

        let order = self.effective_order(scheduled);
        let mut attempts: Vec<(ProviderKind, String)> = Vec::new();

        for kind in order {
            if *cancel.borrow() {
                return Err(AiError::Cancelled);
            }

            let res = self.run_single(kind, req, cancel.clone()).await;
            match res {
                Ok(resp) => return Ok(resp),
                Err(AiError::Cancelled) => return Err(AiError::Cancelled),
                Err(AiError::InvalidJson(first_err)) => {
                    // Retry once with an explicit JSON reminder before falling back.
                    let mut retry_req = req.clone();
                    retry_req.user_prompt.push_str(
                        "\n\nIMPORTANT: Return ONLY a valid raw JSON object without extra prose.",
                    );
                    match self.run_single(kind, &retry_req, cancel.clone()).await {
                        Ok(resp) => return Ok(resp),
                        Err(AiError::Cancelled) => return Err(AiError::Cancelled),
                        Err(retry_err) => {
                            attempts.push((kind, format!("{first_err}; retry: {retry_err}")));
                        }
                    }
                }
                Err(err) => {
                    attempts.push((kind, err.to_string()));
                }
            }
        }

        Err(AiError::AllProvidersFailed(attempts))
    }

    fn effective_order(&self, scheduled: bool) -> Vec<ProviderKind> {
        if scheduled && self.config.prefer_api_for_scheduled {
            let mut apis: Vec<ProviderKind> = self
                .config
                .priority
                .iter()
                .copied()
                .filter(|k| !k.is_cli())
                .collect();
            let clis: Vec<ProviderKind> = self
                .config
                .priority
                .iter()
                .copied()
                .filter(|k| k.is_cli())
                .collect();
            apis.extend(clis);
            apis
        } else {
            self.config.priority.clone()
        }
    }

    async fn run_single(
        &self,
        kind: ProviderKind,
        req: &AiRequest,
        cancel: watch::Receiver<bool>,
    ) -> Result<AiResponse, AiError> {
        let model = self.config.models.get(&kind).map(|s| s.as_str());
        if kind.is_cli() {
            let custom = self.config.cli_paths.get(&kind).map(|p| p.as_path());
            let Some(bin) = resolve_cli_binary(kind, custom) else {
                return Err(AiError::NotAvailable(format!(
                    "{} not installed",
                    kind.display_name()
                )));
            };
            run_cli(kind, &bin, model, req, cancel).await
        } else {
            let Some(key) = self.api_keys.get(&kind).filter(|k| !k.trim().is_empty()) else {
                return Err(AiError::NotAvailable("no API key".into()));
            };
            run_http_api(kind, key, model, req, cancel).await
        }
    }
}
