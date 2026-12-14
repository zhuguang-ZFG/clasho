//! Read-only inspection of an explicitly selected ChipDeck/Embit CLI candidate.
//!
//! Help reachability is deliberately never promoted to configuration capability.
//! Batch launchers are inspected as data; a shell is never started.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const MAX_FILES: usize = 8192;
const MAX_BUNDLE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 192 * 1024 * 1024;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 64 * 1024;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
const SHIM: &str = "@echo off\n\"%~dp0runtime\\node.exe\" \"%~dp0app\\bin\\embit.mjs\" %*";
static CHECK_BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChipDeckCandidateReport {
    pub executable_path: String,
    /// Digest of all files in the selected bundle, not an authenticity claim.
    pub sha256: String,
    pub version: Option<String>,
    pub checks: Vec<ChipDeckCandidateCheck>,
    pub blockers: Vec<String>,
    pub configuration_read_enabled: bool,
    pub configuration_write_enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChipDeckCandidateCheck {
    pub command: &'static str,
    pub status: &'static str,
    pub exit_code: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProductManifest {
    schema_version: u32,
    name: String,
    version: String,
    files: BTreeMap<String, String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Candidate {
    selected: PathBuf,
    program: PathBuf,
    entry: Option<PathBuf>,
    root: PathBuf,
    digest: String,
    manifest_version: Option<String>,
}

struct BusyGuard;
impl Drop for BusyGuard {
    fn drop(&mut self) {
        CHECK_BUSY.store(false, Ordering::Release);
    }
}

pub async fn check_chipdeck_candidate(
    executable_path: String,
) -> Result<ChipDeckCandidateReport, String> {
    CHECK_BUSY
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .map_err(|_| "check_busy".to_string())?;
    let guard = BusyGuard;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        inspect_candidate(Path::new(&executable_path))
    })
    .await
    .map_err(|_| "check_failed".to_string())?
}

fn inspect_candidate(path: &Path) -> Result<ChipDeckCandidateReport, String> {
    let candidate = Candidate::load(path)?;
    let mut checks = Vec::new();
    let mut version = None;
    for name in ["version", "model_help", "task_help"] {
        let args = command_args(&candidate, name);
        let output = run_bounded(&candidate.program, &args, &candidate.root, COMMAND_TIMEOUT);
        let mut check = ChipDeckCandidateCheck {
            command: name,
            status: output.status,
            exit_code: output.exit_code,
        };
        if check.status == "passed" {
            if name == "version" {
                version = parse_version(&output.stdout);
                if version.is_none()
                    || candidate
                        .manifest_version
                        .as_ref()
                        .is_some_and(|expected| version.as_ref() != Some(expected))
                {
                    version = None;
                    check.status = "invalid_output";
                }
            } else if !valid_help(&output.stdout, name) {
                check.status = "invalid_output";
            }
        }
        checks.push(check);
    }
    // Re-read all candidate files, including runtime imports omitted by a manifest.
    // A changed package never leaves a successful report behind.
    let after =
        Candidate::load(&candidate.selected).map_err(|_| "candidate_changed".to_string())?;
    if after != candidate {
        return Err("candidate_changed".into());
    }
    let mut blockers = base_blockers();
    if checks.iter().any(|check| check.status != "passed") {
        blockers.push("candidate_checks_failed".into());
    }
    Ok(ChipDeckCandidateReport {
        executable_path: command_path(&candidate.selected)
            .to_string_lossy()
            .into_owned(),
        sha256: candidate.digest,
        version,
        checks,
        blockers,
        configuration_read_enabled: false,
        configuration_write_enabled: false,
    })
}

fn base_blockers() -> Vec<String> {
    vec![
        "candidate_origin_unverified".into(),
        "public_contract_version_unverified".into(),
        "supported_actions_unverified".into(),
        "workspace_routing_unverified".into(),
        "configuration_schema_unverified".into(),
        "authoritative_operation_lookup_unverified".into(),
        "business_actions_disabled".into(),
    ]
}

fn command_args(candidate: &Candidate, name: &str) -> Vec<String> {
    let mut args = candidate
        .entry
        .iter()
        .map(|entry| command_path(entry).to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    match name {
        "version" => args.push("--version".into()),
        "model_help" => args.extend(["help", "--command", "model.manage"].map(String::from)),
        "task_help" => args.extend(["help", "--command", "task.status"].map(String::from)),
        _ => unreachable!("only fixed checks are permitted"),
    }
    args
}

impl Candidate {
    fn load(path: &Path) -> Result<Self, String> {
        if !path.is_absolute() || is_link(path).map_err(|_| "invalid_candidate_path")? {
            return Err("invalid_candidate_path".into());
        }
        let selected = fs::canonicalize(path).map_err(|_| "invalid_candidate_path")?;
        if !selected.is_file() {
            return Err("invalid_candidate_path".into());
        }
        let filename = selected
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let root = selected
            .parent()
            .ok_or("invalid_candidate_path")?
            .to_path_buf();
        if matches!(filename.as_str(), "embit.exe" | "chipdeck.exe") {
            let digest = hash_file(&selected)?;
            return Ok(Self {
                selected: selected.clone(),
                program: command_path(&selected),
                entry: None,
                root,
                digest,
                manifest_version: None,
            });
        }
        if !matches!(filename.as_str(), "embit.cmd" | "chipdeck.cmd") {
            return Err("unsupported_candidate".into());
        }
        let shim = read_small(&selected, 4096).map_err(|_| "unsupported_candidate")?;
        if !valid_shim(&shim) {
            return Err("unsupported_candidate".into());
        }
        let manifest_path = root.join("product-files.json");
        let manifest: ProductManifest = serde_json::from_slice(
            &read_small(&manifest_path, MAX_MANIFEST_BYTES)
                .map_err(|_| "invalid_candidate_manifest")?,
        )
        .map_err(|_| "invalid_candidate_manifest")?;
        if manifest.schema_version != 1
            || !matches!(manifest.name.as_str(), "embit" | "chipdeck")
            || !valid_semver(&manifest.version)
            || manifest.files.len() > MAX_FILES
        {
            return Err("invalid_candidate_manifest".into());
        }
        for required in [
            "runtime/node.exe",
            "app/bin/embit.mjs",
            "embit.cmd",
            "chipdeck.cmd",
        ] {
            if !manifest.files.contains_key(required) {
                return Err("invalid_candidate_manifest".into());
            }
        }
        let files = bundle_files(&root)?;
        for (relative, expected) in &manifest.files {
            if !valid_relative_path(relative)
                || expected.len() != 64
                || !expected.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return Err("invalid_candidate_manifest".into());
            }
            if files.get(relative).map(String::as_str)
                != Some(expected.to_ascii_lowercase().as_str())
            {
                return Err("candidate_integrity_failed".into());
            }
        }
        let mut digest = Sha256::new();
        for (relative, hash) in &files {
            digest.update(relative.as_bytes());
            digest.update([0]);
            digest.update(hash.as_bytes());
            digest.update([0]);
        }
        let program = checked_bundle_path(&root, "runtime/node.exe")?;
        let entry = checked_bundle_path(&root, "app/bin/embit.mjs")?;
        Ok(Self {
            selected,
            program: command_path(&program),
            entry: Some(entry),
            root,
            digest: format!("{:x}", digest.finalize()),
            manifest_version: Some(manifest.version),
        })
    }
}

fn command_path(path: &Path) -> PathBuf {
    dunce::simplified(path).to_path_buf()
}

fn valid_shim(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes)
        .is_ok_and(|text| text.replace("\r\n", "\n").trim_end_matches('\n') == SHIM)
}

