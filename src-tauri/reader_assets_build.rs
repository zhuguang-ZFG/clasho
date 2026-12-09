use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

const RESOURCE_NOTICES: &[&str] = &[
    "pdf-resources/cmaps/LICENSE",
    "pdf-resources/iccs/LICENSE",
    "pdf-resources/standard_fonts/LICENSE_FOXIT",
    "pdf-resources/standard_fonts/LICENSE_LIBERATION",
    "pdf-resources/wasm/LICENSE_JBIG2",
    "pdf-resources/wasm/LICENSE_OPENJPEG",
    "pdf-resources/wasm/LICENSE_QCMS",
    "pdf-resources/wasm/LICENSE_PDFJS_JBIG2",
    "pdf-resources/wasm/LICENSE_PDFJS_OPENJPEG",
    "pdf-resources/wasm/LICENSE_PDFJS_QCMS",
];

fn write_if_changed(path: &Path, bytes: &[u8]) {
    if !fs::read(path).is_ok_and(|old| old == bytes) {
        fs::write(path, bytes).expect("write embedded reader asset");
    }
}

fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

fn mime(path: &str) -> Option<&'static str> {
    if !path.split('/').all(safe_name) {
        return None;
    }
    if path == "index.html" {
        return Some("text/html; charset=utf-8");
    }
    if path == "reader-manifest.json" {
        return Some("application/json; charset=utf-8");
    }
    let (group, name) = path.rsplit_once('/')?;
    if name.starts_with("LICENSE")
        && (group == "pdf-resources" || group.starts_with("pdf-resources/"))
    {
        return Some("text/plain; charset=utf-8");
    }
    let (_, ext) = name.rsplit_once('.')?;
    Some(match (group, ext) {
        ("assets", "js" | "mjs") => "text/javascript; charset=utf-8",
        ("assets", "css") => "text/css; charset=utf-8",
        ("assets", "svg") => "image/svg+xml",
        ("assets", "png") => "image/png",
        ("pdf-resources/cmaps", "bcmap") => "application/octet-stream",
        ("pdf-resources/iccs", "icc") => "application/vnd.iccprofile",
        ("pdf-resources/standard_fonts", "pfb") => "application/octet-stream",
        ("pdf-resources/standard_fonts", "ttf") => "font/ttf",
        ("pdf-resources/wasm", "wasm") if !name.starts_with("quickjs") => "application/wasm",
        ("pdf-resources/wasm", "js") if name.ends_with("_nowasm_fallback.js") => {
            "text/javascript; charset=utf-8"
        }
        _ => return None,
    })
}

fn verify_sources(root: &Path, hashes: &[u8]) {
    const MODULE: &str = "modules/document-reader";
    let mut expected: BTreeMap<String, String> =
        serde_json::from_slice(hashes).expect("reader source hashes");
    let source = root.join(MODULE).join("src");
    println!("cargo:rerun-if-changed={}", source.display());
    let module_paths = [
        "index.html",
        "package.json",
        "package-lock.json",
        "vite.config.js",
        "scripts/stage-pdf-assets.mjs",
        "scripts/reader-manifest.mjs",
        "scripts/LICENSE.marked-footnote",
    ];
    let mut paths: Vec<_> = module_paths
        .into_iter()
        .map(|path| format!("{MODULE}/{path}"))
        .collect();
    for entry in fs::read_dir(&source).expect("read shared reader source directory") {
        let entry = entry.expect("read reader source entry");
        let name = entry
            .file_name()
            .into_string()
            .expect("UTF-8 reader source name");
        assert!(
            safe_name(&name) && entry.file_type().expect("reader source metadata").is_file(),
            "unexpected reader source: {name}"
        );
        paths.push(format!("{MODULE}/src/{name}"));
    }
    paths.push("src/lib/api/nativeReaderFiles.ts".into());
    for name in paths {
        let path = root.join(&name);
        println!("cargo:rerun-if-changed={}", path.display());
        let data = fs::read(path).expect("read desktop reader input");
        let digest = format!("{:x}", Sha256::digest(data));
        assert_eq!(expected.remove(&name).as_deref(), Some(digest.as_str()), "stale embedded reader input {name}; run npm --prefix modules/document-reader run build:desktop");
    }
    assert!(
        expected.is_empty(),
        "unexpected inputs in reader source manifest"
    );
}

