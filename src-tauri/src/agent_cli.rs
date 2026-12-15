//! Headless CLI for AI agents: `clasho agent <cmd> [options]`.
//!
//! Prints one compact JSON object on stdout (success) or stderr (error).
//! Exit codes: 0 ok, 1 operation error, 2 usage error. Honors the same
//! isolation env vars as the desktop app (e.g. `CC_SWITCH_TEST_HOME`).

use std::io::Write;

pub const USAGE: &str = "usage: clasho agent <command> [options]

commands:
  help                              show this help
  version                           print app version as JSON
  takeover-status [--profile ID]    print Pi takeover status (default profile: default)
  takeover-preview --profile ID [--source-dir PATH] [--base-url URL] [--model ID]
                                    preview a takeover without writing
  takeover-register-intent --profile ID --preview ID --intent-key KEY
                                    register intent for a preview (required before apply);
                                    KEY must be 16-128 chars of [A-Za-z0-9_-]
  takeover-apply --operation ID     apply a previously previewed operation
  takeover-restore [--profile ID]   restore source defaults for a profile
  snapshot                          print the build-time workbench snapshot
  sessions                          error: sessions live in the desktop process

options use --name value or --name=value. Unknown options are an error.
Isolation: set CC_SWITCH_TEST_HOME (and HOME/USERPROFILE) to a temp dir
to keep commands away from real user configuration.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help,
    Version,
    Snapshot,
    Sessions,
    TakeoverStatus {
        profile_id: String,
    },
    TakeoverPreview {
        profile_id: String,
        source_dir: Option<String>,
        base_url: Option<String>,
        model_id: Option<String>,
    },
    TakeoverRegisterIntent {
        profile_id: String,
        preview_id: String,
        intent_key: String,
    },
    TakeoverApply {
        operation_id: String,
    },
    TakeoverRestore {
        profile_id: String,
    },
}

fn flag_value<'a>(
    args: &'a [String],
    i: &mut usize,
    inline: Option<&'a str>,
) -> Result<String, String> {
    if let Some(v) = inline {
        if v.is_empty() {
            return Err("missing value for option".to_string());
        }
        return Ok(v.to_string());
    }
    *i += 1;
    let value = args
        .get(*i)
        .cloned()
        .ok_or_else(|| "missing value for option".to_string())?;
    // An option-shaped next token means the value is missing, not literal:
    // `--profile --bogus` must be a usage error (exit 2), never a profile id.
    if value.starts_with("--") {
        return Err("missing value for option".to_string());
    }
    Ok(value)
}

