"""Installed-candidate native checks: launch, picker, F6, close, network observation."""
from pathlib import Path
import json
import os
import ctypes
import subprocess
import threading
import time
import urllib.request

import psutil
import win32con
import win32gui
import win32process
from playwright.sync_api import sync_playwright, expect
from pywinauto import Application
from pywinauto.keyboard import send_keys

ROOT = Path(__file__).parent.resolve()
FIX = Path(r"D:\Users\clasho\evidence\desktop-reader\product\READING-UX\20261208\fixtures")
EXE = Path(r"C:\Users\zhugu\AppData\Local\Programs\Convia\clasho.exe")
HOME = ROOT / "installed-home"
WEBVIEW = ROOT / "webview-profile"
RESULTS = []
NETWORK = []

for directory in (HOME / ".clasho", WEBVIEW):
    directory.mkdir(parents=True, exist_ok=True)
(HOME / ".clasho" / "settings.json").write_text(json.dumps({
    "firstRunNoticeConfirmed": True,
    "firstUsageNoticeConfirmed": True,
    "minimizeToTrayOnClose": False,
    "showInTray": False,
    "sessionAutoSyncEnabled": False,
    "autoUpdateEnabled": False,
    "language": "zh",
    "enableLocalProxy": False,
    "enableStackMode": False,
}), encoding="utf-8")


def record(case, action):
    start = time.monotonic()
    try:
        observed = action()
        RESULTS.append({"caseId": case, "result": "pass", "observed": observed,
                        "seconds": round(time.monotonic() - start, 2)})
        print(case, "PASS", flush=True)
    except Exception as error:
        RESULTS.append({"caseId": case, "result": "fail", "observed": str(error)[:1400],
                        "seconds": round(time.monotonic() - start, 2)})
        print(case, "FAIL", str(error)[:300], flush=True)


def pids_for(root):
    try:
        return {root} | {child.pid for child in psutil.Process(root).children(recursive=True)}
    except psutil.Error:
        return {root}


def connections(root):
    pids = pids_for(root)
    found = []
    for item in psutil.net_connections(kind="tcp"):
        if item.pid in pids and item.raddr:
            found.append({
                "pid": item.pid,
                "local": f"{item.laddr.ip}:{item.laddr.port}",
                "remote": f"{item.raddr.ip}:{item.raddr.port}",
                "status": item.status,
            })
    return found


env = os.environ.copy()
env["CC_SWITCH_TEST_HOME"] = str(HOME)
env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = "--remote-debugging-port=44189"
env["WEBVIEW2_USER_DATA_FOLDER"] = str(WEBVIEW)
log = (ROOT / "installed-process.log").open("wb")
process = subprocess.Popen(
    [str(EXE)], env=env, cwd=ROOT, stdout=log, stderr=log,
    creationflags=subprocess.CREATE_NO_WINDOW,
)
(ROOT / "installed-process.json").write_text(
    json.dumps({"pid": process.pid, "exe": str(EXE)}), encoding="utf-8")
print("Launched installed candidate", process.pid, flush=True)

stop = threading.Event()


def monitor():
    seen = set()
    while not stop.is_set():
        for item in connections(process.pid):
            key = (item["pid"], item["remote"], item["status"])
            if key not in seen:
                seen.add(key)
                NETWORK.append(item)
        time.sleep(0.25)


threading.Thread(target=monitor, daemon=True).start()

