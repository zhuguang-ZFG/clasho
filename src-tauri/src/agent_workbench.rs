//! Windows local Agent sessions. The renderer reconnects by session ID and never owns process handles.

use std::{
    collections::VecDeque,
    ffi::OsString,
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tauri::{async_runtime, ipc::Response, AppHandle, Manager, State, Webview};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::{oneshot, watch, Semaphore};
use uuid::Uuid;
use zeroize::Zeroize;

use crate::{main_window::LABEL, sync_utils::MutexExt};

mod launch;
mod pty;

const LIMIT: usize = 16;
const OUTPUT_LIMIT: usize = 512 * 1024;
const OUTPUT_READ: usize = 64 * 1024;
const INPUT_LIMIT: usize = 16 * 1024;
const POLL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DirectoryMode {
    Isolated,
    Shared,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Preparing,
    Running,
    Stopping,
    Exited,
    Failed,
    Unconfirmed,
}

impl Phase {
    fn is_finished(self) -> bool {
        matches!(self, Self::Exited | Self::Failed)
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Selection {
    id: Uuid,
    path: PathBuf,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionInfo {
    id: Uuid,
    tool: String,
    label: String,
    source: PathBuf,
    mode: DirectoryMode,
    cwd: Option<PathBuf>,
    branch: Option<String>,
    baseline: Option<String>,
    phase: Phase,
    exit_code: Option<u32>,
    error: Option<&'static str>,
}

#[derive(Serialize)]
pub(crate) struct Snapshot {
    pub(crate) limit: usize,
    project: Option<Selection>,
    executable: Option<Selection>,
    sessions: Vec<SessionInfo>,
}

#[derive(Serialize)]
pub(crate) struct ToolInfo {
    id: &'static str,
    label: &'static str,
    available: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Start {
    project_id: Uuid,
    tool: String,
    executable_id: Option<Uuid>,
    label: Option<String>,
    args: Vec<String>,
    mode: DirectoryMode,
}

#[derive(Default)]
struct Output {
    bytes: VecDeque<u8>,
    end: u64,
}

impl Output {
    fn push(&mut self, data: &[u8]) {
        self.end += data.len() as u64;
        let data = &data[data.len().saturating_sub(OUTPUT_LIMIT)..];
        let excess = (self.bytes.len() + data.len()).saturating_sub(OUTPUT_LIMIT);
        self.bytes.drain(..excess);
        self.bytes.extend(data);
    }

    fn packet(&self, cursor: u64) -> Result<Vec<u8>, &'static str> {
        if cursor > self.end {
            return Err("invalid_cursor");
        }
        let start = self.end - self.bytes.len() as u64;
        let from = cursor.max(start);
        let count = (self.end - from).min(OUTPUT_READ as u64) as usize;
        let mut packet = Vec::with_capacity(16 + count);
        packet.extend_from_slice(&from.to_le_bytes());
        packet.extend_from_slice(&(from + count as u64).to_le_bytes());
        packet.extend(self.bytes.range((from - start) as usize..).take(count));
        Ok(packet)
    }
}

struct Live {
    info: SessionInfo,
    stop: bool,
}

struct Session {
    live: Mutex<Live>,
    output: Mutex<Output>,
    requests: mpsc::SyncSender<Request>,
    finished: watch::Sender<bool>,
}

struct Request {
    action: Action,
    reply: oneshot::Sender<Result<usize, &'static str>>,
}

enum Action {
    Input(Vec<u8>),
    Resize(u16, u16),
}

impl Session {
    fn info(&self) -> SessionInfo {
        self.live.lock_recover().info.clone()
    }

    fn stop(&self) {
        let mut live = self.live.lock_recover();
        if !live.info.phase.is_finished() {
            live.stop = true;
            live.info.phase = Phase::Stopping;
            live.info.error = None;
        }
    }

    fn finish(&self, exit_code: Option<u32>, failure: Option<&'static str>) {
        let mut live = self.live.lock_recover();
        live.info.phase = if failure.is_some() {
            Phase::Failed
        } else {
            Phase::Exited
        };
        live.info.exit_code = exit_code;
        live.info.error = failure;
        self.finished.send_replace(true);
    }

    async fn request(&self, action: Action) -> Result<usize, &'static str> {
        let (reply, receive) = oneshot::channel();
        {
            let live = self.live.lock_recover();
            if !matches!(live.info.phase, Phase::Running) {
                return Err("session_not_running");
            }
            self.requests
                .try_send(Request { action, reply })
                .map_err(|error| match error {
                    mpsc::TrySendError::Full(_) => "terminal_busy",
                    mpsc::TrySendError::Disconnected(_) => "session_not_running",
                })?;
        }
        receive.await.map_err(|_| "session_not_running")?
    }
}

#[derive(Default)]
struct Registry {
    closing: bool,
    project: Option<Selection>,
    executable: Option<Selection>,
    sessions: Vec<Arc<Session>>,
}

pub(crate) struct AgentWorkbench {
    registry: Mutex<Registry>,
    picker: Semaphore,
    git: Arc<tokio::sync::Mutex<()>>,
    gateway: Arc<GatewaySlot>,
}

impl Default for AgentWorkbench {
    fn default() -> Self {
        Self {
            registry: Mutex::default(),
            picker: Semaphore::new(1),
            git: Arc::default(),
            gateway: Arc::default(),
        }
    }
}

impl AgentWorkbench {
    fn session(&self, id: Uuid) -> Result<Arc<Session>, &'static str> {
        self.registry
            .lock_recover()
            .sessions
            .iter()
            .find(|entry| entry.live.lock_recover().info.id == id)
            .cloned()
            .ok_or("session_not_found")
    }
}

type GatewaySlot = tokio::sync::OnceCell<Arc<crate::agent_gateway::AgentGateway>>;

struct CallerKeyGuard {
    gateway: Arc<crate::agent_gateway::AgentGateway>,
    key_id: Uuid,
    secret: String,
}

impl Drop for CallerKeyGuard {
    fn drop(&mut self) {
        self.gateway.revoke(self.key_id);
        self.secret.zeroize();
    }
}

fn require_main(view: &Webview) -> Result<(), &'static str> {
    if view.label() == LABEL && view.window().label() == LABEL {
        Ok(())
    } else {
        Err("access_denied")
    }
}

#[tauri::command]
pub(crate) async fn agent_workbench_snapshot(
    webview: Webview,
    state: State<'_, AgentWorkbench>,
) -> Result<Snapshot, &'static str> {
    require_main(&webview)?;
    let registry = state.registry.lock_recover();
    Ok(Snapshot {
        limit: LIMIT,
        project: registry.project.clone(),
        executable: registry.executable.clone(),
        sessions: registry.sessions.iter().map(|entry| entry.info()).collect(),
    })
}

