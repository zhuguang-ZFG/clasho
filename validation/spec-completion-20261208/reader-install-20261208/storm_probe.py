from pathlib import Path
import json, os, subprocess, sys, time, urllib.request
from playwright.sync_api import sync_playwright, expect
import win32con, win32gui, win32process

ROOT = Path(r'D:/Users/clasho/.worktrees/clasho-public/validation/spec-completion-20261208/reader-install-20261208')
EXE = Path(os.environ.get('CLASHO_EXE', r'D:\cargo-target\debug\clasho.exe'))
PORT = int(os.environ.get('CLASHO_PORT', '44203'))
RUNS = int(sys.argv[1]) if len(sys.argv) > 1 else 3
OUT = ROOT / os.environ.get('CLASHO_STORM_OUT', 'storm-results.json')
HOME_DIR = ROOT / os.environ.get('CLASHO_STORM_HOME', 'storm-home')
WEBVIEW = ROOT / os.environ.get('CLASHO_STORM_WEBVIEW', 'storm-webview')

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
  return true;
}"""

SIZES = [(760, 0, 1140, 1100), (100, 60, 1280, 900), (500, 120, 1000, 760),
         (760, 0, 1140, 1100), (208, 106, 1342, 814), (300, 80, 1500, 1200)]

results = []
for run in range(RUNS):
    home = HOME_DIR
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
    env['WEBVIEW2_USER_DATA_FOLDER'] = str(WEBVIEW)
    if os.environ.get('CLASHO_RESTRICT_PATH'):
        env['PATH'] = r'C:\Windows\System32;C:\Windows'
    log = open(ROOT / f'storm-process-{run}.log', 'wb')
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
            host = None
            for _ in range(120):
                pages = [pg for c in b.contexts for pg in c.pages]
                hh = [pg for pg in pages if 'tauri.localhost' in pg.url]
                if hh:
                    host = hh[0]
                    break
                time.sleep(.25)
            if host is None:
                seen = [pg.url for c in b.contexts for pg in c.pages]
                raise RuntimeError(f'host missing: {seen}')
            host.wait_for_load_state('networkidle')
            host.evaluate(INSTALL)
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
            win32gui.ShowWindow(hwnd, win32con.SW_RESTORE)
            time.sleep(1)
            for i, (x, y, w, h) in enumerate(SIZES):
                win32gui.MoveWindow(hwnd, x, y, w, h, True)
                time.sleep(0.05 + 0.05 * (i % 3))
            time.sleep(3)
            run_result['notices'] = host.evaluate('window.__readerNotices.slice()')
            run_result['targets'] = [t.get('url') for t in json.load(
                urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json/list'))]
            run_result['regionText'] = host.locator('.wb-reader-region').inner_text()[:200]
            try:
                run_result['openVisible'] = reader.locator('#open').is_visible(timeout=2000)
            except Exception as e:
                run_result['openVisible'] = f'error {type(e).__name__}'
            run_result['failed'] = '无法打开或关闭文档阅读器' in run_result['regionText']
            b.close()
    except Exception as e:
        run_result['error'] = f'{type(e).__name__}: {e}'
    finally:
        p.terminate()
        p.wait()
        log.close()
    results.append(run_result)
    OUT.write_text(json.dumps(results, ensure_ascii=False, indent=2), encoding='utf-8')
    summary = {k: run_result.get(k) for k in ('run', 'failed', 'openVisible', 'error')}
    print(json.dumps(summary, ensure_ascii=False), flush=True)

print(json.dumps({'runs': len(results), 'failed': sum(1 for r in results if r.get('failed')), 'out': str(OUT)}), flush=True)
