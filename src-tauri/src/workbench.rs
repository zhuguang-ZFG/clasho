//! Native authority for the workbench's release capabilities. No live configuration reads.

use chrono::{DateTime, Utc};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::LazyLock;
use tauri::webview::Webview;
#[cfg(target_os = "windows")]
use tauri::Manager;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Availability {
    Available,
    Unavailable,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum ServiceState {
    Unavailable,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Unavailable {
    state: ServiceState,
    reason: &'static str,
    explanation: &'static str,
}

impl Unavailable {
    const fn not_in_build(explanation: &'static str) -> Self {
        Self {
            state: ServiceState::Unavailable,
            reason: "not_in_build",
            explanation,
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
enum CommandAvailability {
    #[cfg(target_os = "windows")]
    Available {
        state: Availability,
    },
    Unavailable(Unavailable),
}

#[derive(Serialize)]
struct ServiceStatus {
    #[serde(flatten)]
    availability: Unavailable,
    since: DateTime<Utc>,
    retry: &'static str,
}

#[derive(Serialize)]
struct NavigationEntry {
    id: &'static str,
    label: &'static str,
    availability: Availability,
    reason: Option<&'static str>,
    attention: Option<()>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Navigation {
    sections: [NavigationEntry; 6],
    active_section: &'static str,
    settings_section: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Build {
    version: &'static str,
    build_id: Option<&'static str>,
    channel: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkbenchSnapshot {
    schema_version: u8,
    snapshot_id: String,
    captured_at: DateTime<Utc>,
    data_generation: String,
    app: Build,
    gateway: ServiceStatus,
    network: ServiceStatus,
    navigation: Navigation,
    summary: serde_json::Value,
    commands: BTreeMap<&'static str, CommandAvailability>,
    notices: [(); 0],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkbenchProjection {
    #[serde(flatten)]
    snapshot: &'static WorkbenchSnapshot,
    geometry_epoch: Option<u64>,
}

#[cfg(target_os = "windows")]
const READER_BUNDLED: bool = crate::document_reader::BUNDLED;
#[cfg(not(target_os = "windows"))]
const READER_BUNDLED: bool = false;

static SNAPSHOT: LazyLock<WorkbenchSnapshot> = LazyLock::new(|| {
    let captured_at = Utc::now();
    let unavailable = |reason| ServiceStatus {
        availability: Unavailable::not_in_build(reason),
        since: captured_at,
        retry: "none",
    };
    let sections = [
        ("agent", "workbench.agent", None),
        (
            "channels",
            "workbench.channels",
            Some("workbench.channelsReason"),
        ),
        (
            "network",
            "workbench.network",
            Some("workbench.networkReason"),
        ),
        (
            "requests",
            "workbench.requests",
            Some("workbench.requestsReason"),
        ),
        (
            "documents",
            "workbench.documents",
            (!READER_BUNDLED).then_some("workbench.documentsReason"),
        ),
        ("settings", "workbench.settings", None),
    ]
    .map(|(id, label, reason)| NavigationEntry {
        id,
        label,
        availability: if reason.is_some() {
            Availability::Unavailable
        } else {
            Availability::Available
        },
        reason,
        attention: None,
    });
    let commands = [
        (
            &[
                "gateway.start",
                "gateway.stop",
                "agent.takeover",
                "agent.restore",
                "agent.verify",
            ][..],
            "workbench.gatewayReason",
        ),
        (
            &["channel.save", "channel.trial", "channel.revoke"][..],
            "workbench.channelsReason",
        ),
        (
            &[
                "network.import",
                "network.apply",
                "network.mode.set",
                "network.node.select",
            ][..],
            "workbench.networkReason",
        ),
        (&["reader.mount"][..], "workbench.documentsReason"),
        (&["welfare.checkin"][..], "workbench.welfare.noConnector"),
        (&["legacy.import"][..], "workbench.unavailable"),
        (&["update.check"][..], "autoUpdate.channelUnavailable"),
    ]
    .into_iter()
    .flat_map(|(keys, reason)| {
        keys.iter().map(move |&key| {
            (
                key,
                CommandAvailability::Unavailable(Unavailable::not_in_build(reason)),
            )
        })
    })
    .collect::<BTreeMap<_, _>>();
    #[cfg(target_os = "windows")]
    let commands = {
        let mut commands = commands;
        if READER_BUNDLED {
            commands.insert(
                "reader.mount",
                CommandAvailability::Available {
                    state: Availability::Available,
                },
            );
        }
        commands.insert(
            "agent.sessions",
            CommandAvailability::Available {
                state: Availability::Available,
            },
        );
        commands.insert(
            "welfare.manage",
            CommandAvailability::Available {
                state: Availability::Available,
            },
        );
        commands
    };
    let unknown = serde_json::json!({ "value": null, "observedAt": null });
    WorkbenchSnapshot {
        schema_version: 1,
        snapshot_id: uuid::Uuid::new_v4().to_string(),
        data_generation: uuid::Uuid::new_v4().to_string(),
        captured_at,
        app: Build {
            version: env!("CARGO_PKG_VERSION"),
            build_id: option_env!("CLASHO_BUILD_ID"),
            channel: "dev",
        },
        gateway: unavailable("workbench.gatewayReason"),
        network: unavailable("workbench.networkReason"),
        navigation: Navigation {
            sections,
            active_section: "agent",
            settings_section: None,
        },
        summary: serde_json::json!({
            "agent": { "profiles": unknown, "unverified": unknown, "needsReload": unknown,
                       "pendingRestore": unknown, "conflicts": unknown },
            "channels": { "total": unknown, "degraded": unknown },
            "requests": { "inFlight": unknown, "unattributed": unknown },
            "documents": { "openSessions": unknown },
        }),
        commands,
        notices: [],
    }
});

#[tauri::command]
pub(crate) fn get_workbench_snapshot(
    webview: Webview,
) -> Result<WorkbenchProjection, &'static str> {
    if webview.label() != "main" {
        return Err("workbench_access_denied");
    }
    Ok(WorkbenchProjection {
        snapshot: &SNAPSHOT,
        #[cfg(target_os = "windows")]
        geometry_epoch: Some(crate::document_reader::epoch(webview.app_handle())),
        #[cfg(not(target_os = "windows"))]
        geometry_epoch: None,
    })
}

const STATUS_TEXT: &[(&str, [&str; 3])] =
    include!(concat!(env!("OUT_DIR"), "/workbench_status_text.rs"));

/// Localized presentation of the same facts for the native menu, tooltip and panel.
pub(crate) fn tray_status_lines(language: &str) -> [String; 2] {
    let labels = STATUS_TEXT
        .iter()
        .find(|(code, _)| *code == language)
        .unwrap_or(&STATUS_TEXT[0])
        .1;
    [
        (&SNAPSHOT.gateway, labels[0]),
        (&SNAPSHOT.network, labels[1]),
    ]
    .map(|(service, name)| {
        let state = match service.availability.state {
            ServiceState::Unavailable => labels[2],
        };
        format!("{name}: {state}")
    })
}