fn valid_relative_path(value: &str) -> bool {
    !value.is_empty()
        && !value.contains(['\\', ':', '\0'])
        && value
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn checked_bundle_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    if !valid_relative_path(relative) {
        return Err("invalid_candidate_manifest".into());
    }
    let path = root.join(relative);
    let canonical = fs::canonicalize(&path).map_err(|_| "candidate_integrity_failed")?;
    if !canonical.starts_with(root) || is_link(&path).map_err(|_| "candidate_integrity_failed")? {
        return Err("candidate_integrity_failed".into());
    }
    Ok(canonical)
}

fn bundle_files(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut pending = vec![(root.to_path_buf(), 0usize)];
    let mut files = BTreeMap::new();
    let mut bytes = 0u64;
    let mut entries_seen = 0usize;
    while let Some((directory, depth)) = pending.pop() {
        if depth > 32 {
            return Err("candidate_integrity_failed".into());
        }
        for entry in fs::read_dir(&directory).map_err(|_| "candidate_integrity_failed")? {
            let entry = entry.map_err(|_| "candidate_integrity_failed")?;
            entries_seen += 1;
            if entries_seen > MAX_FILES {
                return Err("candidate_integrity_failed".into());
            }
            let path = entry.path();
            if is_link(&path).map_err(|_| "candidate_integrity_failed")? {
                return Err("candidate_integrity_failed".into());
            }
            let metadata = entry.metadata().map_err(|_| "candidate_integrity_failed")?;
            if metadata.is_dir() {
                pending.push((path, depth + 1));
            } else if metadata.is_file() {
                bytes = bytes
                    .checked_add(metadata.len())
                    .ok_or("candidate_integrity_failed")?;
                if bytes > MAX_BUNDLE_BYTES {
                    return Err("candidate_integrity_failed".into());
                }
                let relative = path
                    .strip_prefix(root)
                    .map_err(|_| "candidate_integrity_failed")?
                    .to_str()
                    .ok_or("candidate_integrity_failed")?
                    .replace('\\', "/");
                if !valid_relative_path(&relative) {
                    return Err("candidate_integrity_failed".into());
                }
                files.insert(relative, hash_file(&path)?);
            } else {
                return Err("candidate_integrity_failed".into());
            }
        }
    }
    Ok(files)
}