/// Parse `agent` subcommand args (excluding the leading `agent` token).
pub fn parse(args: &[String]) -> Result<Command, String> {
    let Some(cmd) = args.first() else {
        return Err("missing command".to_string());
    };
    match cmd.as_str() {
        "help" | "-h" | "--help" => Ok(Command::Help),
        "version" => Ok(Command::Version),
        "snapshot" if args.len() == 1 => Ok(Command::Snapshot),
        "sessions" if args.len() == 1 => Ok(Command::Sessions),
        "takeover-status" | "takeover-restore" => {
            let mut profile = "default".to_string();
            let mut i = 1;
            while i < args.len() {
                let a = &args[i];
                let (name, inline) = split_flag(a);
                match name {
                    "--profile" => profile = flag_value(args, &mut i, inline)?,
                    _ => return Err(format!("unknown option: {a}")),
                }
                i += 1;
            }
            if cmd == "takeover-status" {
                Ok(Command::TakeoverStatus {
                    profile_id: profile,
                })
            } else {
                Ok(Command::TakeoverRestore {
                    profile_id: profile,
                })
            }
        }
        "takeover-preview" => {
            let mut profile: Option<String> = None;
            let mut source_dir = None;
            let mut base_url = None;
            let mut model_id = None;
            let mut i = 1;
            while i < args.len() {
                let a = &args[i];
                let (name, inline) = split_flag(a);
                match name {
                    "--profile" => profile = Some(flag_value(args, &mut i, inline)?),
                    "--source-dir" => source_dir = Some(flag_value(args, &mut i, inline)?),
                    "--base-url" => base_url = Some(flag_value(args, &mut i, inline)?),
                    "--model" => model_id = Some(flag_value(args, &mut i, inline)?),
                    _ => return Err(format!("unknown option: {a}")),
                }
                i += 1;
            }
            let profile_id = profile.ok_or("--profile is required for takeover-preview")?;
            Ok(Command::TakeoverPreview {
                profile_id,
                source_dir,
                base_url,
                model_id,
            })
        }
        "takeover-register-intent" => {
            let mut profile: Option<String> = None;
            let mut preview: Option<String> = None;
            let mut intent_key: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                let a = &args[i];
                let (name, inline) = split_flag(a);
                match name {
                    "--profile" => profile = Some(flag_value(args, &mut i, inline)?),
                    "--preview" => preview = Some(flag_value(args, &mut i, inline)?),
                    "--intent-key" => intent_key = Some(flag_value(args, &mut i, inline)?),
                    _ => return Err(format!("unknown option: {a}")),
                }
                i += 1;
            }
            Ok(Command::TakeoverRegisterIntent {
                profile_id: profile.ok_or("--profile is required for takeover-register-intent")?,
                preview_id: preview.ok_or("--preview is required for takeover-register-intent")?,
                intent_key: intent_key
                    .ok_or("--intent-key is required for takeover-register-intent")?,
            })
        }
        "takeover-apply" => {
            let mut operation: Option<String> = None;
            let mut i = 1;
            while i < args.len() {
                let a = &args[i];
                let (name, inline) = split_flag(a);
                match name {
                    "--operation" => operation = Some(flag_value(args, &mut i, inline)?),
                    _ => return Err(format!("unknown option: {a}")),
                }
                i += 1;
            }
            let operation_id = operation.ok_or("--operation is required for takeover-apply")?;
            Ok(Command::TakeoverApply { operation_id })
        }
        other => Err(format!("unknown command: {other}")),
    }
}

fn split_flag(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((name, value)) if name.starts_with("--") => (name, Some(value)),
        _ => (arg, None),
    }
}

/// Recursively replace credential-bearing fields before output reaches an
/// agent's context. Takeover previews embed the raw provider config
/// (`providerBefore`/`providerAfter`), which may contain a real API key;
/// the desktop command keeps the raw structure, the CLI never emits it.
fn redact(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, v) in map.iter_mut() {
                if is_sensitive_key(key) {
                    *v = serde_json::Value::String("[REDACTED]".to_string());
                } else {
                    redact(v);
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                redact(item);
            }
        }
        _ => {}
    }
}

fn is_sensitive_key(key: &str) -> bool {
    let normalized: String = key
        .to_lowercase()
        .chars()
        .filter(|c| *c != '-' && *c != '_')
        .collect();
    matches!(
        normalized.as_str(),
        "apikey"
            | "token"
            | "authorization"
            | "credential"
            | "credentials"
            | "privatekey"
            | "authkey"
            | "sessionkey"
    ) || normalized.ends_with("token")
        || normalized.ends_with("apikey")
        || normalized.contains("secret")
        || normalized.contains("password")
}

fn print_json(value: &serde_json::Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", value);
}

fn fail(message: &str) -> i32 {
    let value = serde_json::json!({ "error": message });
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "{}", value);
    1
}

