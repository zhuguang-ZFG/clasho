//! Resolve known local launchers and prepare explicit shared or isolated directories.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs, io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf, Prefix},
    process::Stdio,
    time::Duration,
};

use process_wrap::tokio::{CommandWrap, CreationFlags, JobObject, KillOnDrop};
use tokio::{io::AsyncReadExt, process::Command};
use uuid::Uuid;
use windows_sys::Win32::{
    Globalization::{CompareStringOrdinal, CSTR_EQUAL},
    Storage::FileSystem::GetDriveTypeW,
    System::Threading::CREATE_NO_WINDOW,
};

pub(super) struct Tool {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    bin: &'static str,
    entries: &'static [&'static str],
}

const fn tool(
    id: &'static str,
    label: &'static str,
    bin: &'static str,
    entries: &'static [&'static str],
) -> Tool {
    Tool {
        id,
        label,
        bin,
        entries,
    }
}

pub(super) const TOOLS: &[Tool] = &[
    tool("omp", "OMP", "omp", &[]),
    tool(
        "pi",
        "Pi",
        "pi",
        &[
            "pi-launcher.js",
            "node_modules/@mariozechner/pi-coding-agent/dist/cli.js",
        ],
    ),
    tool(
        "codex",
        "Codex",
        "codex",
        &["node_modules/@openai/codex/bin/codex.js"],
    ),
    tool(
        "claude",
        "Claude Code",
        "claude",
        &[
            "node_modules/@anthropic-ai/claude-code/bin/claude.exe",
            "node_modules/@anthropic-ai/claude-code/cli.js",
        ],
    ),
    tool("cursor", "Cursor CLI", "cursor-agent", &[]),
    tool("agy", "Antigravity", "agy", &[]),
    tool("kimi", "Kimi", "kimi", &[]),
    tool("qoder", "Qoder", "qodercli", &[]),
    tool(
        "qwen",
        "Qwen",
        "qwen",
        &["node_modules/@qwen-code/qwen-code/dist/cli.js"],
    ),
    tool(
        "gemini",
        "Gemini",
        "gemini",
        &["node_modules/@google/gemini-cli/dist/index.js"],
    ),
    tool(
        "opencode",
        "OpenCode",
        "opencode",
        &["node_modules/opencode-ai/bin/opencode.exe"],
    ),
    tool("aider", "Aider", "aider", &[]),
    tool("kiro", "Kiro", "kiro-cli", &[]),
    tool("copilot", "Copilot", "copilot", &[]),
];

pub(super) struct Program {
    pub(super) executable: PathBuf,
    pub(super) args: Vec<OsString>,
}

pub(super) struct Workspace {
    pub(super) cwd: PathBuf,
    pub(super) branch: Option<String>,
    pub(super) baseline: Option<String>,
}

fn require_local_drive(path: &Path) -> io::Result<()> {
    use windows_sys::Win32::System::WindowsProgramming::{
        DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE,
    };
    let drive = match path.components().next() {
        Some(std::path::Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) if path.has_root() => drive,
            _ => return Err(io::Error::other("not an absolute local drive path")),
        },
        _ => return Err(io::Error::other("not an absolute local drive path")),
    };
    let root = [u16::from(drive), b':' as u16, b'\\' as u16, 0];
    match unsafe { GetDriveTypeW(root.as_ptr()) } {
        DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_CDROM | DRIVE_RAMDISK => Ok(()),
        _ => Err(io::Error::other("drive is not local")),
    }
}

fn local(path: &Path, directory: bool) -> io::Result<PathBuf> {
    require_local_drive(path)?;
    let path = dunce::canonicalize(path)?;
    require_local_drive(&path)?;
    let metadata = path.metadata()?;
    if (directory && metadata.is_dir()) || (!directory && metadata.is_file()) {
        Ok(path)
    } else {
        Err(io::Error::other("unexpected file type"))
    }
}

pub(super) fn local_directory(path: &Path) -> io::Result<PathBuf> {
    local(path, true)
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|value| value.eq_ignore_ascii_case(extension))
}

pub(super) fn local_executable(path: &Path) -> io::Result<PathBuf> {
    if has_extension(path, "exe") {
        let path = local(path, false)?;
        if has_extension(&path, "exe") {
            return Ok(path);
        }
    }
    Err(io::Error::other("not a local Windows executable"))
}

fn executable_on_path(file: &str, path: &OsStr) -> Option<PathBuf> {
    env::split_paths(path).find_map(|dir| local_executable(&dir.join(file)).ok())
}

pub(super) fn resolve(tool: &Tool, path: &OsStr) -> Option<Program> {
    let known = crate::commands::locate_cli_for_terminal(tool.id);
    let exe = format!("{}.exe", tool.bin);
    let shim = format!("{}.cmd", tool.bin);
    known
        .iter()
        .filter_map(|file| file.parent())
        .map(Path::to_path_buf)
        .chain(env::split_paths(path))
        .find_map(|base| {
            let executable = local_executable(&base.join(&exe)).ok().or_else(|| {
                known
                    .as_ref()
                    .filter(|file| file.parent() == Some(&base))
                    .and_then(|file| local_executable(file).ok())
            });
            if let Some(executable) = executable {
                return Some(Program {
                    executable,
                    args: Vec::new(),
                });
            }
            if tool.entries.is_empty() || local(&base.join(&shim), false).is_err() {
                return None;
            }
            for entry in tool.entries {
                let candidate = base.join(entry);
                if has_extension(&candidate, "exe") {
                    if let Ok(executable) = local_executable(&candidate) {
                        return Some(Program {
                            executable,
                            args: Vec::new(),
                        });
                    }
                } else if let Ok(script) = local(&candidate, false) {
                    if !has_extension(&script, "js") {
                        continue;
                    }
                    if let Some(executable) = local_executable(&base.join("node.exe"))
                        .ok()
                        .or_else(|| executable_on_path("node.exe", path))
                    {
                        return Some(Program {
                            executable,
                            args: vec![script.into_os_string()],
                        });
                    }
                }
            }
            None
        })
}