fn is_link(path: &Path) -> std::io::Result<bool> {
    let metadata = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions and other reparse points, not just symlinks.
        Ok(metadata.file_attributes() & 0x400 != 0)
    }
    #[cfg(not(windows))]
    {
        Ok(metadata.file_type().is_symlink())
    }
}

fn read_small(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    if is_link(path).map_err(|_| "candidate_integrity_failed")? {
        return Err("candidate_integrity_failed".into());
    }
    let file = File::open(path).map_err(|_| "candidate_integrity_failed")?;
    if !file
        .metadata()
        .map_err(|_| "candidate_integrity_failed")?
        .is_file()
    {
        return Err("candidate_integrity_failed".into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "candidate_integrity_failed")?;
    if bytes.len() as u64 > limit {
        return Err("candidate_integrity_failed".into());
    }
    Ok(bytes)
}

fn hash_file(path: &Path) -> Result<String, String> {
    if is_link(path).map_err(|_| "candidate_integrity_failed")? {
        return Err("candidate_integrity_failed".into());
    }
    let mut file = File::open(path).map_err(|_| "candidate_integrity_failed")?;
    let before = file.metadata().map_err(|_| "candidate_integrity_failed")?;
    if !before.is_file() || before.len() > MAX_FILE_BYTES {
        return Err("candidate_integrity_failed".into());
    }
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut read_bytes = 0u64;
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|_| "candidate_integrity_failed")?;
        if count == 0 {
            break;
        }
        read_bytes += count as u64;
        if read_bytes > MAX_FILE_BYTES {
            return Err("candidate_integrity_failed".into());
        }
        digest.update(&buffer[..count]);
    }
    let after = file.metadata().map_err(|_| "candidate_integrity_failed")?;
    if read_bytes != before.len()
        || after.len() != before.len()
        || after.modified().ok() != before.modified().ok()
    {
        return Err("candidate_changed".into());
    }
    Ok(format!("{:x}", digest.finalize()))
}

