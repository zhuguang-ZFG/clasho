use std::{env, fs, path::PathBuf};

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
        let labels = ["gateway", "networkProxy", "unavailable"].map(|key| {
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

fn main() {
    write_workbench_status_text();
    println!("cargo:rerun-if-env-changed=CLASHO_BUILD_ID");
    tauri_build::build();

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
