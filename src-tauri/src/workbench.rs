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
    #[cfg(target_os = "windows")]
    Unknown,
    Unavailable,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusDetail {
    state: ServiceState,
    reason: &'static str,
    explanation: &'static str,
}

impl StatusDetail {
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
    Unavailable(StatusDetail),
}

#[derive(Serialize)]
struct ServiceStatus {
    #[serde(flatten)]
    availability: StatusDetail,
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
    sections: [NavigationEntry; 3],
    active_section: &'static str,
    settings_section: Option<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Build {
    version: &'static str,
    build_id: Option<&'static str>,
    channel: &'static str,
    license: &'static str,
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

pub(crate) static SNAPSHOT: LazyLock<WorkbenchSnapshot> = LazyLock::new(|| {
    let captured_at = Utc::now();
    let channel = match option_env!("CLASHO_BUILD_CHANNEL") {
        Some("preview") => "preview",
        Some("stable") => "stable",
        _ => "dev",
    };
    // Pi can start a session gateway. Build capabilities cannot attest to its health.
    let gateway = ServiceStatus {
        #[cfg(target_os = "windows")]
        availability: StatusDetail {
            state: ServiceState::Unknown,
            reason: "not_observed",
            explanation: "workbench.gatewayUnobserved",
        },
        #[cfg(not(target_os = "windows"))]
        availability: StatusDetail::not_in_build("workbench.gatewayReason"),
        since: captured_at,
        retry: "none",
    };
    let sections = [
        ("agent", "workbench.agent", None),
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
        (&["reader.mount"][..], "workbench.documentsReason"),
        (&["legacy.import"][..], "workbench.unavailable"),
        (&["update.check"][..], "autoUpdate.channelUnavailable"),
    ]
    .into_iter()
    .flat_map(|(keys, reason)| {
        keys.iter().map(move |&key| {
            (
                key,
                CommandAvailability::Unavailable(StatusDetail::not_in_build(reason)),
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
            channel,
            license: env!("CARGO_PKG_LICENSE"),
        },
        gateway,
        navigation: Navigation {
            sections,
            active_section: "agent",
            settings_section: None,
        },
        summary: serde_json::json!({
            "agent": { "profiles": unknown, "unverified": unknown, "needsReload": unknown,
                       "pendingRestore": unknown, "conflicts": unknown },
            "channels": { "total": unknown, "degraded": unknown },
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
pub(crate) fn tray_status_lines(language: &str) -> [String; 1] {
    let labels = STATUS_TEXT
        .iter()
        .find(|(code, _)| *code == language)
        .unwrap_or(&STATUS_TEXT[0])
        .1;
    [(&SNAPSHOT.gateway, labels[0])].map(|(service, name)| {
        let state = match service.availability.state {
            ServiceState::Unavailable => labels[1],
            #[cfg(target_os = "windows")]
            ServiceState::Unknown => labels[2],
        };
        format!("{name}: {state}")
    })
}

/// Whitelisted facts for a user-exported diagnostics report. Never includes
/// configuration, credentials, paths, URLs, document content or log lines.
pub(crate) fn diagnostics_report() -> serde_json::Value {
    let navigation = SNAPSHOT
        .navigation
        .sections
        .iter()
        .map(|section| {
            serde_json::json!({
                "id": section.id,
                "availability": section.availability,
                "reason": section.reason,
            })
        })
        .collect::<Vec<_>>();
    let commands = SNAPSHOT
        .commands
        .iter()
        .map(|(id, availability)| match availability {
            #[cfg(target_os = "windows")]
            CommandAvailability::Available { state } => {
                serde_json::json!({ "id": id, "state": state })
            }
            CommandAvailability::Unavailable(unavailable) => serde_json::json!({
                "id": id,
                "state": unavailable.state,
                "reason": unavailable.reason,
                "explanation": unavailable.explanation,
            }),
        })
        .collect::<Vec<_>>();
    serde_json::json!({
        "schemaVersion": 1,
        "generatedAt": Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "app": {
            "version": SNAPSHOT.app.version,
            "buildId": SNAPSHOT.app.build_id,
            "channel": SNAPSHOT.app.channel,
            "license": SNAPSHOT.app.license,
        },
        "platform": {
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
        },
        "snapshot": {
            "schemaVersion": SNAPSHOT.schema_version,
            "capturedAt": SNAPSHOT.captured_at,
            "gateway": {
                "state": SNAPSHOT.gateway.availability.state,
                "reason": SNAPSHOT.gateway.availability.reason,
                "explanation": SNAPSHOT.gateway.availability.explanation,
                "since": SNAPSHOT.gateway.since,
                "retry": SNAPSHOT.gateway.retry,
            },
            "navigation": navigation,
            "commands": commands,
        },
        "logs": { "included": false }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted_keys(value: &serde_json::Value) -> Vec<&str> {
        let mut keys = value
            .as_object()
            .expect("value is an object")
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn diagnostics_report_is_whitelisted_and_excludes_secrets() {
        let report = diagnostics_report();
        assert_eq!(
            sorted_keys(&report),
            [
                "app",
                "generatedAt",
                "logs",
                "platform",
                "schemaVersion",
                "snapshot"
            ]
        );
        assert_eq!(
            sorted_keys(&report["app"]),
            ["buildId", "channel", "license", "version"]
        );
        assert_eq!(sorted_keys(&report["platform"]), ["arch", "os"]);
        assert_eq!(sorted_keys(&report["logs"]), ["included"]);
        assert_eq!(
            sorted_keys(&report["snapshot"]),
            [
                "capturedAt",
                "commands",
                "gateway",
                "navigation",
                "schemaVersion"
            ]
        );
        assert_eq!(
            sorted_keys(&report["snapshot"]["gateway"]),
            ["explanation", "reason", "retry", "since", "state"]
        );
        assert_eq!(report["logs"]["included"], false);
        assert_eq!(report["app"]["version"], env!("CARGO_PKG_VERSION"));
        assert!(report["snapshot"].get("snapshotId").is_none());
        assert!(report["snapshot"].get("dataGeneration").is_none());
        let text = report.to_string();
        for forbidden in [
            "snapshotId",
            "dataGeneration",
            "token",
            "secret",
            "baseUrl",
            "http://",
            "https://",
            "sourceDir",
            "workspace",
            "documentContent",
        ] {
            assert!(!text.contains(forbidden), "report leaked {forbidden}");
        }
        assert_eq!(
            report["snapshot"]["commands"]
                .as_array()
                .expect("commands are an array")
                .len(),
            SNAPSHOT.commands.len()
        );
        for command in report["snapshot"]["commands"]
            .as_array()
            .expect("commands are an array")
        {
            let keys = sorted_keys(command);
            assert!(
                keys == ["explanation", "id", "reason", "state"] || keys == ["id", "state"],
                "unexpected command key in {keys:?}"
            );
        }
        for section in report["snapshot"]["navigation"]
            .as_array()
            .expect("navigation is an array")
        {
            assert_eq!(sorted_keys(section), ["availability", "id", "reason"]);
        }
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn session_gateway_has_no_runtime_observation_in_build_snapshot() {
        let report = diagnostics_report();
        assert_eq!(report["snapshot"]["gateway"]["state"], "unknown");
        assert_eq!(report["snapshot"]["gateway"]["reason"], "not_observed");
        assert_eq!(tray_status_lines("zh"), ["Agent 网关: 未确认"]);
    }

    #[test]
    fn snapshot_exposes_explicit_build_identity() {
        let value = serde_json::to_value(&*SNAPSHOT).unwrap();
        let app = value["app"].as_object().unwrap();
        let mut keys = app.keys().map(String::as_str).collect::<Vec<_>>();
        keys.sort_unstable();
        assert_eq!(keys, ["buildId", "channel", "license", "version"]);
        assert_eq!(app["buildId"], serde_json::Value::Null);
        assert_eq!(app["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(app["license"], env!("CARGO_PKG_LICENSE"));
        assert_eq!(app["channel"], SNAPSHOT.app.channel);
        let section_ids = value["navigation"]["sections"]
            .as_array()
            .expect("navigation sections are an array")
            .iter()
            .map(|section| section["id"].as_str().expect("section id is a string"))
            .collect::<Vec<_>>();
        assert_eq!(section_ids, ["agent", "documents", "settings"]);
    }
}