/// Entry point from `main`: args exclude argv[0] and the leading `agent`.
pub fn run(args: &[String]) -> i32 {
    attach_parent_console();
    let command = match parse(args) {
        Ok(c) => c,
        Err(e) => {
            // Usage errors keep the same JSON shape as operation errors.
            let value = serde_json::json!({ "error": e, "usage": USAGE });
            let mut err = std::io::stderr().lock();
            let _ = writeln!(err, "{}", value);
            return 2;
        }
    };
    match command {
        Command::Help => {
            print_json(&serde_json::json!({ "command": "help", "usage": USAGE }));
            0
        }
        Command::Snapshot => {
            let mut value = serde_json::to_value(&*crate::workbench::SNAPSHOT)
                .unwrap_or(serde_json::Value::Null);
            redact(&mut value);
            print_json(&value);
            0
        }
        Command::Sessions => fail(
            "sessions are owned by the running desktop process; a separate CLI \
             process cannot observe the in-memory agent_workbench registry",
        ),
        Command::Version => {
            print_json(&serde_json::json!({
                "command": "version",
                "version": env!("CARGO_PKG_VERSION"),
            }));
            0
        }
        Command::TakeoverStatus { profile_id } => {
            match crate::pi_takeover::pi_takeover_status(profile_id) {
                Ok(status) => {
                    let mut value = serde_json::to_value(status).unwrap_or(serde_json::Value::Null);
                    redact(&mut value);
                    print_json(&value);
                    0
                }
                Err(e) => fail(&e),
            }
        }
        Command::TakeoverPreview {
            profile_id,
            source_dir,
            base_url,
            model_id,
        } => {
            let request = crate::pi_takeover::PiTakeoverPreviewRequest {
                profile_id,
                source_dir,
                base_url,
                model_id,
            };
            match crate::pi_takeover::pi_takeover_preview(request) {
                Ok(preview) => {
                    let mut value =
                        serde_json::to_value(preview).unwrap_or(serde_json::Value::Null);
                    redact(&mut value);
                    print_json(&value);
                    0
                }
                Err(e) => fail(&e),
            }
        }
        Command::TakeoverRegisterIntent {
            profile_id,
            preview_id,
            intent_key,
        } => {
            // Mirror operation_identity::validate_intent_key bounds so agents
            // get an actionable message instead of a bare error code.
            let key_ok = (16..=128).contains(&intent_key.len())
                && intent_key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
            if !key_ok {
                return fail("intent-key must be 16-128 chars of [A-Za-z0-9_-]");
            }
            match crate::pi_takeover::pi_takeover_register_intent(
                profile_id, preview_id, intent_key,
            ) {
                Ok(intent) => {
                    let mut value = serde_json::to_value(intent).unwrap_or(serde_json::Value::Null);
                    redact(&mut value);
                    print_json(&value);
                    0
                }
                Err(e) => fail(&e),
            }
        }
        Command::TakeoverApply { operation_id } => {
            match crate::pi_takeover::pi_takeover_apply_operation(operation_id) {
                Ok(status) => {
                    let mut value = serde_json::to_value(status).unwrap_or(serde_json::Value::Null);
                    redact(&mut value);
                    print_json(&value);
                    0
                }
                Err(e) => fail(&e),
            }
        }
        Command::TakeoverRestore { profile_id } => {
            match crate::pi_takeover::pi_takeover_restore(profile_id) {
                Ok(status) => {
                    let mut value = serde_json::to_value(status).unwrap_or(serde_json::Value::Null);
                    redact(&mut value);
                    print_json(&value);
                    0
                }
                Err(e) => fail(&e),
            }
        }
    }
}

