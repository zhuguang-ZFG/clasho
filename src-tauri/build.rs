use std::{env, fs, path::PathBuf};

mod reader_assets_build;

fn write_workbench_status_text() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"));
    let locales = root.join("../src/i18n/locales");
    let mut source = String::from("&[\n");
    for locale in ["en", "zh", "zh-TW", "de", "ja", "ko", "ru", "tr"] {
        let file = locales.join(format!("{locale}.json"));
        println!("cargo:rerun-if-changed={}", file.display());
        let json: serde_json::Value =
            serde_json::from_slice(&fs::read(&file).expect("workbench locale file"))
                .expect("valid workbench locale JSON");
        let workbench = &json["workbench"];
        let labels = ["gateway", "unavailable", "unknown"].map(|key| {
            workbench[key]
                .as_str()
                .expect("localized workbench status label")
        });
        source.push_str(&format!("    ({locale:?}, {labels:?}),\n"));
    }
    source.push_str("]\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(out.join("workbench_status_text.rs"), source).expect("write workbench status labels");
}

/// Keep the IPC names and their grant groups next to the actual handler registration.
fn application_manifest() -> tauri_build::AppManifest {
    const REGISTRY: &str = "src/lib.rs";
    println!("cargo:rerun-if-changed={REGISTRY}");
    let source = fs::read_to_string(REGISTRY).expect("read application command registry");
    let (_, handlers) = source
        .split_once(".invoke_handler(tauri::generate_handler![")
        .expect("find application command registry");
    let (handlers, _) = handlers.split_once("])").expect("close command registry");

    #[derive(Clone, Copy)]
    enum Audience {
        Main,
        Tray,
        Shared,
        Reader,
    }

    let mut audience = None;
    let mut names = std::collections::BTreeSet::new();
    let mut main = Vec::new();
    let mut tray = Vec::new();
    let mut reader = Vec::new();
    let mut windows_only = false;
    let windows = env::var("CARGO_CFG_TARGET_OS").is_ok_and(|target| target == "windows");
    for line in handlers.lines().map(str::trim) {
        if let Some(group) = line.strip_prefix("// IPC: ") {
            audience = Some(match group {
                "main" => Audience::Main,
                "tray-panel" => Audience::Tray,
                "shared" => Audience::Shared,
                "reader" => Audience::Reader,
                _ => panic!("unknown IPC audience: {group}"),
            });
            continue;
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line == r#"#[cfg(target_os = "windows")]"# {
            assert!(!windows_only, "duplicate command platform attribute");
            windows_only = true;
            continue;
        }
        if std::mem::take(&mut windows_only) && !windows {
            continue;
        }
        let path = line
            .strip_suffix(',')
            .expect("expected one command per line");
        assert!(
            path.split("::").all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
            }),
            "invalid IPC command path: {path}"
        );
        let name = path.rsplit("::").next().unwrap();
        assert!(names.insert(name), "duplicate IPC command: {name}");
        match audience.expect("declare an IPC audience before its commands") {
            Audience::Main => main.push(name),
            Audience::Tray => tray.push(name),
            Audience::Shared => {
                main.push(name);
                tray.push(name);
            }
            Audience::Reader => reader.push(name),
        }
    }
    assert!(!main.is_empty() && !tray.is_empty(), "missing IPC grants");

    let path = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"))
        .join("application-ipc.json");
    let mut grants = vec![
        serde_json::json!({ "identifier": "main-commands", "commands": { "allow": main } }),
        serde_json::json!({ "identifier": "tray-panel-commands", "commands": { "allow": tray } }),
    ];
    if !reader.is_empty() {
        grants.push(
            serde_json::json!({ "identifier": "reader-commands", "commands": { "allow": reader } }),
        );
    }
    let permissions = serde_json::json!({ "permission": grants });
    fs::write(&path, permissions.to_string()).expect("write application IPC permissions");
    // Tauri takes a static glob. Escape metacharacters in the Cargo output directory.
    let mut pattern = String::new();
    for ch in path.to_str().expect("UTF-8 Cargo output path").chars() {
        match ch {
            '\\' if cfg!(windows) => pattern.push('/'),
            '[' | ']' | '?' | '*' => {
                pattern.push('[');
                pattern.push(ch);
                pattern.push(']');
            }
            _ => pattern.push(ch),
        }
    }
    let commands: Vec<&'static str> = names
        .into_iter()
        .map(|name| &*name.to_owned().leak())
        .collect();
    tauri_build::AppManifest::new()
        .commands(commands.leak())
        .permissions_path_pattern(pattern.leak())
}

fn main() {
    write_workbench_status_text();
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|target| target == "windows")
        && env::var_os("CARGO_FEATURE_BUNDLED_READER").is_some()
    {
        reader_assets_build::write_manifest();
    }
    println!("cargo:rerun-if-env-changed=CLASHO_BUILD_ID");
    println!("cargo:rerun-if-env-changed=CLASHO_BUILD_CHANNEL");
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(application_manifest()))
        .unwrap_or_else(|error| panic!("build Tauri application permissions: {error:#}"));

    // Windows: Embed Common Controls v6 manifest for test binaries
    //
    // When running `cargo test`, the generated test executables don't include
    // the standard Tauri application manifest. Without Common Controls v6,
    // `tauri::test` calls fail with STATUS_ENTRYPOINT_NOT_FOUND.
    //
    // This workaround:
    // 1. Embeds the manifest into test binaries via /MANIFEST:EMBED
    // 2. Uses /MANIFEST:NO for the main binary to avoid duplicate resources
    //    (Tauri already handles manifest embedding for the app binary)
    #[cfg(target_os = "windows")]
    {
        let manifest_path = std::path::PathBuf::from(
            std::env::var("CARGO_MANIFEST_DIR").expect("missing CARGO_MANIFEST_DIR"),
        )
        .join("common-controls.manifest");
        let manifest_arg = format!("/MANIFESTINPUT:{}", manifest_path.display());

        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg={}", manifest_arg);
        // Avoid duplicate manifest resources in binary builds.
        println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
        println!("cargo:rerun-if-changed={}", manifest_path.display());
    }
}