#[tauri::command]
pub(crate) async fn agent_workbench_tools(webview: Webview) -> Result<Vec<ToolInfo>, &'static str> {
    require_main(&webview)?;
    async_runtime::spawn_blocking(|| {
        let path = crate::commands::effective_path_string();
        launch::TOOLS
            .iter()
            .map(|tool| ToolInfo {
                id: tool.id,
                label: tool.label,
                available: launch::resolve(tool, path.as_ref()).is_some(),
            })
            .collect()
    })
    .await
    .map_err(|_| "discovery_failed")
}

async fn pick(
    webview: Webview,
    state: State<'_, AgentWorkbench>,
    executable: bool,
) -> Result<Option<Selection>, &'static str> {
    require_main(&webview)?;
    let _permit = state.picker.try_acquire().map_err(|_| "picker_busy")?;
    let (send, receive) = oneshot::channel();
    let file = webview
        .app_handle()
        .dialog()
        .file()
        .set_parent(&webview.window());
    let complete = move |path| {
        let _ = send.send(path);
    };
    if executable {
        file.add_filter("Windows executable", &["exe"])
            .pick_file(complete);
    } else {
        file.pick_folder(complete);
    }
    let Some(chosen) = receive.await.map_err(|_| "picker_failed")? else {
        return Ok(None);
    };
    let path = chosen.into_path().map_err(|_| "not_local_path")?;
    let path = async_runtime::spawn_blocking(move || {
        if executable {
            launch::local_executable(&path)
        } else {
            launch::local_directory(&path)
        }
    })
    .await
    .map_err(|_| "picker_failed")?
    .map_err(|_| "not_local_path")?;
    let selection = Selection {
        id: Uuid::new_v4(),
        path,
    };
    let mut registry = state.registry.lock_recover();
    if registry.closing {
        return Err("workbench_closing");
    }
    if executable {
        registry.executable = Some(selection.clone());
    } else {
        registry.project = Some(selection.clone());
    }
    Ok(Some(selection))
}

