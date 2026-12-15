"""Isolated Windows Tauri + Pi terminal smoke. See README for prerequisites."""

import argparse
import ctypes
import hashlib
import json
import os
import platform
import shutil
import socket
import threading
import time
from contextlib import contextmanager, suppress
from functools import partial
from http.server import BaseHTTPRequestHandler, SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

MODEL = "fixture/chat-v2"
ALIAS = "clasho-chat"
OUTCOMES = ["client_cancelled", "upstream_error", "completed"]


def check_requests(rows, calls, closed):
    """Require one independent gateway history per upstream request, in order."""
    if calls != [MODEL] * 3 or closed != [1]:
        raise ValueError("unexpected upstream count, mapping or disconnect")
    histories = {}
    for row in rows:
        request = row.get("requestId")
        if not request or row.get("attemptCount") != 1:
            raise ValueError("missing request identity or unexpected retry")
        histories.setdefault(request, []).append((row.get("phase"), row.get("outcome")))
    if len(histories) != len(OUTCOMES):
        raise ValueError("unexpected number of gateway requests")
    for events, terminal in zip(histories.values(), OUTCOMES):
        expected = [("intent", "forwarding")]
        if terminal != "upstream_error":
            expected.append(("result", "forwarded"))
        expected.append(("result", terminal))
        if events != expected:
            raise ValueError("unexpected gateway history for " + terminal)
    return [events[-1][1] for events in histories.values()]


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def wait_for(predicate, label, timeout=10):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = predicate()
        if result:
            return result
        time.sleep(0.1)
    raise TimeoutError(label)


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        model = request.get("model")
        with self.server.lock:
            self.server.calls.append(model)
            number = len(self.server.calls)
        if self.path != "/v1/chat/completions" or model != MODEL:
            self.send_error(400)
            return
        if number == 2:
            self.send_error(500)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def emit(delta, finish=None):
            event = dict(id=f"test-{number}", object="chat.completion.chunk", created=1,
                         model=model, choices=[dict(index=0, delta=delta, finish_reason=finish)])
            self.wfile.write(("data: " + json.dumps(event) + "\n\n").encode())
            self.wfile.flush()

        try:
            emit(dict(role="assistant", content="FIRST_PART" if number == 1 else "RECOVERED_OK"))
            if number == 1:
                for _ in range(60):
                    time.sleep(0.2)
                    self.wfile.write(b": waiting\n\n")
                    self.wfile.flush()
            emit({}, "stop")
            self.wfile.write(b"data: [DONE]\n\n")
        except (ConnectionAbortedError, ConnectionResetError, BrokenPipeError):
            self.server.closed.append(number)


