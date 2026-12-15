import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Columns2,
  FolderOpen,
  Plus,
  Radio,
  TerminalSquare,
} from "lucide-react";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  agentWorkbenchApi,
  sessionFinished,
  type AgentSession,
  type AgentTool,
  type DirectoryMode,
} from "@/lib/api/agentWorkbench";
import { cleanPaste, TerminalPane, type TerminalPort } from "./TerminalPane";
import "@xterm/xterm/css/xterm.css";
import "./agent-workbench.css";

const errorKeys = new Set([
  "access_denied",
  "discovery_failed",
  "picker_busy",
  "picker_failed",
  "not_local_path",
  "invalid_arguments",
  "unknown_tool",
  "invalid_name",
  "workbench_closing",
  "session_limit",
  "project_not_selected",
  "executable_not_selected",
  "tool_not_found",
  "pi_launch_failed",
  "agent_gateway_unavailable",
  "pi_agent_dir_override",
  "pi_model_override",
  "host_failed",
  "terminal_start_failed",
  "terminal_state_unknown",
  "terminal_stop_failed",
  "invalid_cursor",
  "session_not_found",
  "session_not_running",
  "terminal_busy",
  "input_unconfirmed",
  "resize_failed",
  "invalid_input",
  "invalid_dimensions",
  "session_still_active",
  "invalid_output",
  "terminal_not_connected",
  "clipboard_failed",
  "worktree_failed",
  "git_not_found",
  "not_git_workspace",
  "worktree_location_invalid",
  "workspace_unavailable",
]);

type Modal = "new" | "broadcast" | { stop: AgentSession };

type Receipt = {
  id: string;
  label: string;
  code: string;
  accepted?: number;
  total?: number;
};

const noSessions: readonly AgentSession[] = [];