#[tauri::command]
pub(crate) async fn agent_workbench_pick_project(
    webview: Webview,
    state: State<'_, AgentWorkbench>,
) -> Result<Option<Selection>, &'static str> {
    pick(webview, state, false).await
}

#[tauri::command]
pub(crate) async fn agent_workbench_pick_executable(
    webview: Webview,
    state: State<'_, AgentWorkbench>,
) -> Result<Option<Selection>, &'static str> {
    pick(webview, state, true).await
}

fn pi_override_error(args: &[String]) -> Option<&'static str> {
    if args
        .iter()
        .any(|arg| arg == "--model" || arg.starts_with("--model="))
    {
        Some("pi_model_override")
    } else if args
        .iter()
        .any(|arg| arg == "--agent-dir" || arg.starts_with("--agent-dir="))
    {
        Some("pi_agent_dir_override")
    } else {
        None
    }
}

fn start_name(request: &Start) -> Option<&str> {
    request
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn validate_start(request: &Start, tool: Option<&launch::Tool>) -> Result<(), &'static str> {
    if request.args.len() > 64
        || request.args.iter().any(|arg| arg.contains('\0'))
        || request.args.iter().map(|arg| arg.len()).sum::<usize>() > INPUT_LIMIT
    {
        return Err("invalid_arguments");
    }
    if tool.is_none() && request.tool != "custom" {
        return Err("unknown_tool");
    }
    if tool.is_some_and(|tool| tool.id == "pi") {
        if let Some(error) = pi_override_error(&request.args) {
            return Err(error);
        }
    }
    let name = start_name(request);
    if name.is_some_and(|s| s.len() > 192 || s.chars().any(char::is_control)) {
        return Err("invalid_name");
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn agent_workbench_start(
    webview: Webview,
    state: State<'_, AgentWorkbench>,
    request: Start,
) -> Result<Uuid, &'static str> {
    require_main(&webview)?;
    let tool = launch::TOOLS.iter().find(|tool| tool.id == request.tool);
    validate_start(&request, tool)?;
    let id = Uuid::new_v4();
    let gateway = Arc::clone(&state.gateway);
    let (send, receive) = mpsc::sync_channel(16);
    let (finished, _) = watch::channel(false);
    let (session, custom) = {
        let mut registry = state.registry.lock_recover();
        if registry.closing {
            return Err("workbench_closing");
        }
        if registry.sessions.len() == LIMIT {
            return Err("session_limit");
        }
        let source = registry
            .project
            .as_ref()
            .filter(|p| p.id == request.project_id)
            .ok_or("project_not_selected")?
            .path
            .clone();
        let custom = if tool.is_none() {
            Some(
                registry
                    .executable
                    .as_ref()
                    .filter(|p| Some(p.id) == request.executable_id)
                    .ok_or("executable_not_selected")?
                    .path
                    .clone(),
            )
        } else {
            None
        };
        let label = start_name(&request)
            .or_else(|| tool.map(|tool| tool.label))
            .or_else(|| custom.as_deref()?.file_stem()?.to_str())
            .unwrap_or("Agent")
            .to_owned();
        let session = Arc::new(Session {
            live: Mutex::new(Live {
                info: SessionInfo {
                    id,
                    tool: request.tool,
                    label,
                    source,
                    mode: request.mode,
                    cwd: None,
                    branch: None,
                    baseline: None,
                    phase: Phase::Preparing,
                    exit_code: None,
                    error: None,
                },
                stop: false,
            }),
            output: Mutex::default(),
            requests: send,
            finished,
        });
        registry.sessions.push(Arc::clone(&session));
        (session, custom)
    };
    let git = Arc::clone(&state.git);
    async_runtime::spawn(async move {
        let tracked = Arc::clone(&session);
        let result = prepare_session(&session, git, tool, custom, request.args, gateway).await;
        match result {
            Ok(Some((program, workspace, path, pi_dir, caller_key))) => {
                let work = async_runtime::spawn_blocking(move || {
                    run_terminal(
                        session,
                        receive,
                        program,
                        &workspace.cwd,
                        &path,
                        pi_dir,
                        caller_key,
                    );
                });
                if work.await.is_err() {
                    tracked.finish(None, Some("host_failed"));
                }
            }
            Ok(None) => tracked.finish(None, None),
            Err(error) => tracked.finish(None, Some(error)),
        }
    });
    Ok(id)
}

async fn prepare_session(
    session: &Session,
    git: Arc<tokio::sync::Mutex<()>>,
    tool: Option<&'static launch::Tool>,
    custom: Option<PathBuf>,
    args: Vec<String>,
    gateway: Arc<GatewaySlot>,
) -> Result<
    Option<(
        launch::Program,
        launch::Workspace,
        OsString,
        Option<PathBuf>,
        Option<CallerKeyGuard>,
    )>,
    &'static str,
> {
    let isolate_pi = tool.is_some_and(|tool| tool.id == "pi");
    let (id, source, shared) = {
        let live = session.live.lock_recover();
        (
            live.info.id,
            live.info.source.clone(),
            matches!(live.info.mode, DirectoryMode::Shared),
        )
    };
    let (program, path, storage) = async_runtime::spawn_blocking(move || {
        let path = OsString::from(crate::commands::effective_path_string());
        let mut program = match (tool, custom) {
            (Some(tool), _) => launch::resolve(tool, &path).ok_or("tool_not_found")?,
            (None, Some(executable)) => launch::Program {
                executable: launch::local_executable(&executable).map_err(|_| "tool_not_found")?,
                args: Vec::new(),
            },
            _ => return Err("unknown_tool"),
        };
        program.args.extend(args.into_iter().map(OsString::from));
        let storage = crate::config::get_app_config_dir().join("agent-worktrees");
        Ok((program, path, storage))
    })
    .await
    .map_err(|_| "discovery_failed")??;
    let _git = if shared { None } else { Some(git.lock().await) };
    if session.live.lock_recover().stop {
        return Ok(None);
    }
    let workspace = launch::prepare(&source, &storage, id, shared, &path).await?;
    {
        let mut live = session.live.lock_recover();
        live.info.cwd = Some(workspace.cwd.clone());
        live.info.branch.clone_from(&workspace.branch);
        live.info.baseline.clone_from(&workspace.baseline);
        if live.stop {
            return Ok(None);
        }
    }
    let (pi_dir, caller_key) = if isolate_pi {
        let config = crate::config::get_app_config_dir();
        let prepared = crate::pi_takeover::prepare_launch(
            &config,
            crate::pi_takeover::DEFAULT_PROFILE_ID,
            &id.to_string(),
        )
        .map_err(|_| "pi_launch_failed")?;
        let caller_key = match prepared.route {
            Some(route) => {
                let gateway = gateway
                    .get_or_try_init(|| crate::agent_gateway::AgentGateway::start_default(&config))
                    .await
                    .map_err(|error| {
                        log::warn!("[AgentGateway] startup rejected: {error}");
                        "agent_gateway_unavailable"
                    })?;
                let issued = gateway
                    .issue(crate::agent_gateway::CallerGrant {
                        profile_id: crate::pi_takeover::DEFAULT_PROFILE_ID.to_string(),
                        route_revision: route.generation,
                        models: vec![route.model],
                    })
                    .map_err(|error| {
                        log::warn!("[AgentGateway] caller key issue rejected: {error}");
                        "agent_gateway_unavailable"
                    })?;
                let (secret, key_id) = issued.into_secret();
                Some(CallerKeyGuard {
                    gateway: Arc::clone(gateway),
                    key_id,
                    secret,
                })
            }
            None => None,
        };
        (Some(prepared.dir), caller_key)
    } else {
        (None, None)
    };
    Ok(Some((program, workspace, path, pi_dir, caller_key)))
}

fn pi_environment(pi_dir: Option<&std::path::Path>, caller_key: Option<&str>) -> pty::EnvOverrides {
    let Some(dir) = pi_dir else {
        return pty::EnvOverrides::default();
    };
    let mut set = vec![(
        OsString::from(crate::pi_takeover::PI_AGENT_DIR_ENV),
        dir.as_os_str().to_os_string(),
    )];
    if let Some(caller_key) = caller_key {
        set.push((
            OsString::from(crate::pi_takeover::CALLER_KEY_ENV),
            OsString::from(caller_key),
        ));
    }
    pty::EnvOverrides {
        set,
        // Only Convia may provide the caller key. Never inherit it from the
        // desktop process environment.
        remove: vec![OsString::from(crate::pi_takeover::CALLER_KEY_ENV)],
    }
}

fn run_terminal(
    session: Arc<Session>,
    receive: mpsc::Receiver<Request>,
    program: launch::Program,
    cwd: &std::path::Path,
    path: &std::ffi::OsStr,
    pi_dir: Option<PathBuf>,
    caller_key: Option<CallerKeyGuard>,
) {
    if session.live.lock_recover().stop {
        session.finish(None, None);
        return;
    }
    let env = pi_environment(
        pi_dir.as_deref(),
        caller_key.as_ref().map(|caller| caller.secret.as_str()),
    );
    let weak = Arc::downgrade(&session);
    let pty = match pty::Pty::start(
        &program.executable,
        &program.args,
        cwd,
        path,
        &env,
        100,
        28,
        move |bytes| {
            if let Some(session) = weak.upgrade() {
                session.output.lock_recover().push(bytes);
            }
        },
    ) {
        Ok(pty) => pty,
        Err(_) => {
            session.finish(None, Some("terminal_start_failed"));
            return;
        }
    };
    {
        let mut live = session.live.lock_recover();
        if !live.stop {
            live.info.phase = Phase::Running;
        }
    }
    let mut size = (100, 28);
    let mut stopping = false;
    loop {
        match pty.try_exit() {
            Ok(Some(code)) => {
                // Keep draining while ConPTY closes, then publish the confirmed exit.
                drop(pty);
                session.finish(Some(code), None);
                return;
            }
            Ok(None) => {}
            Err(_) => {
                let mut live = session.live.lock_recover();
                live.info.phase = Phase::Unconfirmed;
                live.info.error = Some("terminal_state_unknown");
            }
        }
        let stop = {
            let mut live = session.live.lock_recover();
            std::mem::take(&mut live.stop)
        };
        if stop && !stopping {
            if pty.terminate().is_ok() {
                stopping = true;
            } else {
                let mut live = session.live.lock_recover();
                live.info.phase = Phase::Unconfirmed;
                live.info.error = Some("terminal_stop_failed");
            }
        }
        if let Ok(request) = receive.recv_timeout(POLL) {
            // Serialize the native call with user stop acceptance; writes never retry.
            let live = session.live.lock_recover();
            let result = if !matches!(live.info.phase, Phase::Running) {
                Err("session_not_running")
            } else {
                match request.action {
                    Action::Input(bytes) => pty.write(&bytes).map_err(|_| "input_unconfirmed"),
                    Action::Resize(cols, rows) => {
                        if size == (cols, rows) {
                            Ok(0)
                        } else {
                            pty.resize(cols, rows)
                                .map(|()| {
                                    size = (cols, rows);
                                    0
                                })
                                .map_err(|_| "resize_failed")
                        }
                    }
                }
            };
            let _ = request.reply.send(result);
        }
    }
}

#[tauri::command]
pub(crate) async fn agent_workbench_read(
    webview: Webview,
    state: State<'_, AgentWorkbench>,
    session_id: Uuid,
    cursor: u64,
) -> Result<Response, &'static str> {
    require_main(&webview)?;
    let session = state.session(session_id)?;
    let bytes = session.output.lock_recover().packet(cursor)?;
    Ok(Response::new(bytes))
}

