from pathlib import Path
import json, os, subprocess, sys, time, urllib.request
from playwright.sync_api import sync_playwright, expect
import win32con, win32gui, win32process

ROOT = Path(r'D:/Users/clasho/.worktrees/clasho-public/validation/spec-completion-20261208/reader-install-20261208')
EXE = Path(r'D:\cargo-target\debug\clasho.exe')
PORT = 44201
RUNS = int(sys.argv[1]) if len(sys.argv) > 1 else 3
OUT = ROOT / 'notice-results.json'

INSTALL = """async () => {
  window.__readerNotices = [];
  const handler = window.__TAURI_INTERNALS__.transformCallback((event) => {
    window.__readerNotices.push({ at: Math.round(performance.now()), payload: event.payload });
  });
  await window.__TAURI_INTERNALS__.invoke('plugin:event|listen', {
    event: 'reader-mount-state',
    target: { kind: 'Webview', label: 'main' },
    handler,
  });
  return typeof window.__TAURI_INTERNALS__.transformCallback;
}"""

results = []
for run in range(RUNS):
    home = ROOT / 'notice-home'
    (home / '.clasho').mkdir(parents=True, exist_ok=True)
    (home / '.clasho' / 'settings.json').write_text(json.dumps({
        'firstRunNoticeConfirmed': True, 'firstUsageNoticeConfirmed': True,
        'minimizeToTrayOnClose': False, 'showInTray': False,
        'sessionAutoSyncEnabled': False, 'autoUpdateEnabled': False,
        'language': 'zh', 'enableLocalProxy': False, 'enableStackMode': False,
    }), encoding='utf-8')
    env = os.environ.copy()
    env['CC_SWITCH_TEST_HOME'] = str(home)
    env['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = f'--remote-debugging-port={PORT}'
    env['WEBVIEW2_USER_DATA_FOLDER'] = str(ROOT / 'notice-webview')
    log = open(ROOT / f'notice-process-{run}.log', 'wb')
    p = subprocess.Popen([str(EXE)], env=env, stdout=log, stderr=log,
                         creationflags=subprocess.CREATE_NO_WINDOW)
    run_result = {'run': run}
    try:
        for _ in range(80):
            if p.poll() is not None:
                raise RuntimeError(f'exited {p.returncode}')
            try:
                json.load(urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json/version', timeout=1))
                break
            except Exception:
                time.sleep(.3)
        time.sleep(3)
        with sync_playwright() as pw:
            b = pw.chromium.connect_over_cdp(f'http://127.0.0.1:{PORT}')
            pages = [pg for c in b.contexts for pg in c.pages]
            host = [pg for pg in pages if 'tauri.localhost' in pg.url][0]
            host.wait_for_load_state('networkidle')
            run_result['internals'] = host.evaluate(INSTALL)
            host.locator('[data-workbench-section="documents"]').click(force=True)
            reader = None
            for _ in range(120):
                pages = [pg for c in b.contexts for pg in c.pages]
                rr = [pg for pg in pages if pg.url.startswith('https://clasho-reader.localhost')]
                if rr:
                    reader = rr[-1]
                    break
                targets = json.load(urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json/list', timeout=2))
                if any(t.get('url', '').startswith('https://clasho-reader.localhost') for t in targets):
                    b = pw.chromium.connect_over_cdp(f'http://127.0.0.1:{PORT}')
                    pages = [pg for c in b.contexts for pg in c.pages]
                    rr = [pg for pg in pages if pg.url.startswith('https://clasho-reader.localhost')]
                    if rr:
                        reader = rr[-1]
                        break
                time.sleep(.25)
            if reader is None:
                raise RuntimeError('reader missing')
            expect(reader.locator('#open')).to_be_visible(timeout=20000)
            found = []
            def cb(h, _):
                if win32process.GetWindowThreadProcessId(h)[1] == p.pid and win32gui.GetWindowText(h) == 'Convia':
                    found.append(h)
            win32gui.EnumWindows(cb, None)
            hwnd = found[0]
            run_result['rect0'] = win32gui.GetWindowRect(hwnd)
            run_result['noticesBefore'] = host.evaluate('window.__readerNotices.slice()')
            win32gui.ShowWindow(hwnd, win32con.SW_RESTORE)
            time.sleep(.6)
            win32gui.MoveWindow(hwnd, 760, 0, 1140, 1100, True)
            time.sleep(3)
            run_result['rect1'] = win32gui.GetWindowRect(hwnd)
            run_result['noticesAfter'] = host.evaluate('window.__readerNotices.slice()')
            run_result['targets'] = [t.get('url') for t in json.load(
                urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json/list'))]
            run_result['regionText'] = host.locator('.wb-reader-region').inner_text()[:200]
            try:
                run_result['openVisible'] = reader.locator('#open').is_visible(timeout=2000)
            except Exception as e:
                run_result['openVisible'] = f'error {type(e).__name__}'
            b.close()
    except Exception as e:
        run_result['error'] = f'{type(e).__name__}: {e}'
    finally:
        p.terminate()
        p.wait()
        log.close()
    results.append(run_result)
    OUT.write_text(json.dumps(results, ensure_ascii=False, indent=2), encoding='utf-8')
    print(json.dumps(run_result, ensure_ascii=False, indent=2), flush=True)

print(json.dumps({'runs': len(results), 'out': str(OUT)}), flush=True)
