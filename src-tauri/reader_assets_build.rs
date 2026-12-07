use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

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