fn collect(directory: &Path, prefix: &str, assets: &mut BTreeMap<String, (&'static str, PathBuf)>) {
    println!("cargo:rerun-if-changed={}", directory.display());
    for entry in fs::read_dir(directory).expect("read staged desktop reader assets") {
        let entry = entry.expect("read staged asset entry");
        let name = entry
            .file_name()
            .into_string()
            .expect("UTF-8 staged asset name");
        assert!(safe_name(&name), "invalid staged reader asset name: {name}");
        if prefix.is_empty() && name == "source-hashes.json" {
            continue;
        }
        let key = format!("{prefix}{name}");
        let kind = entry.file_type().expect("staged asset metadata");
        if kind.is_dir() {
            assert!(
                matches!(
                    key.as_str(),
                    "assets"
                        | "pdf-resources"
                        | "pdf-resources/cmaps"
                        | "pdf-resources/iccs"
                        | "pdf-resources/standard_fonts"
                        | "pdf-resources/wasm"
                ),
                "unexpected reader asset directory: {key}"
            );
            collect(&entry.path(), &format!("{key}/"), assets);
        } else {
            assert!(kind.is_file(), "not a regular staged reader asset: {key}");
            let mime =
                mime(&key).unwrap_or_else(|| panic!("unexpected embedded reader asset: {key}"));
            let path = entry.path();
            println!("cargo:rerun-if-changed={}", path.display());
            assert!(
                assets.insert(key, (mime, path)).is_none(),
                "duplicate reader asset"
            );
        }
    }
}

pub fn write_manifest() {
    let manifest_dir =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest directory"));
    let root = manifest_dir.parent().expect("workspace root");
    let directory = root.join("modules/document-reader/dist-desktop");
    let sources = directory.join("source-hashes.json");
    println!("cargo:rerun-if-changed={}", sources.display());
    let hashes = fs::read(sources).expect(
        "missing staged reader; run npm --prefix modules/document-reader run build:desktop",
    );
    verify_sources(root, &hashes);
    let mut assets = BTreeMap::new();
    collect(&directory, "", &mut assets);
    verify_asset_manifest(root, &assets);
    for notice in RESOURCE_NOTICES {
        assert!(
            assets.contains_key(*notice),
            "missing reader resource notice: {notice}"
        );
    }
    for required in [
        "index.html",
        "pdf-resources/LICENSE.pdfjs",
        "pdf-resources/LICENSE.noble-hashes",
        "pdf-resources/LICENSE.marked",
        "pdf-resources/LICENSE.marked-footnote",
        "pdf-resources/LICENSE.dompurify",
        "pdf-resources/LICENSE.highlight.js",
        "pdf-resources/LICENSE.image-size",
        "pdf-resources/cmaps/Adobe-GB1-UCS2.bcmap",
        "pdf-resources/cmaps/UniGB-UCS2-H.bcmap",
        "pdf-resources/iccs/CGATS001Compat-v2-micro.icc",
        "pdf-resources/standard_fonts/LiberationSans-Regular.ttf",
        "pdf-resources/wasm/openjpeg.wasm",
        "pdf-resources/wasm/jbig2.wasm",
        "pdf-resources/wasm/qcms_bg.wasm",
    ] {
        assert!(
            assets.contains_key(required),
            "missing embedded reader asset: {required}"
        );
    }
    assert_eq!(
        assets
            .keys()
            .filter(|name| name.starts_with("assets/pdf.worker.min-") && name.ends_with(".mjs"))
            .count(),
        1,
        "expected one bundled PDF worker"
    );

    let mut manifest = String::from("&[\n");
    for (name, (mime, path)) in assets {
        use std::fmt::Write as _;
        writeln!(
            manifest,
            "    (\"/{name}\", {mime:?}, include_bytes!({:?})),",
            path.to_str().expect("UTF-8 staged asset path")
        )
        .unwrap();
    }
    manifest.push_str("]\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    write_if_changed(&out.join("reader_assets.rs"), manifest.as_bytes());
}

fn verify_asset_manifest(root: &Path, assets: &BTreeMap<String, (&'static str, PathBuf)>) {
    let (_, path) = assets
        .get("reader-manifest.json")
        .expect("missing reader manifest");
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(path).expect("read reader manifest"))
            .expect("valid reader manifest");
    assert_eq!(manifest["schemaVersion"], 1);
    assert_eq!(manifest["buildMode"], "desktop");
    let module = root.join("modules/document-reader");
    let lock: serde_json::Value = serde_json::from_slice(
        &fs::read(module.join("package-lock.json")).expect("read reader lock"),
    )
    .expect("reader lock JSON");
    let package: serde_json::Value = serde_json::from_slice(
        &fs::read(module.join("package.json")).expect("read reader package"),
    )
    .expect("reader package JSON");
    let dependencies = manifest["dependencies"]
        .as_array()
        .expect("reader dependency inventory");
    let license_files = [
        ("pdfjs-dist", "LICENSE.pdfjs"),
        ("@noble/hashes", "LICENSE.noble-hashes"),
        ("marked", "LICENSE.marked"),
        ("marked-footnote", "LICENSE.marked-footnote"),
        ("dompurify", "LICENSE.dompurify"),
        ("highlight.js", "LICENSE.highlight.js"),
        ("image-size", "LICENSE.image-size"),
    ];
    assert_eq!(
        dependencies.len(),
        license_files.len(),
        "reader dependency inventory length"
    );
    assert_eq!(
        package["dependencies"]
            .as_object()
            .expect("reader dependencies")
            .len(),
        license_files.len()
    );
    for (name, license) in license_files {
        let matches: Vec<_> = dependencies
            .iter()
            .filter(|entry| entry["name"] == name)
            .collect();
        assert_eq!(matches.len(), 1, "reader dependency inventory: {name}");
        let entry = matches[0];
        let locked = &lock["packages"][format!("node_modules/{name}")];
        assert!(
            locked["version"].is_string()
                && locked["license"].is_string()
                && locked["resolved"].is_string()
                && locked["integrity"].is_string(),
            "missing lock metadata: {name}"
        );
        assert_eq!(
            entry["version"], locked["version"],
            "reader dependency version: {name}"
        );
        assert_eq!(
            entry["version"], package["dependencies"][name],
            "reader package version: {name}"
        );
        assert_eq!(
            entry["license"], locked["license"],
            "reader dependency license: {name}"
        );
        assert_eq!(
            entry["source"], locked["resolved"],
            "reader dependency source: {name}"
        );
        assert_eq!(
            entry["integrity"], locked["integrity"],
            "reader dependency integrity: {name}"
        );
        assert_eq!(entry["licenseFile"], format!("pdf-resources/{license}"));
    }
    let entries = manifest["assets"].as_array().expect("reader asset entries");
    assert_eq!(
        entries.len() + 1,
        assets.len(),
        "reader manifest must cover every asset"
    );
    let mut seen = std::collections::BTreeSet::new();
    for entry in entries {
        let name = entry["path"].as_str().expect("reader asset path");
        assert!(
            name != "reader-manifest.json" && seen.insert(name),
            "duplicate reader asset manifest entry"
        );
        let (_, path) = assets
            .get(name)
            .expect("manifest references missing reader asset");
        let bytes = fs::read(path).expect("read reader asset for verification");
        assert_eq!(
            entry["byteLength"].as_u64(),
            Some(bytes.len() as u64),
            "reader asset length: {name}"
        );
        assert_eq!(
            entry["sha256"].as_str(),
            Some(format!("{:x}", Sha256::digest(&bytes)).as_str()),
            "reader asset hash: {name}"
        );
    }
}
