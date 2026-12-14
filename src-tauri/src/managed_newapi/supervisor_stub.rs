//! Non-Windows stand-in for the managed NewAPI supervisor.
//!
//! The managed backend is a pinned Windows x64 build, so every other platform
//! reports `unavailable` and never starts, stops or probes a process.

use std::{path::Path, sync::Arc};

use serde::Serialize;
use uuid::Uuid;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    pub(crate) state: &'static str,
    pub(crate) reason: &'static str,
    pub(crate) instance_id: Option<Uuid>,
    pub(crate) version: Option<String>,
    pub(crate) executable_sha256: Option<String>,
    pub(crate) port: Option<u16>,
    pub(crate) last_verified_unix: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ManagedChannel {
    pub id: i64,
    pub name: String,
    pub status: i64,
    pub channel_type: i64,
    pub group: String,
    pub models: String,
    pub base_url: String,
    pub key_configured: bool,
    pub usage_available: bool,
    pub usage: super::ManagedChannelUsage,
    pub tested_at: i64,
    pub response_time_ms: i64,
}

pub(crate) struct ManagedChannelCreate {
    pub name: String,
    pub channel_type: i64,
    pub group: String,
    pub models: Vec<String>,
    pub base_url: String,
    pub key: String,
    pub status: i64,
}

#[derive(Default)]
pub(crate) struct ManagedBackend {
    _private: (),
}

impl ManagedBackend {
    pub(crate) fn verify_call_token(
        &self,
        _token: &super::channel_credential::SecretBytes,
    ) -> Result<(), super::channel_credential::VerifyError> {
        Err(super::channel_credential::VerifyError::BackendUnavailable)
    }

    pub(crate) fn trial_target(&self) -> Result<super::channel_trial::TrialTarget, &'static str> {
        Err("managed_backend_unavailable")
    }

    pub(crate) fn managed_channel_test(
        &self,
        _channel_id: i64,
        _model: &str,
    ) -> Result<super::ManagedChannelTestResult, &'static str> {
        Err("managed_backend_unavailable")
    }

    pub(crate) fn managed_request_log(
        &self,
        _request_id: &str,
    ) -> Result<super::ManagedRequestRecord, &'static str> {
        Err("managed_backend_unavailable")
    }

    pub(crate) fn snapshot(&self, resource_dir: &Path, config_dir: &Path) -> Snapshot {
        let facts = super::resolve_bundle(resource_dir, config_dir)
            .ok()
            .map(|bundle| {
                (
                    bundle.version().to_owned(),
                    bundle.executable_sha256().to_owned(),
                )
            });
        Snapshot {
            state: "unavailable",
            reason: "managed_backend_unsupported_platform",
            instance_id: None,
            version: facts.as_ref().map(|(version, _)| version.clone()),
            executable_sha256: facts.map(|(_, sha256)| sha256),
            port: None,
            last_verified_unix: None,
        }
    }

    pub(crate) fn start(self: &Arc<Self>, resource_dir: &Path, config_dir: &Path) -> Snapshot {
        self.snapshot(resource_dir, config_dir)
    }

    pub(crate) fn stop(&self) -> Snapshot {
        Snapshot {
            state: "unavailable",
            reason: "managed_backend_unsupported_platform",
            instance_id: None,
            version: None,
            executable_sha256: None,
            port: None,
            last_verified_unix: None,
        }
    }

    pub(crate) fn shutdown(&self) {}

    pub(crate) fn managed_channel_list(&self) -> Result<Vec<ManagedChannel>, &'static str> {
        Err("managed_backend_not_running")
    }

    pub(crate) fn managed_channel_update(
        &self,
        _channel_id: i64,
        _name: &str,
        _channel_type: i64,
        _group: &str,
        _models: &[String],
        _base_url: &str,
    ) -> Result<ManagedChannel, &'static str> {
        Err("managed_backend_not_running")
    }

    pub(crate) fn managed_channel_delete(&self, _channel_id: i64) -> Result<(), &'static str> {
        Err("managed_backend_not_running")
    }

    pub(crate) fn managed_channel_create(
        &self,
        _client_token: &str,
        _create: &ManagedChannelCreate,
    ) -> Result<ManagedChannel, &'static str> {
        Err("managed_backend_not_running")
    }

    pub(crate) fn managed_channel_set_status(
        &self,
        _channel_id: i64,
        _status: i64,
    ) -> Result<i64, &'static str> {
        Err("managed_backend_not_running")
    }
}