try:
    endpoint = "http://127.0.0.1:44189"
    for _ in range(80):
        if process.poll() is not None:
            raise RuntimeError(f"Installed app exited {process.returncode}")
        try:
            version = json.load(urllib.request.urlopen(endpoint + "/json/version", timeout=1))
            break
        except Exception:
            time.sleep(0.4)
    else:
        raise RuntimeError("Installed debug endpoint unavailable")
    print("VERSION", json.dumps(version), flush=True)

    with sync_playwright() as p:
        browser = p.chromium.connect_over_cdp(endpoint)
        pages = []
        for _ in range(60):
            pages = [page for context in browser.contexts for page in context.pages]
            hosts = [page for page in pages if "tauri.localhost" in page.url]
            if hosts:
                break
            time.sleep(0.3)
        host = hosts[0]
        host.locator('[data-workbench-section="documents"]').click()
        reader = None
        for _ in range(80):
            pages = [page for context in browser.contexts for page in context.pages]
            readers = [page for page in pages if page.url.startswith("https://clasho-reader.localhost")]
            if readers:
                reader = readers[-1]
                break
            targets = json.load(urllib.request.urlopen(endpoint + "/json/list", timeout=2))
            if any(target.get("url", "").startswith("https://clasho-reader.localhost")
                   for target in targets):
                browser = p.chromium.connect_over_cdp(endpoint)
            time.sleep(0.25)
        if reader is None:
            print("ENDPOINT TARGETS", urllib.request.urlopen(endpoint + "/json/list").read().decode(), flush=True)
            print("HOST BODY", host.locator("body").inner_text()[:1200], flush=True)
            raise RuntimeError("Installed reader target unavailable")
        expect(reader.locator("#open")).to_be_visible(timeout=20000)
        time.sleep(1.5)
        print("READER", reader.url, flush=True)

        def main_window():
            found = []

            def remember(hwnd, _):
                if (win32process.GetWindowThreadProcessId(hwnd)[1] == process.pid
                        and win32gui.IsWindowVisible(hwnd)
                        and win32gui.GetWindowText(hwnd) == "Convia"):
                    found.append(hwnd)

            win32gui.EnumWindows(remember, None)
            if not found:
                raise RuntimeError("Installed main window not found")
            return found[0]

        hwnd = main_window()

        class GuiThreadInfo(ctypes.Structure):
            _fields_ = [
                ("cbSize", ctypes.c_uint), ("flags", ctypes.c_uint),
                ("hwndActive", ctypes.c_void_p), ("hwndFocus", ctypes.c_void_p),
                ("hwndCapture", ctypes.c_void_p), ("hwndMenuOwner", ctypes.c_void_p),
                ("hwndMoveSize", ctypes.c_void_p), ("hwndCaret", ctypes.c_void_p),
                ("rcCaret", ctypes.c_long * 4),
            ]

        def focused_window():
            thread = win32process.GetWindowThreadProcessId(hwnd)[0]
            info = GuiThreadInfo()
            info.cbSize = ctypes.sizeof(GuiThreadInfo)
            ctypes.windll.user32.GetGUIThreadInfo(thread, ctypes.byref(info))
            return info.hwndFocus

        def focus_area():
            focus = focused_window()
            rect = win32gui.GetWindowRect(focus)
            box = host.locator(".wb-reader-region").bounding_box()
            dpr = host.evaluate("devicePixelRatio")
            origin = win32gui.ClientToScreen(hwnd, (0, 0))
            reader_rect = (
                origin[0] + round(box["x"] * dpr), origin[1] + round(box["y"] * dpr),
                origin[0] + round((box["x"] + box["width"]) * dpr),
                origin[1] + round((box["y"] + box["height"]) * dpr),
            )
            client = win32gui.GetClientRect(hwnd)
            client_rect = (origin[0], origin[1], origin[0] + client[2], origin[1] + client[3])
            if all(abs(rect[i] - reader_rect[i]) < 3 for i in range(4)):
                area = "reader"
            elif all(abs(rect[i] - client_rect[i]) < 3 for i in range(4)):
                area = "host"
            else:
                area = "other"
            return {
                "area": area,
                "focusRect": rect,
                "readerRect": reader_rect,
                "class": win32gui.GetClassName(focus),
                "title": win32gui.GetWindowText(focus),
                "foreground": win32gui.GetForegroundWindow() == hwnd,
                "hostActive": host.evaluate(
                    "document.activeElement?.getAttribute('data-workbench-section') || "
                    "document.activeElement?.tagName"),
                "readerActive": reader.evaluate(
                    "document.activeElement?.id || document.activeElement?.tagName"),
            }

        win32gui.ShowWindow(hwnd, win32con.SW_RESTORE)
        win32gui.SetForegroundWindow(hwnd)
        time.sleep(0.5)
        initial = focus_area()
        assert initial["area"] == "reader", initial

        def reader_to_host():
            send_keys("{F6}")
            time.sleep(1.2)
            observed = focus_area()
            assert observed["area"] == "host" and observed["foreground"], observed
            assert observed["hostActive"] == "documents", observed
            return {"from": initial, "to": observed}
        record("f6-reader-to-host", reader_to_host)

        def host_to_reader():
            send_keys("{F6}")
            time.sleep(1.2)
            observed = focus_area()
            assert observed["area"] == "reader" and observed["foreground"], observed
            return observed
        record("f6-host-to-reader", host_to_reader)

        def open_file(name):
            reader.locator("#open").click()
            native = Application(backend="win32").connect(process=process.pid)
            dialog = native.window(class_name="#32770")
            dialog.wait("exists visible", timeout=15)
            dialog.child_window(control_id=1148, class_name="Edit").set_edit_text(str(FIX / name))
            dialog.child_window(control_id=1).click()
            dialog.wait_not("visible", timeout=15)
            expect(reader.get_by_role("tab", name=name, exact=True)).to_have_attribute(
                "aria-selected", "true")

        metrics = {}

        def open_and_read():
            open_file("reading.pdf")
            expect(reader.locator("#page-count")).to_contain_text("18", timeout=30000)
            reader.locator(".viewport:not([hidden]) canvas").first.wait_for(timeout=30000)
            reader.screenshot(path=str(ROOT / "installed-reading.png"))
            host.screenshot(path=str(ROOT / "installed-workbench.png"))
            observed = {
                "pageCount": reader.locator("#page-count").inner_text(),
                "dpr": reader.evaluate("devicePixelRatio"),
                "size": reader.evaluate("({width:innerWidth,height:innerHeight})"),
            }
            metrics["dpi"] = {"host": host.evaluate("devicePixelRatio"),
                              "reader": observed["dpr"]}
            metrics["readerSize"] = observed["size"]
            return observed
        record("installed-open-reading-pdf", open_and_read)

        def chinese_search():
            reader.locator("#query").fill("本地阅读测试")
            reader.locator("#search").evaluate("(form) => form.requestSubmit()")
            expect(reader.locator("#matches")).to_contain_text("/ 2")
            reader.locator("#clear-search").click()
            return "Two Chinese matches using embedded CMap."
        record("installed-chinese-search", chinese_search)

        def close_and_release():
            before = psutil.Process(process.pid).num_handles()
            reader.get_by_role("button", name="关闭 reading.pdf", exact=True).click()
            expect(reader.get_by_role("tab")).to_have_count(0)
            document = FIX / "reading.pdf"
            replacement = FIX / "reading.renamed"
            document.rename(replacement)
            replacement.rename(document)
            after = psutil.Process(process.pid).num_handles()
            return {"handlesBefore": before, "handlesAfter": after,
                    "renameSucceeded": True}
        record("installed-close-releases-handle", close_and_release)

        def leave_documents():
            host.locator('[data-workbench-section="settings"]').click()
            expect(host.locator(".wb-reader-region")).to_have_count(0)
            document = FIX / "reading.pdf"
            replacement = FIX / "reading.renamed"
            document.rename(replacement)
            replacement.rename(document)
            return "Leaving documents released the child surface and file handle."
        record("installed-leave-releases", leave_documents)

        (ROOT / "installed-native-results.json").write_text(json.dumps({
            "candidate": str(EXE),
            "version": version,
            "cases": RESULTS,
            "network": NETWORK,
            "externalNetwork": [item for item in NETWORK if not item["remote"].startswith(("127.", "[::1]"))],
            "note": "Synthetic local PDFs; no user documents. Network list is observed TCP, not a firewall-isolated run.",
            "dpi": metrics.get("dpi"),
        }, ensure_ascii=False, indent=2), encoding="utf-8")
        print("RESULTS", json.dumps(RESULTS, ensure_ascii=False), flush=True)
        print("NETWORK", json.dumps(NETWORK, ensure_ascii=False), flush=True)
        browser.close()
finally:
    stop.set()
    if process.poll() is None:
        def close(hwnd, _):
            if (win32process.GetWindowThreadProcessId(hwnd)[1] == process.pid
                    and win32gui.GetWindowText(hwnd) == "Convia"):
                win32gui.PostMessage(hwnd, win32con.WM_CLOSE, 0, 0)

        win32gui.EnumWindows(close, None)
        try:
            process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            process.terminate()
            process.wait(timeout=5)
    log.close()
    print("Test candidate exited", process.returncode, flush=True)