class Renderer(SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


@contextmanager
def serve(port, handler):
    with ThreadingHTTPServer(("127.0.0.1", port), handler) as server:
        server.calls, server.closed, server.lock = [], [], threading.Lock()
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join()


def prepare(root, upstream, runtime, port, software):
    home = root / "home"
    agent = root / "source"
    gateway = home / ".clasho/agent-gateway"
    for directory in (agent, gateway, root / "project", root / "tmp",
                      home / "AppData/Local", home / "AppData/Roaming"):
        directory.mkdir(parents=True, exist_ok=True)

    url = f"http://127.0.0.1:{upstream.server_port}/v1"
    model = dict(id="original-chat", name="Synthetic", contextWindow=8192, maxTokens=64)
    provider = dict(baseUrl=url, api="openai-completions", apiKey="fixture", models=[model])
    original = {
        agent / "models.json": dict(providers=dict(original=provider)),
        agent / "settings.json": dict(defaultProvider="original", defaultModel=model["id"],
                                      retry=dict(enabled=False)),
    }
    for path, value in original.items():
        path.write_bytes(json.dumps(value).encode())
    mapping = dict(profileId="default", alias=ALIAS, model=MODEL)
    (gateway / "upstream.json").write_bytes(json.dumps(
        dict(schemaVersion=1, upstreamBaseUrl=url, modelMappings=[mapping])).encode())

    keep = {"SYSTEMROOT", "WINDIR", "COMSPEC", "PATHEXT", "PROGRAMFILES", "PROGRAMFILES(X86)",
            "PROGRAMDATA", "SYSTEMDRIVE", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE"}
    env = {k: v for k, v in os.environ.items() if k.upper() in keep}
    windows = Path(os.environ["SystemRoot"])
    node = shutil.which("node.exe")
    if not node:
        raise FileNotFoundError("node.exe")
    args = f"--remote-debugging-port={port} --disable-background-networking"
    if software:
        args += " --disable-gpu --single-process"
    env.update(
        PATH=os.pathsep.join(map(str, (runtime / "bin", Path(node).parent, windows / "System32", windows))),
        CC_SWITCH_TEST_HOME=home, HOME=home, USERPROFILE=home, TEMP=root / "tmp", TMP=root / "tmp",
        APPDATA=home / "AppData/Roaming", LOCALAPPDATA=home / "AppData/Local",
        PI_CODING_AGENT_DIR=agent, PI_SKIP_VERSION_CHECK="1", PI_OFFLINE="1",
        XDG_CONFIG_HOME=home / ".config", XDG_CACHE_HOME=home / ".cache",
        XDG_DATA_HOME=home / ".local/share", WEBVIEW2_USER_DATA_FOLDER=root / "webview",
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=args,
    )
    return {k: str(v) for k, v in env.items()}, {p: digest(p) for p in original}, gateway


def select_project(pid, project):
    """Interact only with the Chinese folder picker owned by this app."""
    import win32con as wc
    import win32gui as gui
    import win32process

    def find_window(title, owner=None):
        matches = []

        def collect(hwnd, _):
            if (win32process.GetWindowThreadProcessId(hwnd)[1] == pid
                    and gui.IsWindowVisible(hwnd) and gui.GetClassName(hwnd) == "#32770"
                    and gui.GetWindowText(hwnd) == title
                    and (owner is None or gui.GetWindow(hwnd, wc.GW_OWNER) == owner)):
                matches.append(hwnd)

        gui.EnumWindows(collect, None)
        return matches[0] if matches else None

    dialog = wait_for(lambda: find_window("选择文件夹"), "folder picker")

    def folder_edit():
        # A previous shell location may not exist in the isolated home.
        warning = find_window("位置不可用", dialog)
        if warning:
            gui.PostMessage(warning, wc.WM_CLOSE, 0, 0)
            return None
        if not gui.IsWindowEnabled(dialog):
            return None
        matches = []

        def collect(hwnd, _):
            if (gui.GetClassName(hwnd) == "Edit" and gui.GetDlgCtrlID(hwnd) in (1001, 1152)
                    and gui.IsWindowVisible(hwnd) and gui.IsWindowEnabled(hwnd)):
                matches.append(hwnd)

        gui.EnumChildWindows(dialog, collect, None)
        return matches[0] if matches else None

    edit = wait_for(folder_edit, "folder editor")
    accept = gui.GetDlgItem(dialog, wc.IDOK)
    gui.SendMessage(dialog, wc.WM_NEXTDLGCTL, edit, 1)
    gui.SendMessage(edit, wc.WM_SETTEXT, 0, str(project))
    value = ctypes.create_unicode_buffer(1024)
    ctypes.windll.user32.SendMessageW(edit, wc.WM_GETTEXT, len(value), value)
    if value.value.casefold() != str(project).casefold():
        raise RuntimeError("folder input mismatch")
    # The first confirmation can navigate instead of returning a selection.
    gui.PostMessage(dialog, wc.WM_COMMAND, wc.IDOK, accept)
    time.sleep(0.8)
    if find_window("选择文件夹") == dialog and gui.IsWindowEnabled(dialog):
        gui.PostMessage(dialog, wc.WM_COMMAND, wc.IDOK, accept)
    wait_for(lambda: not find_window("选择文件夹"), "folder selection")


def children_named(app, name):
    import psutil

    for child in app.children(recursive=True):
        with suppress(psutil.NoSuchProcess):
            if child.name().lower() == name:
                yield child


def exercise(page, app, project, upstream):
    page.set_default_timeout(9000)

    def click(label):
        page.get_by_role("button", name=label, exact=True).first.click()

    def shown(text):
        page.get_by_text(text, exact=False).first.wait_for(state="visible")

    def focused():
        page.wait_for_function("""() => document.activeElement?.matches(
            '.wb-terminal-pane[data-active=true] .xterm-helper-textarea')""")

    def prompt(text):
        focused()
        page.keyboard.type(text, delay=30)
        page.keyboard.press("Enter")

    def nodes():
        return set(children_named(app, "node.exe"))

    def dimensions():
        page.wait_for_function("""() => {
          const rows = document.querySelector('.wb-terminal-screen .xterm-rows');
          if (!rows?.childElementCount) return false;
          const box = rows.closest('.wb-terminal-screen').getBoundingClientRect();
          const r = rows.getBoundingClientRect();
          return r.width > 0 && r.height > 0 && r.bottom <= box.bottom + 0.5 &&
            r.right <= box.right + 0.5 && r.bottom <= innerHeight + 0.5;
        }""")
        return page.locator(".xterm-rows").first.evaluate("el => el.childElementCount")

    page.locator(".wb-takeover-input").first.wait_for(state="attached")
    if page.get_by_text("暂时跳过", exact=True).is_visible():
        click("暂时跳过")
    page.locator('.wb-takeover-input[type="text"]').fill(ALIAS)
    click("预览")
    click("应用")
    shown("clasho / " + ALIAS)
    click("新建会话")
    page.locator('select:has(option[value="pi"])').select_option("pi")
    page.locator('input[name="wb-session-mode"]').last.check()
    page.locator("button.wb-session-picker").first.click()
    select_project(app.pid, project)
    page.wait_for_function("""path => document.querySelector(
        'button.wb-session-picker')?.title?.toLowerCase() === path""", arg=str(project).lower())
    click("启动会话")
    focused()
    shown("1.10.0")
    processes = wait_for(nodes, "Pi process")
    normal = dimensions()
    click("放大终端")
    focused()
    page.wait_for_function("n => document.querySelector('.xterm-rows').childElementCount > n",
                           arg=normal)
    expanded = dimensions()
    click("还原终端")
    focused()
    page.wait_for_function("n => document.querySelector('.xterm-rows').childElementCount === n",
                           arg=normal)
    dimensions()
    page.keyboard.press("Control+f")
    search = page.get_by_role("textbox", name="搜索终端输出")
    search.wait_for()
    page.wait_for_function("() => document.activeElement?.matches('.wb-terminal-search input')")
    page.keyboard.type("1.10.0")
    page.keyboard.press("Enter")
    page.keyboard.press("Escape")
    search.wait_for(state="hidden")
    focused()
    prompt("Please wait.")
    shown("FIRST_PART")
    click("取消请求（Esc）")
    shown("Operation aborted")
    wait_for(lambda: upstream.closed, "stream disconnect", 5)
    prompt("Fail now.")
    shown("upstream_rejected")
    prompt("Continue now.")
    shown("RECOVERED_OK")
    focused()
    if processes != nodes():
        raise RuntimeError("Pi process changed")
    click("恢复")
    shown("已恢复")
    click("结束会话")
    dialog = page.get_by_role("dialog", name="结束会话", exact=True)
    dialog.get_by_role("button", name="结束会话", exact=True).click()
    dialog.wait_for(state="hidden")
    page.locator('.wb-terminal-state[data-phase="exited"]').wait_for()
    wait_for(lambda: not any(p.is_running() for p in processes) and not nodes(), "Pi exit")
    click("关闭窗格")
    page.locator(".wb-session-empty").wait_for()
    return dict(normalRows=normal, expandedRows=expanded, sameProcess=True, sessionEnded=True,
                scale=page.evaluate("devicePixelRatio"))


def run(args):
    import psutil
    from playwright.sync_api import sync_playwright

    root = args.output.resolve()
    runtime, dist, exe = args.runtime.resolve(), args.dist.resolve(), args.exe.resolve()
    version = (runtime / "install/current-version").read_text().strip()
    if version != "1.10.0":
        raise ValueError("expected isolated Pi 1.10.0 runtime")
    identity = dict(windows=platform.version(), arch=platform.machine(), pi=version,
                    exe=digest(exe), launcher=digest(runtime / "bin/pi-launcher.js"),
                    index=digest(dist / "index.html"), software=args.software)
    root.mkdir()
    with socket.socket() as check:
        check.bind(("127.0.0.1", 43921))
    with socket.socket() as temporary:
        temporary.bind(("127.0.0.1", 0))
        port = temporary.getsockname()[1]

    with serve(3000, partial(Renderer, directory=str(dist))), serve(0, Fixture) as upstream:
        env, original, gateway = prepare(root, upstream, runtime, port, args.software)
        project = root / "project"
        with sync_playwright() as pw, (root / "desktop.log").open("wb") as log:
            app = psutil.Popen([str(exe)], cwd=project, env=env, stdout=log, stderr=log)
            try:
                def listening():
                    if not app.is_running():
                        raise RuntimeError("test app exited")
                    for proc in children_named(app, "msedgewebview2.exe"):
                        with suppress(psutil.NoSuchProcess):
                            if any(c.laddr.port == port and c.status == "LISTEN"
                                   for c in proc.net_connections("tcp")):
                                return True
                    return False

                wait_for(listening, "WebView2 listener", 20)
                browser = pw.chromium.connect_over_cdp(f"http://127.0.0.1:{port}", timeout=15000)
                context = browser.contexts[0]
                page = context.pages[0] if context.pages else context.wait_for_event("page", timeout=10000)
                page.wait_for_url("http://localhost:3000/", timeout=15000)
                identity["webview"] = browser.version
                facts = exercise(page, app, project, upstream)
            finally:
                if app.is_running():
                    children = app.children(recursive=True)
                    for child in reversed(children):
                        try:
                            child.terminate()
                        except psutil.NoSuchProcess:
                            pass
                    app.terminate()
                app.wait(timeout=10)
        if any(digest(path) != expected for path, expected in original.items()):
            raise ValueError("source files were modified")
        rows = [json.loads(line) for path in sorted((gateway / "evidence").glob("*.jsonl"))
                for line in path.read_text(encoding="utf-8").splitlines() if line]
        outcomes = check_requests(rows, upstream.calls, upstream.closed)
        summary = dict(gateId="PI-PREVIEW", caseId="TERM-DESKTOP", candidate=identity,
                       observed=facts, outcomes=outcomes, upstreamCount=len(upstream.calls),
                       disconnects=upstream.closed, sourceUnchanged=True, result="pass")
        result = json.dumps(summary, indent=2)
        (root / "summary.json").write_text(result + "\n", encoding="utf-8")
        print(result)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True, help="Tauri debug executable")
    parser.add_argument("--dist", type=Path, required=True, help="Vite output directory")
    parser.add_argument("--runtime", type=Path, required=True, help="Isolated Pi runtime copy")
    parser.add_argument("--output", type=Path, required=True, help="New private run directory")
    parser.add_argument("--software", action="store_true", help="Test-only WebView2 single process")
    run(parser.parse_args())
