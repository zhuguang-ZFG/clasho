import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  ChevronDown,
  ChevronUp,
  Maximize2,
  Minimize2,
  Search,
  Square,
  X,
} from "lucide-react";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon } from "@xterm/addon-search";
import {
  agentWorkbenchApi,
  sessionFinished,
  TERMINAL_INPUT_LIMIT,
  type AgentSession,
} from "@/lib/api/agentWorkbench";

const encoder = new TextEncoder();
const ctrlC = new Uint8Array([3]);
const escape = new Uint8Array([27]);

export function cleanPaste(text: string) {
  return text
    .replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/g, "")
    .replace(/\r\n?/g, "\n");
}

function framePaste(text: string, bracketed: boolean, enter: boolean) {
  const body = bracketed
    ? `\x1b[200~${text}\x1b[201~`
    : text.replace(/\n/g, "\r");
  return encoder.encode(enter ? `${body}\r` : body);
}

function issueCode(error: unknown) {
  return typeof error === "string" ? error : "connection_failed";
}

export type TerminalNotice = (
  code: string,
  accepted?: number,
  total?: number,
) => string;
export type TerminalPort = {
  focus(): void;
  sendText(
    text: string,
    enter: boolean,
  ): Promise<{ accepted: number; total: number }>;
};

type Props = {
  session: AgentSession;
  visible: boolean;
  active: boolean;
  expanded?: boolean;
  onToggleExpand?(): void;
  onFocus(): void;
  onStop(): void;
  onRemove(): void;
  register(id: string, port: TerminalPort | null): void;
  onReady(id: string, ready: boolean): void;
  message: TerminalNotice;
};

function colors() {
  if (matchMedia("(forced-colors: active)").matches) {
    const probe = document.createElement("span");
    probe.style.color = "CanvasText";
    probe.style.backgroundColor = "Canvas";
    document.body.append(probe);
    const style = getComputedStyle(probe);
    const theme = {
      background: style.backgroundColor,
      foreground: style.color,
      cursor: style.color,
    };
    probe.remove();
    return theme;
  }
  return {
    background: "#101d1a",
    foreground: "#e3efe8",
    cursor: "#86e0b7",
    selectionBackground: "#315b4d",
    black: "#50655e",
    red: "#ff9c99",
    green: "#8adeab",
    yellow: "#f5cd8b",
    blue: "#9bc6fa",
    magenta: "#ddb6ee",
    cyan: "#91d9d5",
    white: "#eff6f2",
  };
}