const GIT_STDOUT_LIMIT: u64 = 32 * 1024;

async fn git(exe: &Path, path: &OsStr, cwd: &Path, args: &[&OsStr]) -> io::Result<Vec<u8>> {
    let mut command = Command::new(exe);
    for (key, _) in env::vars_os() {
        if key
            .to_string_lossy()
            .get(..4)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("GIT_"))
        {
            command.env_remove(key);
        }
    }
    command
        .current_dir(cwd)
        .env("PATH", path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
        ])
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut wrapped = CommandWrap::from(command);
    let mut flags = CreationFlags(Default::default());
    flags.0 .0 = CREATE_NO_WINDOW;
    wrapped.wrap(KillOnDrop).wrap(flags).wrap(JobObject);
    let mut child = wrapped.spawn()?;
    let stdout = child.stdout().take().expect("piped Git stdout");
    tokio::time::timeout(Duration::from_secs(45), async {
        let mut bytes = Vec::new();
        stdout
            .take(GIT_STDOUT_LIMIT + 1)
            .read_to_end(&mut bytes)
            .await?;
        if bytes.len() > GIT_STDOUT_LIMIT as usize || !child.wait().await?.success() {
            return Err(io::Error::other("Git did not complete successfully"));
        }
        Ok(bytes)
    })
    .await
    .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))?
}

fn relative_to(path: &Path, root: &Path) -> Option<PathBuf> {
    let mut components = path.iter();
    for expected in root.iter() {
        let actual: Vec<_> = components.next()?.encode_wide().collect();
        let expected: Vec<_> = expected.encode_wide().collect();
        if unsafe {
            CompareStringOrdinal(
                actual.as_ptr(),
                actual.len() as i32,
                expected.as_ptr(),
                expected.len() as i32,
                1,
            )
        } != CSTR_EQUAL
        {
            return None;
        }
    }
    Some(components.collect())
}

fn workspace_storage(storage: &Path, root: &Path) -> io::Result<PathBuf> {
    let config = local_directory(
        storage
            .parent()
            .ok_or_else(|| io::Error::other("missing config directory"))?,
    )?;
    let storage = config.join(
        storage
            .file_name()
            .ok_or_else(|| io::Error::other("missing storage directory"))?,
    );
    if relative_to(&storage, root).is_some() {
        return Err(io::Error::other(
            "worktree storage is inside the repository",
        ));
    }
    // Do not create directories through a redirected storage entry.
    match fs::create_dir(&storage) {
        Ok(()) => (),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
        Err(error) => return Err(error),
    }
    let storage = local_directory(&storage)?;
    if relative_to(&storage, root).is_some() {
        return Err(io::Error::other(
            "worktree storage resolves inside the repository",
        ));
    }
    Ok(storage)
}

fn read_git_line(bytes: &[u8]) -> Option<&str> {
    let line = std::str::from_utf8(bytes).ok()?.strip_suffix('\n')?;
    Some(line.strip_suffix('\r').unwrap_or(line))
}

pub(super) async fn prepare(
    source: &Path,
    storage: &Path,
    id: Uuid,
    shared: bool,
    path: &OsStr,
) -> Result<Workspace, &'static str> {
    let source = local_directory(source).map_err(|_| "workspace_unavailable")?;
    if shared {
        return Ok(Workspace {
            cwd: source,
            branch: None,
            baseline: None,
        });
    }

    let exe = executable_on_path("git.exe", path).ok_or("git_not_found")?;
    let args = ["rev-parse", "--show-toplevel"].map(OsStr::new);
    let output = git(&exe, path, &source, &args)
        .await
        .map_err(|_| "not_git_workspace")?;
    let root = local_directory(Path::new(
        read_git_line(&output).ok_or("not_git_workspace")?,
    ))
    .map_err(|_| "not_git_workspace")?;
    let subdir = relative_to(&source, &root).ok_or("not_git_workspace")?;
    let args = ["rev-parse", "--verify", "HEAD^{commit}"].map(OsStr::new);
    let output = git(&exe, path, &root, &args)
        .await
        .map_err(|_| "not_git_workspace")?;
    let baseline = read_git_line(&output)
        .filter(|line| matches!(line.len(), 40 | 64) && line.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("not_git_workspace")?;
    let destination = workspace_storage(storage, &root)
        .map_err(|_| "worktree_location_invalid")?
        .join(id.to_string());
    let branch = format!("clasho/agent/{id}");
    let args = [
        OsStr::new("worktree"),
        OsStr::new("add"),
        OsStr::new("-b"),
        OsStr::new(&branch),
        OsStr::new("--"),
        destination.as_os_str(),
        OsStr::new(baseline),
    ];
    git(&exe, path, &root, &args)
        .await
        .map_err(|_| "worktree_failed")?;
    let cwd = local_directory(&destination.join(subdir)).map_err(|_| "workspace_unavailable")?;
    if relative_to(&cwd, &destination).is_none() {
        return Err("workspace_unavailable");
    }
    Ok(Workspace {
        cwd,
        branch: Some(branch),
        baseline: Some(baseline.to_owned()),
    })
}