fn valid_semver(version: &str) -> bool {
    if version.len() > 80 {
        return false;
    }
    regex::Regex::new(r"^[0-9]+\.[0-9]+\.[0-9]+(?:[-+][A-Za-z0-9.-]+)?$")
        .expect("constant version pattern")
        .is_match(version)
}

fn parse_version(stdout: &str) -> Option<String> {
    let text = stdout.trim();
    let (name, version) = text.split_once(char::is_whitespace)?;
    let version = version.trim();
    (matches!(name, "embit" | "chipdeck") && valid_semver(version)).then(|| version.to_string())
}

fn valid_help(stdout: &str, name: &str) -> bool {
    // These strings establish help reachability only, never implemented actions.
    let command = if name == "model_help" {
        "model.manage"
    } else {
        "task.status"
    };
    !stdout.trim().is_empty() && stdout.contains(command)
}

struct ProbeOutput {
    status: &'static str,
    exit_code: Option<i32>,
    stdout: String,
}

fn failed_output(status: &'static str, exit_code: Option<i32>) -> ProbeOutput {
    ProbeOutput {
        status,
        exit_code,
        stdout: String::new(),
    }
}

fn spawn_reader<R: Read + Send + 'static>(
    mut pipe: R,
    exceeded: Arc<AtomicBool>,
) -> mpsc::Receiver<Result<Vec<u8>, ()>> {
    let (sender, receiver) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut buffer = [0u8; 4096];
        let result = loop {
            match pipe.read(&mut buffer) {
                Ok(0) => break Ok(bytes),
                Ok(count) => {
                    if bytes.len() + count > MAX_OUTPUT_BYTES {
                        exceeded.store(true, Ordering::Release);
                        break Err(());
                    }
                    bytes.extend_from_slice(&buffer[..count]);
                }
                Err(_) => break Err(()),
            }
        };
        let _ = sender.send(result);
    });
    receiver
}

fn run_bounded(program: &Path, args: &[String], cwd: &Path, timeout: Duration) -> ProbeOutput {
    let deadline = Instant::now() + timeout;
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(command_path(cwd))
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // Preserve OS plumbing only; never inherit API keys, NODE_OPTIONS/NODE_PATH,
    // preload hooks, proxy credentials, or a caller's project environment.
    for name in ["SystemRoot", "WINDIR", "SystemDrive", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let Ok(mut child) = command.spawn() else {
        return failed_output("failed", None);
    };
    #[cfg(windows)]
    let job = match WindowsJob::assign(&child) {
        Ok(job) => job,
        Err(()) => {
            let _ = child.kill();
            let _ = child.wait();
            return failed_output("failed", None);
        }
    };
    let exceeded = Arc::new(AtomicBool::new(false));
    let stdout = spawn_reader(child.stdout.take().expect("piped stdout"), exceeded.clone());
    let stderr = spawn_reader(child.stderr.take().expect("piped stderr"), exceeded.clone());
    let status = loop {
        if exceeded.load(Ordering::Acquire) {
            #[cfg(windows)]
            job.terminate();
            terminate(&mut child);
            return failed_output("output_limit", None);
        }
        if Instant::now() >= deadline {
            #[cfg(windows)]
            job.terminate();
            terminate(&mut child);
            return failed_output("timeout", None);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => {
                #[cfg(windows)]
                job.terminate();
                terminate(&mut child);
                return failed_output("failed", None);
            }
        }
    };
    // A descendant may retain a pipe after its parent exits. Pipe collection is
    // subject to the same deadline, rather than an unbounded thread join.
    let out = stdout.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    let err = stderr.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    if exceeded.load(Ordering::Acquire) {
        #[cfg(windows)]
        job.terminate();
        terminate(&mut child);
        return failed_output("output_limit", status.code());
    }
    let (Ok(Ok(out)), Ok(Ok(err))) = (out, err) else {
        #[cfg(windows)]
        job.terminate();
        terminate(&mut child);
        return failed_output("timeout", status.code());
    };
    let (Ok(out), Ok(_err)) = (String::from_utf8(out), String::from_utf8(err)) else {
        return failed_output("invalid_output", status.code());
    };
    if !status.success() {
        return failed_output("failed", status.code());
    }
    ProbeOutput {
        status: "passed",
        exit_code: status.code(),
        stdout: out,
    }
}

#[cfg(windows)]
struct WindowsJob(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl WindowsJob {
    fn assign(child: &Child) -> Result<Self, ()> {
        use std::mem::{size_of_val, zeroed};
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if handle.is_null() {
            return Err(());
        }
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the structures and handles are valid for the duration of these calls.
        let configured = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&limits) as u32,
            ) != 0
        };
        let assigned = configured
            && unsafe { AssignProcessToJobObject(handle, child.as_raw_handle() as HANDLE) != 0 };
        if !assigned {
            unsafe { CloseHandle(handle) };
            return Err(());
        }
        Ok(Self(handle))
    }

    fn terminate(&self) {
        use windows_sys::Win32::System::JobObjects::TerminateJobObject;
        // SAFETY: the job handle is owned by self and remains open here.
        unsafe {
            TerminateJobObject(self.0, 1);
        }
    }
}