#[tauri::command]
pub(crate) async fn agent_workbench_input(
    webview: Webview,
    state: State<'_, AgentWorkbench>,
    session_id: Uuid,
    bytes: Vec<u8>,
) -> Result<usize, &'static str> {
    require_main(&webview)?;
    if bytes.is_empty() || bytes.len() > INPUT_LIMIT {
        return Err("invalid_input");
    }
    state
        .session(session_id)?
        .request(Action::Input(bytes))
        .await
}

#[tauri::command]
pub(crate) async fn agent_workbench_resize(
    webview: Webview,
    state: State<'_, AgentWorkbench>,
    session_id: Uuid,
    cols: u16,
    rows: u16,
) -> Result<(), &'static str> {
    require_main(&webview)?;
    if !(20..=300).contains(&cols) || !(4..=120).contains(&rows) {
        return Err("invalid_dimensions");
    }
    state
        .session(session_id)?
        .request(Action::Resize(cols, rows))
        .await
        .map(|_| ())
}

#[tauri::command]
pub(crate) async fn agent_workbench_stop(
    webview: Webview,
    state: State<'_, AgentWorkbench>,
    session_id: Uuid,
) -> Result<(), &'static str> {
    require_main(&webview)?;
    state.session(session_id)?.stop();
    Ok(())
}