#[cfg(windows)]
fn attach_parent_console() {
    // Release builds use the GUI subsystem; without this, stdout/stderr
    // would go nowhere when launched from an agent's terminal.
    unsafe {
        let _ = windows_sys::Win32::System::Console::AttachConsole(u32::MAX);
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_help_and_version() {
        assert_eq!(parse(&args(&["help"])), Ok(Command::Help));
        assert_eq!(parse(&args(&["--help"])), Ok(Command::Help));
        assert_eq!(parse(&args(&["version"])), Ok(Command::Version));
    }

    #[test]
    fn defaults_profile_and_supports_equals_form() {
        assert_eq!(
            parse(&args(&["takeover-status"])),
            Ok(Command::TakeoverStatus {
                profile_id: "default".to_string()
            })
        );
        assert_eq!(
            parse(&args(&["takeover-restore", "--profile=p2"])),
            Ok(Command::TakeoverRestore {
                profile_id: "p2".to_string()
            })
        );
    }

    #[test]
    fn preview_requires_profile() {
        assert!(parse(&args(&["takeover-preview"])).is_err());
        assert_eq!(
            parse(&args(&[
                "takeover-preview",
                "--profile",
                "default",
                "--model",
                "clasho-chat",
            ])),
            Ok(Command::TakeoverPreview {
                profile_id: "default".to_string(),
                source_dir: None,
                base_url: None,
                model_id: Some("clasho-chat".to_string()),
            })
        );
    }

    #[test]
    fn apply_requires_operation_and_unknowns_are_errors() {
        assert!(parse(&args(&["takeover-apply"])).is_err());
        assert!(parse(&args(&["nope"])).is_err());
        assert!(parse(&args(&["takeover-status", "--bogus"])).is_err());
        assert!(parse(&args(&["takeover-status", "--profile"])).is_err());
    }

    #[test]
    fn redacts_nested_fake_credentials() {
        let mut value = serde_json::json!({
            "providerBefore": {
                "apiKey": "sk-fake-123",
                "client_secret": "cs-fake-456",
                "name": "keep-me",
                "headers": { "Authorization": "Bearer abc" },
                "models": [{ "id": "m1", "contextWindow": 8192 }]
            },
            "nested": [{ "refresh_token": "r1" }, { "note": "keep" }]
        });
        redact(&mut value);
        let text = value.to_string();
        assert!(
            !text.contains("sk-fake-123"),
            "api key must not leak: {text}"
        );
        assert!(
            !text.contains("Bearer abc"),
            "auth header must not leak: {text}"
        );
        assert!(
            !text.contains("cs-fake-456"),
            "client secret must not leak: {text}"
        );
        assert_eq!(value["providerBefore"]["client_secret"], "[REDACTED]");
        assert!(!text.contains("r1"), "refresh token must not leak: {text}");
        assert_eq!(value["providerBefore"]["apiKey"], "[REDACTED]");
        assert_eq!(value["providerBefore"]["name"], "keep-me");
        assert_eq!(value["providerBefore"]["models"][0]["id"], "m1");
        assert_eq!(value["nested"][1]["note"], "keep");
    }

    #[test]
    fn option_shaped_values_are_rejected() {
        assert!(parse(&args(&["takeover-preview", "--profile", "--bogus"])).is_err());
        assert!(parse(&args(&["takeover-status", "--profile", "--bogus"])).is_err());
        assert!(parse(&args(&["takeover-status", "--profile="])).is_err());
        assert!(parse(&args(&["takeover-apply", "--operation", "--x"])).is_err());
    }

    #[test]
    fn register_intent_requires_all_flags() {
        assert!(parse(&args(&["takeover-register-intent", "--profile", "default"])).is_err());
        assert_eq!(
            parse(&args(&[
                "takeover-register-intent",
                "--profile",
                "default",
                "--preview",
                "p1",
                "--intent-key",
                "k1",
            ])),
            Ok(Command::TakeoverRegisterIntent {
                profile_id: "default".to_string(),
                preview_id: "p1".to_string(),
                intent_key: "k1".to_string(),
            })
        );
    }

    #[test]
    fn short_intent_key_fails_closed() {
        assert_eq!(
            run(&args(&[
                "takeover-register-intent",
                "--profile",
                "default",
                "--preview",
                "p1",
                "--intent-key",
                "short",
            ])),
            1
        );
    }

    #[test]
    fn parses_snapshot_and_sessions() {
        assert_eq!(parse(&args(&["snapshot"])), Ok(Command::Snapshot));
        assert_eq!(parse(&args(&["sessions"])), Ok(Command::Sessions));
        assert!(parse(&args(&["snapshot", "--bogus"])).is_err());
    }

    #[test]
    fn run_snapshot_and_sessions_follow_contract() {
        assert_eq!(run(&args(&["snapshot"])), 0);
        // Sessions are GUI-process state; the CLI must fail closed, not fake [].
        assert_eq!(run(&args(&["sessions"])), 1);
    }

    #[test]
    fn run_help_version_and_usage_exit_codes() {
        assert_eq!(run(&args(&["help"])), 0);
        assert_eq!(run(&args(&["version"])), 0);
        assert_eq!(run(&args(&["bogus"])), 2);
        assert_eq!(run(&[]), 2);
    }
}