#[cfg(windows)]
impl Drop for WindowsJob {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        // SAFETY: this handle was created by CreateJobObjectW and is closed once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn terminate(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Some(system_root) = std::env::var_os("SystemRoot") {
            let _ = Command::new(PathBuf::from(system_root).join("System32/taskkill.exe"))
                .args(["/PID", &child.id().to_string(), "/T", "/F"])
                .creation_flags(0x08000000)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
    #[cfg(not(windows))]
    {
        // SAFETY: this child was spawned into a process group with its own PID.
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fixture_bundle() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for path in [
            "runtime/node.exe",
            "app/bin/embit.mjs",
            "app/src/main.mjs",
            "dist/bundle/cli.js",
        ] {
            let path = root.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"candidate fixture").unwrap();
        }
        fs::write(root.path().join("embit.cmd"), SHIM).unwrap();
        fs::write(root.path().join("chipdeck.cmd"), SHIM).unwrap();
        let files = bundle_files(root.path()).unwrap();
        fs::write(
            root.path().join("product-files.json"),
            serde_json::to_vec(&serde_json::json!({
                "schemaVersion": 1, "name": "embit", "version": "0.1.0-alpha.1", "files": files,
            }))
            .unwrap(),
        )
        .unwrap();
        root
    }

    #[test]
    fn only_exact_known_shim_is_accepted() {
        assert!(valid_shim(SHIM.as_bytes()));
        assert!(valid_shim(SHIM.replace('\n', "\r\n").as_bytes()));
        for suffix in [" & whoami", "\nnode evil.mjs", "\r", "\n "] {
            assert!(!valid_shim(format!("{SHIM}{suffix}").as_bytes()));
        }
        assert!(!valid_shim(b"@echo off\nnode app/bin/embit.mjs %*"));
    }

    #[test]
    fn manifest_rejects_traversal_and_unexpected_paths() {
        for path in [
            "../outside",
            "/absolute",
            "a/../b",
            "a/./b",
            "a//b",
            "C:/x",
            "a\\b",
            "a\0b",
        ] {
            assert!(!valid_relative_path(path), "{path}");
        }
        let root = fixture_bundle();
        let manifest = root.path().join("product-files.json");
        let mut value: serde_json::Value =
            serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
        value["files"]["../outside"] = serde_json::Value::String("a".repeat(64));
        fs::write(manifest, serde_json::to_vec(&value).unwrap()).unwrap();
        assert_eq!(
            Candidate::load(&root.path().join("embit.cmd")).unwrap_err(),
            "invalid_candidate_manifest"
        );
    }

    #[test]
    fn entire_bundle_identity_covers_imports_missing_from_manifest() {
        let root = fixture_bundle();
        let path = root.path().join("embit.cmd");
        let before = Candidate::load(&path).unwrap();
        fs::write(root.path().join("app/src/new-import.mjs"), b"unlisted code").unwrap();
        let after = Candidate::load(&path).unwrap();
        assert_ne!(before.digest, after.digest);
        fs::write(root.path().join("runtime/node.exe"), b"replaced").unwrap();
        assert_eq!(
            Candidate::load(&path).unwrap_err(),
            "candidate_integrity_failed"
        );
    }

    #[test]
    fn commands_are_fixed_help_and_version_without_business_arguments() {
        let root = fixture_bundle();
        let candidate = Candidate::load(&root.path().join("embit.cmd")).unwrap();
        assert_eq!(&command_args(&candidate, "version")[1..], ["--version"]);
        assert_eq!(
            &command_args(&candidate, "model_help")[1..],
            ["help", "--command", "model.manage"]
        );
        assert_eq!(
            &command_args(&candidate, "task_help")[1..],
            ["help", "--command", "task.status"]
        );
        assert!(candidate.program.ends_with("runtime/node.exe"));
        assert!(candidate
            .entry
            .as_ref()
            .unwrap()
            .ends_with("app/bin/embit.mjs"));
    }

    #[test]
    fn version_and_help_are_reachability_only() {
        assert_eq!(
            parse_version("embit 0.1.0-alpha.1\n"),
            Some("0.1.0-alpha.1".into())
        );
        assert!(parse_version("embit 1.2.3\nsecret=value").is_none());
        assert!(parse_version("other 1.2.3").is_none());
        assert!(valid_help("model.manage: unavailable E17", "model_help"));
        assert!(!valid_help("arbitrary success", "model_help"));
    }

    #[test]
    fn report_always_blocks_unverified_contract_and_supported_actions() {
        let blockers = base_blockers();
        assert!(blockers
            .iter()
            .any(|blocker| blocker == "public_contract_version_unverified"));
        assert!(blockers
            .iter()
            .any(|blocker| blocker == "supported_actions_unverified"));
        assert!(!blockers.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn bundle_symlink_escape_is_rejected() {
        let root = fixture_bundle();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("outside"), "private").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("escape")).unwrap();
        assert_eq!(
            Candidate::load(&root.path().join("embit.cmd")).unwrap_err(),
            "candidate_integrity_failed"
        );
    }

    #[test]
    #[ignore = "subprocess fixture, invoked by bounded_process_handles_failure_modes"]
    fn process_fixture() {
        let args = std::env::args().collect::<Vec<_>>();
        let mode = args
            .iter()
            .find_map(|arg| arg.strip_prefix("fixture-mode="));
        match mode {
            Some("timeout") => std::thread::sleep(Duration::from_secs(10)),
            Some("spawn_sentinel_writer") => {
                let sentinel = args
                    .iter()
                    .find_map(|arg| arg.strip_prefix("sentinel-path="))
                    .expect("sentinel path supplied by test");
                let executable = std::env::current_exe().unwrap();
                let child_args = vec![
                    "--ignored".into(),
                    "--exact".into(),
                    "chipdeck::tests::process_fixture".into(),
                    "--nocapture".into(),
                    "--".into(),
                    "fixture-mode=write_sentinel".into(),
                    format!("sentinel-path={sentinel}"),
                ];
                Command::new(executable)
                    .args(child_args)
                    .spawn()
                    .expect("spawn descendant fixture");
                // Keep the parent alive so the bounded runner reaches its main
                // child.try_wait deadline and must terminate the entire job.
                std::thread::sleep(Duration::from_secs(10));
            }
            Some("write_sentinel") => {
                let sentinel = args
                    .iter()
                    .find_map(|arg| arg.strip_prefix("sentinel-path="))
                    .expect("sentinel path supplied by parent fixture");
                std::thread::sleep(Duration::from_secs(2));
                fs::write(sentinel, b"descendant survived timeout").unwrap();
            }
            Some("large") => std::io::stdout()
                .write_all(&vec![b'x'; MAX_OUTPUT_BYTES + 4096])
                .unwrap(),
            Some("invalid") => std::io::stdout().write_all(&[0xff, 0xfe]).unwrap(),
            Some("failure") => std::process::exit(7),
            _ => println!("model.manage help"),
        }
    }

    #[test]
    fn bounded_process_handles_failure_modes() {
        let executable = std::env::current_exe().unwrap();
        let root = tempfile::tempdir().unwrap();
        for (mode, expected) in [
            ("timeout", "timeout"),
            ("large", "output_limit"),
            ("invalid", "invalid_output"),
            ("failure", "failed"),
        ] {
            let args = vec![
                "--ignored".into(),
                "--exact".into(),
                "chipdeck::tests::process_fixture".into(),
                "--nocapture".into(),
                "--".into(),
                format!("fixture-mode={mode}"),
            ];
            // Allow normal startup under load when testing output or exit status.
            let deadline = if mode == "timeout" {
                Duration::from_millis(500)
            } else {
                Duration::from_secs(5)
            };
            let output = run_bounded(&executable, &args, root.path(), deadline);
            assert_eq!(output.status, expected, "{mode}: {:?}", output.exit_code);
            if mode == "failure" {
                assert_eq!(output.exit_code, Some(7));
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn timeout_kills_descendant_before_it_can_write_sentinel() {
        let executable = std::env::current_exe().unwrap();
        let root = tempfile::tempdir().unwrap();
        let sentinel = root.path().join("descendant-survived.txt");
        let args = vec![
            "--ignored".into(),
            "--exact".into(),
            "chipdeck::tests::process_fixture".into(),
            "--nocapture".into(),
            "--".into(),
            "fixture-mode=spawn_sentinel_writer".into(),
            format!("sentinel-path={}", sentinel.display()),
        ];
        let output = run_bounded(&executable, &args, root.path(), Duration::from_millis(500));
        assert_eq!(output.status, "timeout");

        // The descendant writes after two seconds if it escapes the parent's job.
        // Waiting past that deadline proves the job object killed it; TempDir then
        // removes the isolated sentinel target without leaving test artifacts.
        std::thread::sleep(Duration::from_millis(2300));
        assert!(
            !sentinel.exists(),
            "descendant outlived the timed-out parent"
        );
    }

    #[test]
    #[ignore = "requires an explicitly selected local candidate; no business commands"]
    fn real_candidate_read_only_smoke() {
        let path =
            std::env::var_os("CLASHO_CHIPDECK_TEST_CANDIDATE").expect("explicit candidate path");
        let report = inspect_candidate(Path::new(&path)).unwrap();
        assert_eq!(report.checks.len(), 3);
        assert!(
            report.checks.iter().all(|check| check.status == "passed"),
            "{:?}",
            report.checks
        );
        assert!(!report.configuration_read_enabled);
        assert!(!report.configuration_write_enabled);
        assert_eq!(report.sha256.len(), 64);
        assert!(report
            .blockers
            .iter()
            .any(|value| value == "business_actions_disabled"));
        for required in [
            "public_contract_version_unverified",
            "supported_actions_unverified",
        ] {
            assert!(
                report.blockers.iter().any(|blocker| blocker == required),
                "missing required blocker: {required}"
            );
        }
        println!(
            "candidateVersion={} sha256={} checks=3 businessRead=false businessWrite=false",
            report.version.as_deref().unwrap_or("unknown"),
            report.sha256
        );
    }
}