#[tauri::command]
pub(crate) async fn agent_workbench_remove(
    webview: Webview,
    state: State<'_, AgentWorkbench>,
    session_id: Uuid,
) -> Result<(), &'static str> {
    require_main(&webview)?;
    let mut registry = state.registry.lock_recover();
    let index = registry
        .sessions
        .iter()
        .position(|entry| entry.live.lock_recover().info.id == session_id)
        .ok_or("session_not_found")?;
    if !*registry.sessions[index].finished.borrow() {
        return Err("session_still_active");
    }
    registry.sessions.remove(index);
    Ok(())
}

pub(crate) fn request_shutdown(app: &AppHandle) {
    let state = app.state::<AgentWorkbench>();
    let mut registry = state.registry.lock_recover();
    registry.closing = true;
    for session in &registry.sessions {
        session.stop();
    }
}

pub(crate) async fn wait_for_shutdown(app: &AppHandle) {
    let state = app.state::<AgentWorkbench>();
    let signals: Vec<_> = state
        .registry
        .lock_recover()
        .sessions
        .iter()
        .map(|session| session.finished.subscribe())
        .collect();
    let drained = async {
        for mut signal in signals {
            let _ = signal.wait_for(|done| *done).await;
        }
    };
    if tokio::time::timeout(Duration::from_secs(3), drained)
        .await
        .is_err()
    {
        log::warn!("Agent workbench shutdown not confirmed before process exit; Windows Jobs retain kill-on-close");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(tool: &str, args: &[&str]) -> Start {
        Start {
            project_id: Uuid::nil(),
            tool: tool.to_owned(),
            executable_id: None,
            label: None,
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            mode: DirectoryMode::Isolated,
        }
    }

    fn pi() -> Option<&'static launch::Tool> {
        launch::TOOLS.iter().find(|tool| tool.id == "pi")
    }

    #[test]
    fn pi_start_rejects_agent_dir_overrides() {
        assert_eq!(
            validate_start(&start("pi", &["--agent-dir", "C:\\pi"]), pi()),
            Err("pi_agent_dir_override")
        );
        assert_eq!(
            validate_start(&start("pi", &["--agent-dir=C:\\pi"]), pi()),
            Err("pi_agent_dir_override")
        );
    }

    #[test]
    fn pi_start_still_rejects_model_overrides() {
        assert_eq!(
            validate_start(&start("pi", &["--model", "x"]), pi()),
            Err("pi_model_override")
        );
        assert_eq!(
            validate_start(&start("pi", &["--model=x"]), pi()),
            Err("pi_model_override")
        );
    }

    #[test]
    fn pi_start_accepts_ordinary_arguments() {
        assert_eq!(
            validate_start(&start("pi", &["--verbose", "prompt"]), pi()),
            Ok(())
        );
    }

    #[test]
    fn non_pi_start_keeps_agent_dir_arguments() {
        assert_eq!(
            validate_start(&start("custom", &["--agent-dir", "X"]), None),
            Ok(())
        );
    }

    #[test]
    fn isolated_pi_environment_sets_only_the_managed_directory_and_key() {
        let env = pi_environment(
            Some(std::path::Path::new("C:\\managed\\launch")),
            Some("key"),
        );
        assert_eq!(env.remove, vec![OsString::from("CLASHO_CALLER_KEY")]);
        assert!(env.set.iter().any(|(key, value)| {
            key == &OsString::from("PI_CODING_AGENT_DIR")
                && value == &OsString::from("C:\\managed\\launch")
        }));
        assert!(env.set.iter().any(|(key, value)| {
            key == &OsString::from("CLASHO_CALLER_KEY") && value == &OsString::from("key")
        }));
    }

    #[test]
    fn isolated_pi_environment_without_key_still_removes_inherited_key() {
        let env = pi_environment(Some(std::path::Path::new("C:\\managed\\launch")), None);
        assert_eq!(env.remove, vec![OsString::from("CLASHO_CALLER_KEY")]);
        assert_eq!(env.set.len(), 1);
        assert_eq!(env.set[0].0, OsString::from("PI_CODING_AGENT_DIR"));
    }

    #[test]
    fn an_isolated_pi_start_keeps_the_caller_key_out_of_argv() {
        // The credential is minted after validation and injected only as an
        // environment override; no start argument can carry it.
        const SECRET: &str = "synthetic-caller-key-7f3a";
        let env = pi_environment(
            Some(std::path::Path::new("C:\\managed\\launch")),
            Some(SECRET),
        );
        assert!(
            env.set
                .iter()
                .any(|(key, value)| key == &OsString::from("CLASHO_CALLER_KEY")
                    && value == &OsString::from(SECRET)),
            "the key is delivered through the environment override"
        );
        // Arguments that could redirect the model or agent directory are the
        // only argv-based route to a credential, and both are rejected outright.
        for redirected in [
            vec!["--model".to_owned(), SECRET.to_owned()],
            vec![format!("--model={SECRET}")],
            vec!["--agent-dir".to_owned(), SECRET.to_owned()],
        ] {
            assert!(
                pi_override_error(&redirected).is_some(),
                "a redirected start must be rejected: {redirected:?}"
            );
        }
    }

    #[test]
    fn non_isolated_start_does_not_touch_the_environment() {
        let env = pi_environment(None, Some("unused"));
        assert!(env.set.is_empty());
        assert!(env.remove.is_empty());
    }
}