export default function AgentWorkbenchPane() {
  const { t } = useTranslation();
  const text = (key: string) => t(`workbench.sessions.${key}`);
  const message = (code: string, accepted?: number, total?: number) => {
    if (code === "partial_input")
      return t("workbench.sessions.partialInput", { accepted, total });
    if (code === "sent") return text("sent");
    return text(`error.${errorKeys.has(code) ? code : "connection_failed"}`);
  };
  const [snapshot, setSnapshot] = useState<Awaited<
    ReturnType<typeof agentWorkbenchApi.snapshot>
  > | null>(null);
  const [tools, setTools] = useState<AgentTool[] | null>(null);
  const [tool, setTool] = useState("");
  const [mode, setMode] = useState<DirectoryMode>("isolated");
  const [label, setLabel] = useState("");
  const [args, setArgs] = useState("");
  const [selected, setSelected] = useState<string | null>(null);
  const [split, setSplit] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [modal, setModal] = useState<Modal | null>(null);
  const [busy, setBusy] = useState(false);
  const [discovering, setDiscovering] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [snapshotError, setSnapshotError] = useState(false);
  const [targets, setTargets] = useState(new Set<string>());
  const [broadcastText, setBroadcastText] = useState("");
  const [pressEnter, setPressEnter] = useState(false);
  const [receipts, setReceipts] = useState<Receipt[]>([]);
  const [readyIds, setReadyIds] = useState<ReadonlySet<string>>(new Set());
  const live = useRef(false);
  const serial = useRef(0);
  const action = useRef(false);
  const findingTools = useRef(false);
  const ports = useRef(new Map<string, TerminalPort>());
  const root = useRef<HTMLElement>(null);
  const newSession = useRef<HTMLButtonElement>(null);
  const returnFocus = useRef<HTMLElement | null>(null);
  const launchedSession = useRef<string | null>(null);
  const sessions = snapshot?.sessions ?? noSessions;
  const active =
    sessions.find((session) => session.id === selected) ?? sessions[0];
  const running = sessions.filter((session) => session.phase === "running");
  const pending = sessions.some((session) => !sessionFinished(session.phase));
  const ready = running.filter((session) => readyIds.has(session.id));
  const toolReady =
    tool === "custom"
      ? !!snapshot?.executable
      : !!tools?.some((entry) => entry.id === tool && entry.available);
  const limit = snapshot?.limit ?? 16;
  const full = sessions.length >= limit;
  const showSplit = split && sessions.length > 1 && !expanded;
  useEffect(() => {
    if (sessions.length < 2) setSplit(false);
    if (!sessions.length) setExpanded(false);
  }, [sessions.length]);

  const refresh = useCallback(async () => {
    const request = ++serial.current;
    try {
      const result = await agentWorkbenchApi.snapshot();
      if (live.current && serial.current === request) {
        setSnapshot(result);
        setSnapshotError(false);
      }
    } catch {
      if (live.current && serial.current === request) setSnapshotError(true);
    }
  }, []);

  useEffect(() => {
    live.current = true;
    void refresh();
    return () => {
      live.current = false;
      serial.current += 1;
    };
  }, [refresh]);

  useEffect(() => {
    if (!pending) return;
    let disposed = false;
    let timer = window.setTimeout(pull, 350);
    async function pull() {
      await refresh();
      if (!disposed)
        timer = window.setTimeout(pull, document.hidden ? 1200 : 350);
    }
    return () => {
      disposed = true;
      window.clearTimeout(timer);
    };
  }, [pending, refresh]);

  const register = useCallback((id: string, port: TerminalPort | null) => {
    if (port) ports.current.set(id, port);
    else ports.current.delete(id);
  }, []);

  const onReady = useCallback((id: string, connected: boolean) => {
    setReadyIds((current) => {
      if (current.has(id) === connected) return current;
      const next = new Set(current);
      if (connected) next.add(id);
      else next.delete(id);
      return next;
    });
  }, []);

  const focusSession = useCallback((id: string) => {
    setSelected(id);
    requestAnimationFrame(() => {
      const port = ports.current.get(id);
      if (port) port.focus();
      else
        root.current
          ?.querySelector<HTMLButtonElement>(`[data-session="${id}"]`)
          ?.focus();
    });
  }, []);

  useEffect(() => {
    const element = root.current;
    if (!element) return;
    function focusKey(event: KeyboardEvent) {
      if (modal || event.ctrlKey || event.metaKey) return;
      if (
        event.key === "F6" &&
        !event.altKey &&
        event.target instanceof Element &&
        event.target.closest(".wb-terminal-screen")
      ) {
        event.preventDefault();
        event.stopPropagation();
        setExpanded(false);
        requestAnimationFrame(() =>
          element
            ?.querySelector<HTMLButtonElement>(
              '[data-session][aria-pressed="true"]',
            )
            ?.focus(),
        );
        return;
      }
      if (!event.altKey || event.shiftKey || !/^[1-9]$/.test(event.key)) return;
      const session = snapshot?.sessions[Number(event.key) - 1];
      if (!session) return;
      event.preventDefault();
      event.stopPropagation();
      focusSession(session.id);
    }
    element.addEventListener("keydown", focusKey, true);
    return () => element.removeEventListener("keydown", focusKey, true);
  }, [focusSession, modal, snapshot]);

  async function discover() {
    if (findingTools.current) return;
    findingTools.current = true;
    setDiscovering(true);
    setError(null);
    try {
      const found = await agentWorkbenchApi.tools();
      if (!live.current) return;
      setTools(found);
      setTool(
        (previous) =>
          previous || found.find((entry) => entry.available)?.id || "custom",
      );
    } catch {
      if (live.current) setError("discovery_failed");
    } finally {
      findingTools.current = false;
      if (live.current) setDiscovering(false);
    }
  }

  function show(next: Modal) {
    returnFocus.current =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    setError(null);
    if (next === "new") setMode("isolated");
    setModal(next);
  }

  function run(operation: () => Promise<void>) {
    if (action.current) return;
    action.current = true;
    setBusy(true);
    setError(null);
    void operation()
      .catch((reason: unknown) => {
        if (live.current)
          setError(typeof reason === "string" ? reason : "connection_failed");
      })
      .finally(() => {
        action.current = false;
        if (live.current) setBusy(false);
      });
  }

  function start() {
    if (!snapshot?.project || !toolReady || full) return;
    const projectId = snapshot.project.id;
    const executableId =
      tool === "custom" ? (snapshot.executable?.id ?? null) : null;
    const argv = args ? args.replace(/\r\n?/g, "\n").split("\n") : [];
    run(async () => {
      const id = await agentWorkbenchApi.start({
        projectId,
        executableId,
        tool,
        mode,
        label: label.trim() || null,
        args: argv,
      });
      await refresh();
      if (!live.current) return;
      setSelected(id);
      launchedSession.current = id;
      setArgs("");
      setLabel("");
      setModal(null);
    });
  }

  function broadcast() {
    const body = cleanPaste(broadcastText);
    const recipients = sessions.filter((session) => targets.has(session.id));
    if (!body.trim() || !recipients.length) return;
    run(async () => {
      const outcomes = await Promise.all(
        recipients.map(async ({ id, label }): Promise<Receipt> => {
          try {
            const port = ports.current.get(id);
            if (!port) return { id, label, code: "terminal_not_connected" };
            const { accepted, total } = await port.sendText(body, pressEnter);
            return {
              id,
              label,
              accepted,
              total,
              code: accepted === total ? "sent" : "partial_input",
            };
          } catch (reason) {
            return {
              id,
              label,
              code: typeof reason === "string" ? reason : "connection_failed",
            };
          }
        }),
      );
      if (live.current) {
        setReceipts(outcomes);
        setModal(null);
      }
    });
  }

  function remove(id: string) {
    run(async () => {
      await agentWorkbenchApi.remove(id);
      setExpanded(false);
      await refresh();
      if (live.current)
        requestAnimationFrame(() => {
          (
            root.current?.querySelector<HTMLButtonElement>(
              '[data-session][aria-pressed="true"]',
            ) ?? newSession.current
          )?.focus();
        });
    });
  }

  const badge = (session: AgentSession) => text(`state.${session.phase}`);
  const isNew = modal === "new";
  const isBroadcast = modal === "broadcast";
  const stop = typeof modal === "object" && modal !== null ? modal.stop : null;

  return (
    <section
      className="wb-session-workbench"
      data-expanded={expanded}
      aria-labelledby="wb-sessions-title"
      ref={root}
    >
      <header className="wb-sessions-header">
        <div>
          <h2 id="wb-sessions-title">{text("title")}</h2>
          <p>
            {t("workbench.sessions.count", {
              running: running.length,
              total: sessions.length,
              limit,
            })}
          </p>
        </div>
        <div className="wb-session-actions">
          {sessions.length > 1 && (
            <button
              type="button"
              className="wb-back"
              aria-pressed={split}
              onClick={() => setSplit(!split)}
            >
              <Columns2 aria-hidden="true" /> {text("split")}
            </button>
          )}
          {ready.length > 1 && (
            <button
              type="button"
              className="wb-back"
              onClick={() => {
                setTargets(new Set());
                setPressEnter(false);
                setBroadcastText("");
                show("broadcast");
              }}
            >
              <Radio aria-hidden="true" /> {text("broadcast")}
            </button>
          )}
          <button
            ref={newSession}
            type="button"
            className="wb-action"
            disabled={full || !snapshot || busy}
            onClick={() => {
              show("new");
              if (!tools) void discover();
            }}
          >
            <Plus aria-hidden="true" /> {text("new")}
          </button>
        </div>
      </header>
      {snapshotError ? (
        <div className="wb-session-message" role="alert">
          {text("error.connection_failed")}{" "}
          <button
            className="wb-back"
            type="button"
            onClick={() => void refresh()}
          >
            {t("common.retry")}
          </button>
        </div>
      ) : !snapshot ? (
        <p role="status">{t("common.loading")}</p>
      ) : null}
      {error && modal === null && (
        <p className="wb-session-message" role="alert">
          {message(error)}
        </p>
      )}
      {full && (
        <p className="wb-session-message" role="status">
          {text("error.session_limit")}
        </p>
      )}
      {receipts.length > 0 && (
        <div className="wb-session-message wb-session-receipts" role="status">
          <div>
            <strong>{text("broadcastResult")}</strong>{" "}
            <button
              className="wb-back"
              type="button"
              onClick={() => setReceipts([])}
            >
              {text("dismiss")}
            </button>
          </div>
          <ul>
            {receipts.map(({ id, label, code, accepted, total }) => (
              <li key={id}>
                {label} · {message(code, accepted, total)}
              </li>
            ))}
          </ul>
        </div>
      )}
      {snapshot && !sessions.length && (
        <div className="wb-session-empty">
          <TerminalSquare aria-hidden="true" />
          <div>
            <strong>{text("emptyTitle")}</strong>
            <p>{text("empty")}</p>
          </div>
        </div>
      )}
      {sessions.length > 0 && (
        <div className="wb-sessions-grid">
          <div
            className="wb-session-list"
            role="group"
            aria-label={text("list")}
            aria-description={text("shortcutHint")}
          >
            {sessions.map((session, index) => (
              <button
                type="button"
                className="wb-session-row"
                data-session={session.id}
                key={session.id}
                title={`${session.label} — ${session.cwd ?? session.source}`}
                aria-keyshortcuts={index < 9 ? `Alt+${index + 1}` : undefined}
                aria-pressed={active?.id === session.id}
                onClick={() => focusSession(session.id)}
              >
                <span className="wb-session-index">{index + 1}</span>
                <span className="wb-session-name">{session.label}</span>
                <small>{badge(session)}</small>
              </button>
            ))}
          </div>
          <div className="wb-session-panes" data-split={showSplit}>
            {sessions.map((session) => (
              <TerminalPane
                key={session.id}
                session={session}
                visible={showSplit || active?.id === session.id}
                active={active?.id === session.id}
                expanded={expanded}
                onToggleExpand={() => {
                  setSelected(session.id);
                  setExpanded((current) => !current);
                }}
                register={register}
                onReady={onReady}
                message={message}
                onFocus={() => setSelected(session.id)}
                onStop={() => show({ stop: session })}
                onRemove={() => remove(session.id)}
              />
            ))}
          </div>
        </div>
      )}
      <Dialog
        open={modal !== null}
        onOpenChange={(open) => {
          if (!open && !action.current) setModal(null);
        }}
      >
        {modal && (
          <DialogContent
            className="wb-session-dialog"
            onCloseAutoFocus={(event) => {
              event.preventDefault();
              const launched = launchedSession.current;
              if (launched) {
                launchedSession.current = null;
                focusSession(launched);
                return;
              }
              const target = returnFocus.current;
              if (target?.isConnected && !target.matches(":disabled"))
                target.focus();
              else newSession.current?.focus();
            }}
          >
            <DialogHeader>
              <DialogTitle>
                {text(isNew ? "new" : isBroadcast ? "broadcast" : "end")}
              </DialogTitle>
              <DialogDescription>
                {isNew
                  ? text("newDescription")
                  : isBroadcast
                    ? text("broadcastDescription")
                    : t("workbench.sessions.endDescription", {
                        label: stop?.label,
                      })}
              </DialogDescription>
            </DialogHeader>
            <div className="wb-session-dialog-body">
              {isNew && (
                <form
                  id="wb-session-launch-form"
                  className="wb-session-form"
                  onSubmit={(event) => {
                    event.preventDefault();
                    start();
                  }}
                >
                  <div className="wb-session-field">
                    <span id="wb-session-project-label">{text("project")}</span>
                    <button
                      type="button"
                      className="wb-session-control wb-session-picker"
                      aria-labelledby="wb-session-project-label wb-session-project-path"
                      disabled={busy}
                      title={snapshot?.project?.path}
                      onClick={() =>
                        run(async () => {
                          if (await agentWorkbenchApi.pickProject())
                            await refresh();
                        })
                      }
                    >
                      <FolderOpen aria-hidden="true" />{" "}
                      <span id="wb-session-project-path">
                        {snapshot?.project?.path ?? text("chooseProject")}
                      </span>
                    </button>
                  </div>
                  <label className="wb-session-field">
                    <span>{text("tool")}</span>
                    <select
                      className="wb-session-control"
                      disabled={busy || discovering}
                      value={tool}
                      onChange={(event) => setTool(event.target.value)}
                    >
                      {!tool && (
                        <option value="" disabled>
                          {discovering
                            ? t("common.loading")
                            : text("selectTool")}
                        </option>
                      )}
                      {tools?.map((entry) => (
                        <option
                          key={entry.id}
                          value={entry.id}
                          disabled={!entry.available}
                        >
                          {entry.label}
                          {!entry.available && ` · ${text("notFound")}`}
                        </option>
                      ))}
                      <option value="custom">{text("custom")}</option>
                    </select>
                  </label>
                  <button
                    type="button"
                    className="wb-back wb-session-discover"
                    disabled={busy || discovering}
                    onClick={() => void discover()}
                  >
                    {text("refreshTools")}
                  </button>
                  {tool === "custom" && (
                    <div className="wb-session-field">
                      <span id="wb-session-executable-label">
                        {text("executable")}
                      </span>
                      <button
                        type="button"
                        className="wb-session-control wb-session-picker"
                        aria-labelledby="wb-session-executable-label wb-session-executable-path"
                        disabled={busy}
                        title={snapshot?.executable?.path}
                        onClick={() =>
                          run(async () => {
                            if (await agentWorkbenchApi.pickExecutable())
                              await refresh();
                          })
                        }
                      >
                        <span id="wb-session-executable-path">
                          {snapshot?.executable?.path ??
                            text("chooseExecutable")}
                        </span>
                      </button>
                    </div>
                  )}
                  <fieldset className="wb-session-mode">
                    <legend>{text("mode")}</legend>
                    <label>
                      <input
                        type="radio"
                        name="wb-session-mode"
                        checked={mode === "isolated"}
                        disabled={busy}
                        onChange={() => setMode("isolated")}
                      />
                      {text("isolated")}
                    </label>
                    <label>
                      <input
                        type="radio"
                        name="wb-session-mode"
                        checked={mode === "shared"}
                        disabled={busy}
                        onChange={() => setMode("shared")}
                      />
                      {text("shared")}
                    </label>
                    <p>
                      {text(
                        mode === "isolated"
                          ? "isolatedDescription"
                          : "sharedDescription",
                      )}
                    </p>
                  </fieldset>
                  <details>
                    <summary>{text("options")}</summary>
                    <label className="wb-session-field">
                      <span>{text("name")}</span>
                      <input
                        className="wb-session-control"
                        maxLength={64}
                        value={label}
                        disabled={busy}
                        onChange={(event) => setLabel(event.target.value)}
                      />
                    </label>
                    <label className="wb-session-field">
                      <span>{text("args")}</span>
                      <textarea
                        className="wb-session-control"
                        rows={3}
                        maxLength={5000}
                        value={args}
                        disabled={busy}
                        onChange={(event) => setArgs(event.target.value)}
                      />
                    </label>
                  </details>
                </form>
              )}
              {isBroadcast && (
                <form
                  id="wb-session-broadcast-form"
                  className="wb-session-form"
                  onSubmit={(event) => {
                    event.preventDefault();
                    broadcast();
                  }}
                >
                  <fieldset className="wb-session-targets">
                    <legend>{text("recipients")}</legend>
                    {sessions.map((session, index) => {
                      const checked = targets.has(session.id);
                      if (session.phase !== "running" && !checked) return null;
                      const connected =
                        session.phase === "running" && readyIds.has(session.id);
                      return (
                        <label key={session.id}>
                          <input
                            type="checkbox"
                            disabled={busy || (!connected && !checked)}
                            checked={checked}
                            onChange={(event) => {
                              const selected = event.currentTarget.checked;
                              setTargets((current) => {
                                const next = new Set(current);
                                if (selected) next.add(session.id);
                                else next.delete(session.id);
                                return next;
                              });
                            }}
                          />
                          {index + 1}. {session.label}
                          {!connected && ` · ${text("notConnected")}`}
                        </label>
                      );
                    })}
                  </fieldset>
                  <label className="wb-session-field">
                    <span>{text("broadcastText")}</span>
                    <textarea
                      className="wb-session-control"
                      value={broadcastText}
                      rows={5}
                      maxLength={5000}
                      disabled={busy}
                      onChange={(event) => setBroadcastText(event.target.value)}
                    />
                  </label>
                  <label className="wb-session-enter">
                    <input
                      type="checkbox"
                      disabled={busy}
                      checked={pressEnter}
                      onChange={(event) => setPressEnter(event.target.checked)}
                    />
                    {text("pressEnter")}
                  </label>
                  {broadcastText.includes("\n") && (
                    <p role="note">{text("multilineWarning")}</p>
                  )}
                </form>
              )}
              {error && (
                <p className="wb-session-message" role="alert">
                  {message(error)}
                </p>
              )}
            </div>
            <DialogFooter>
              <button
                className="wb-back"
                type="button"
                disabled={busy}
                onClick={() => setModal(null)}
              >
                {t("common.cancel")}
              </button>
              {isNew && (
                <button
                  className="wb-action"
                  type="submit"
                  form="wb-session-launch-form"
                  disabled={busy || full || !snapshot?.project || !toolReady}
                >
                  {busy ? t("common.loading") : text("start")}
                </button>
              )}
              {isBroadcast && (
                <button
                  className="wb-action"
                  type="submit"
                  form="wb-session-broadcast-form"
                  disabled={
                    busy || !cleanPaste(broadcastText).trim() || !targets.size
                  }
                >
                  {busy ? t("common.loading") : text("send")}
                </button>
              )}
              {stop && (
                <button
                  className="wb-action wb-session-danger"
                  type="button"
                  disabled={busy}
                  onClick={() =>
                    run(async () => {
                      await agentWorkbenchApi.stop(stop.id);
                      await refresh();
                      if (live.current) setModal(null);
                    })
                  }
                >
                  {text("end")}
                </button>
              )}
            </DialogFooter>
          </DialogContent>
        )}
      </Dialog>
    </section>
  );
}