export function TerminalPane({
  session,
  visible,
  active,
  expanded,
  onToggleExpand,
  onFocus,
  onStop,
  onRemove,
  onReady,
  register,
  message,
}: Props) {
  const { t } = useTranslation();
  const key = (name: string) => t(`workbench.sessions.${name}`);
  const container = useRef<HTMLDivElement>(null);
  const searchBox = useRef<HTMLInputElement>(null);
  const terminalRef = useRef<Terminal | null>(null);
  const searchRef = useRef<SearchAddon | null>(null);
  const fitRef = useRef<(() => void) | null>(null);
  const sendRef = useRef<((data: Uint8Array) => Promise<number>) | null>(null);
  const latest = useRef({ session, visible, message });
  latest.current = { session, visible, message };
  const [opened, setOpened] = useState(visible || session.phase === "running");
  const [searchOpen, setSearchOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [searchResult, setSearchResult] = useState<boolean | null>(null);
  const [notice, setNotice] = useState("");
  const [paste, setPaste] = useState<string | null>(null);
  const [generation, setGeneration] = useState(0);
  const [disconnected, setDisconnected] = useState(false);
  const [ready, setReady] = useState(false);
  const [truncated, setTruncated] = useState(false);
  const id = session.id;
  const isPi = session.tool === "pi";
  const expandLabel = key(expanded ? "restorePane" : "expandPane");
  const interruptLabel = key(isPi ? "cancelRequest" : "interrupt");
  const finished = sessionFinished(session.phase);
  const endLabel = key(finished ? "closeView" : "end");

  function openSearch() {
    setSearchOpen(true);
    setSearchResult(null);
    requestAnimationFrame(() => {
      searchBox.current?.focus();
      searchBox.current?.select();
    });
  }

  useEffect(() => {
    if (visible || session.phase === "running") setOpened(true);
  }, [session.phase, visible]);

  useEffect(() => {
    if (visible) fitRef.current?.();
  }, [visible]);

  useEffect(() => {
    const node = container.current;
    if (!opened || !node) return;
    const element = node;
    let disposed = false;
    let accepting = false;
    function acceptInput(next: boolean) {
      if (accepting === next) return;
      accepting = next;
      setReady(next);
      onReady(id, next);
      if (next) scheduleFit();
    }
    let replaying = true;
    let reading = false;
    let sizePending = false;
    let lastSize = "100x28";
    let cursor = 0;
    let timer = 0;
    let frame = 0;
    let queueBytes = 0;
    let sending = false;
    const queue: Array<{
      data: Uint8Array;
      resolve: (count: number) => void;
      reject: (error: unknown) => void;
    }> = [];
    const term = new Terminal({
      cols: 100,
      rows: 28,
      scrollback: 2000,
      fontSize: 14,
      fontFamily: 'Cascadia Mono, Consolas, "Microsoft YaHei UI", monospace',
      cursorStyle: "underline",
      cursorBlink: false,
      screenReaderMode: true,
      theme: colors(),
      logLevel: "off",
      linkHandler: { activate: (event) => event.preventDefault() },
    });
    const fit = new FitAddon();
    const search = new SearchAddon();
    term.loadAddon(fit);
    term.loadAddon(search);
    term.open(element);
    terminalRef.current = term;
    searchRef.current = search;
    const forcedColors = matchMedia("(forced-colors: active)");
    const updateColors = () => {
      term.options.theme = colors();
    };
    forcedColors.addEventListener("change", updateColors);
    const ignoreClipboard = term.parser.registerOscHandler(52, () => true);

    async function flush() {
      if (sending) return;
      sending = true;
      try {
        while (!disposed) {
          const item = queue.shift();
          if (!item) break;
          try {
            item.resolve(await agentWorkbenchApi.sendInput(id, item.data));
          } catch (error) {
            item.reject(error);
          } finally {
            queueBytes -= item.data.length;
          }
        }
      } finally {
        sending = false;
      }
    }

    function send(data: Uint8Array) {
      if (!accepting || latest.current.session.phase !== "running") {
        return Promise.reject("terminal_not_connected");
      }
      if (!data.length) return Promise.resolve(0);
      if (data.length > TERMINAL_INPUT_LIMIT)
        return Promise.reject("invalid_input");
      if (
        queueBytes + data.length > 2 * TERMINAL_INPUT_LIMIT ||
        queue.length === 32
      ) {
        return Promise.reject("terminal_busy");
      }
      return new Promise<number>((resolve, reject) => {
        queueBytes += data.length;
        queue.push({ data, resolve, reject });
        void flush();
      });
    }

    function sendWithNotice(data: Uint8Array) {
      void send(data).then(
        (count) => {
          if (disposed) return;
          setNotice(
            count === data.length
              ? ""
              : latest.current.message("partial_input", count, data.length),
          );
        },
        (error: unknown) => {
          if (!disposed) setNotice(latest.current.message(issueCode(error)));
        },
      );
    }

    function applyPaste(text: string, confirmed: boolean) {
      if (!text) return;
      if (text.includes("\n") && !term.modes.bracketedPasteMode && !confirmed) {
        setPaste(text);
        return;
      }
      sendWithNotice(framePaste(text, term.modes.bracketedPasteMode, false));
    }

    const capturePaste = (event: ClipboardEvent) => {
      event.preventDefault();
      event.stopImmediatePropagation();
      if (latest.current.session.phase === "running") {
        applyPaste(
          cleanPaste(event.clipboardData?.getData("text/plain") ?? ""),
          false,
        );
      }
    };
    element.addEventListener("paste", capturePaste, true);
    const suppressDrop = (event: DragEvent) => event.preventDefault();
    element.addEventListener("dragover", suppressDrop);
    element.addEventListener("drop", suppressDrop);
    const data = term.onData((text) => {
      // Don't emit terminal negotiation responses when replaying retained output.
      if (!replaying && accepting) sendWithNotice(encoder.encode(text));
    });
    const binary = term.onBinary((text) => {
      if (!replaying && accepting)
        sendWithNotice(Uint8Array.from(text, (c) => c.charCodeAt(0)));
    });

    async function resize() {
      if (
        disposed ||
        !latest.current.visible ||
        !element.clientWidth ||
        !element.clientHeight
      )
        return;
      const next = fit.proposeDimensions();
      if (!next) return;
      const cols = Math.max(20, Math.min(300, next.cols));
      const rows = Math.max(4, Math.min(120, next.rows));
      if (term.cols !== cols || term.rows !== rows) term.resize(cols, rows);
      const wanted = `${cols}x${rows}`;
      if (
        latest.current.session.phase !== "running" ||
        sizePending ||
        lastSize === wanted
      )
        return;
      sizePending = true;
      try {
        await agentWorkbenchApi.resize(id, cols, rows);
        lastSize = wanted;
        if (!disposed && (cols !== term.cols || rows !== term.rows))
          scheduleFit();
      } catch (error) {
        if (!disposed && latest.current.session.phase === "running") {
          setNotice(latest.current.message(issueCode(error)));
        }
      } finally {
        sizePending = false;
      }
    }

    function scheduleFit() {
      if (!frame)
        frame = requestAnimationFrame(() => {
          frame = 0;
          void resize();
        });
    }
    fitRef.current = scheduleFit;

    const observer = new ResizeObserver(scheduleFit);
    observer.observe(element);
    function copy() {
      const selected = term.getSelection();
      if (selected) {
        void navigator.clipboard.writeText(selected).catch(() => {
          if (!disposed) setNotice(latest.current.message("clipboard_failed"));
        });
      }
    }
    term.attachCustomKeyEventHandler((event) => {
      if (event.type !== "keydown" || !event.ctrlKey || event.altKey)
        return true;
      const k = event.key.toLowerCase();
      if (k === "f") {
        event.preventDefault();
        openSearch();
        return false;
      }
      if (k === "c" && (event.shiftKey || term.hasSelection())) {
        event.preventDefault();
        copy();
        return false;
      }
      if (k === "0" || k === "=" || k === "+" || k === "-") {
        event.preventDefault();
        const size = term.options.fontSize ?? 14;
        term.options.fontSize =
          k === "0"
            ? 14
            : Math.max(10, Math.min(24, size + (k === "-" ? -1 : 1)));
        scheduleFit();
        return false;
      }
      return true;
    });

    async function read() {
      if (disposed || reading) return;
      reading = true;
      const settled = sessionFinished(latest.current.session.phase);
      let again = 180;
      try {
        const result = await agentWorkbenchApi.readOutput(id, cursor);
        if (disposed) return;
        if (result.from > cursor) {
          term.reset();
          acceptInput(false);
          replaying = true;
          setTruncated(true);
          lastSize = "";
        }
        if (result.bytes.length) {
          await new Promise<void>((done) => term.write(result.bytes, done));
          if (disposed) return;
          cursor = result.end;
          again = 12;
        } else {
          acceptInput(latest.current.session.phase === "running");
          replaying = false;
        }
        if (!(settled && !result.bytes.length))
          timer = window.setTimeout(read, again);
      } catch (error) {
        if (!disposed) {
          acceptInput(false);
          setDisconnected(true);
          setNotice(latest.current.message(issueCode(error)));
        }
      } finally {
        reading = false;
      }
    }

    register(id, {
      focus: () => term.focus(),
      async sendText(text, enter) {
        const bytes = framePaste(text, term.modes.bracketedPasteMode, enter);
        return { accepted: await send(bytes), total: bytes.length };
      },
    });
    sendRef.current = send;
    setDisconnected(false);
    setTruncated(false);
    scheduleFit();
    void read();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      cancelAnimationFrame(frame);
      observer.disconnect();
      forcedColors.removeEventListener("change", updateColors);
      element.removeEventListener("paste", capturePaste, true);
      element.removeEventListener("dragover", suppressDrop);
      element.removeEventListener("drop", suppressDrop);
      fitRef.current = null;
      for (const item of queue.splice(0)) item.reject("terminal_not_connected");
      register(id, null);
      acceptInput(false);
      sendRef.current = null;
      terminalRef.current = null;
      searchRef.current = null;
      ignoreClipboard.dispose();
      data.dispose();
      binary.dispose();
      term.dispose();
    };
  }, [opened, id, register, onReady, generation]);

  function input(bytes: Uint8Array) {
    const request = sendRef.current;
    if (!request) {
      setNotice(message("terminal_not_connected"));
      return;
    }
    void request(bytes).then(
      (count) => {
        setNotice(
          count === bytes.length
            ? ""
            : message("partial_input", count, bytes.length),
        );
      },
      (error: unknown) => setNotice(message(issueCode(error))),
    );
  }
  function closeSearch() {
    searchRef.current?.clearDecorations();
    setSearchOpen(false);
    setSearchResult(null);
    terminalRef.current?.focus();
  }
  function find(previous = false) {
    if (!query) return;
    setSearchResult(
      previous
        ? (searchRef.current?.findPrevious(query) ?? false)
        : (searchRef.current?.findNext(query) ?? false),
    );
  }

  return (
    <article
      className="wb-terminal-pane"
      data-visible={visible}
      aria-hidden={!visible}
      aria-label={session.label}
      data-active={active}
      onFocus={onFocus}
    >
      <header className="wb-terminal-toolbar">
        <div className="wb-terminal-identity">
          <h3 title={session.label}>{session.label}</h3>
          <span data-phase={session.phase} className="wb-terminal-state">
            {key(`state.${session.phase}`)}
            {session.exitCode !== null && ` · ${session.exitCode}`}
          </span>
        </div>
        <div className="wb-terminal-actions">
          <button
            type="button"
            className="wb-terminal-button wb-terminal-icon"
            aria-expanded={searchOpen}
            aria-label={key("find")}
            title={key("find")}
            onClick={() => {
              if (searchOpen) return closeSearch();
              openSearch();
            }}
          >
            <Search aria-hidden="true" />
          </button>
          {onToggleExpand && (
            <button
              type="button"
              className="wb-terminal-button wb-terminal-icon"
              aria-label={expandLabel}
              title={expandLabel}
              onClick={() => {
                onToggleExpand();
                terminalRef.current?.focus();
              }}
            >
              {expanded ? (
                <Minimize2 aria-hidden="true" />
              ) : (
                <Maximize2 aria-hidden="true" />
              )}
            </button>
          )}
          <button
            type="button"
            className="wb-terminal-button wb-terminal-interrupt"
            title={interruptLabel}
            disabled={session.phase !== "running" || !ready}
            onClick={() => {
              input(isPi ? escape : ctrlC);
              terminalRef.current?.focus();
            }}
          >
            <Square aria-hidden="true" />
            {interruptLabel}
          </button>
          <button
            type="button"
            className="wb-terminal-button wb-terminal-icon wb-terminal-end"
            title={endLabel}
            aria-label={endLabel}
            disabled={session.phase === "stopping"}
            onClick={finished ? onRemove : onStop}
          >
            <X aria-hidden="true" />
          </button>
        </div>
        <div className="wb-terminal-path" title={session.cwd ?? session.source}>
          <span className="wb-terminal-mode">
            {key(session.mode === "isolated" ? "isolatedBadge" : "sharedBadge")}
          </span>
          <span>{session.cwd ?? session.source}</span>
          {session.branch && (
            <code
              title={`${session.branch}${session.baseline ? ` · ${session.baseline}` : ""}`}
            >
              {session.branch}
            </code>
          )}
        </div>
      </header>
      {searchOpen && (
        <form
          className="wb-terminal-search"
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              closeSearch();
            } else if (event.key === "Enter" && event.shiftKey) {
              event.preventDefault();
              find(true);
            }
          }}
          onSubmit={(event) => {
            event.preventDefault();
            find();
          }}
        >
          <input
            ref={searchBox}
            aria-label={key("findInput")}
            placeholder={key("findInput")}
            value={query}
            maxLength={256}
            onChange={(event) => {
              setQuery(event.target.value);
              setSearchResult(null);
            }}
          />
          <button
            type="button"
            className="wb-terminal-button wb-terminal-icon"
            aria-label={key("previousMatch")}
            title={key("previousMatch")}
            disabled={!query}
            onClick={() => find(true)}
          >
            <ChevronUp aria-hidden="true" />
          </button>
          <button
            type="submit"
            className="wb-terminal-button wb-terminal-icon"
            aria-label={key("nextMatch")}
            title={key("nextMatch")}
            disabled={!query}
          >
            <ChevronDown aria-hidden="true" />
          </button>
          <button
            type="button"
            className="wb-terminal-button wb-terminal-icon"
            onClick={closeSearch}
            aria-label={t("common.close")}
            title={t("common.close")}
          >
            <X aria-hidden="true" />
          </button>
          {searchResult === false && (
            <span role="status">{key("noMatch")}</span>
          )}
        </form>
      )}
      {paste !== null && (
        <div
          className="wb-terminal-notice"
          role="group"
          aria-label={key("pasteConfirm")}
        >
          <p>{key("pasteConfirm")}</p>
          <pre>{paste}</pre>
          <button
            type="button"
            className="wb-terminal-button"
            onClick={() => {
              setPaste(null);
              terminalRef.current?.focus();
            }}
          >
            {t("common.cancel")}
          </button>
          <button
            type="button"
            className="wb-terminal-button"
            onClick={() => {
              input(
                framePaste(
                  paste,
                  terminalRef.current?.modes.bracketedPasteMode ?? false,
                  false,
                ),
              );
              setPaste(null);
              terminalRef.current?.focus();
            }}
          >
            {key("paste")}
          </button>
        </div>
      )}
      <div ref={container} className="wb-terminal-screen" />
      {(notice || session.error || truncated || disconnected) && (
        <div className="wb-terminal-notice" role="status">
          {session.error && <span>{message(session.error)}</span>}
          {notice && <span>{notice}</span>}
          {truncated && <span>{key("outputTruncated")}</span>}
          {disconnected && (
            <button
              type="button"
              className="wb-terminal-button"
              onClick={() => {
                setNotice("");
                setGeneration((n) => n + 1);
              }}
            >
              {key("reconnect")}
            </button>
          )}
        </div>
      )}
    </article>
  );
}
