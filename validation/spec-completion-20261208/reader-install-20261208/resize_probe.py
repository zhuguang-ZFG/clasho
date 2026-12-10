from pathlib import Path
import json, os, subprocess, time, urllib.request
from playwright.sync_api import sync_playwright, expect
import win32con, win32gui, win32process

ROOT=Path(r'D:/Users/clasho/.worktrees/clasho-public/validation/spec-completion-20261208/reader-install-20261208')
EXE=Path(r'D:\cargo-target\debug\clasho.exe')
HOME=ROOT/'resize-home'; (HOME/'.clasho').mkdir(parents=True,exist_ok=True)
(HOME/'.clasho'/'settings.json').write_text(json.dumps({'firstRunNoticeConfirmed':True,'firstUsageNoticeConfirmed':True,'minimizeToTrayOnClose':False,'showInTray':False,'sessionAutoSyncEnabled':False,'autoUpdateEnabled':False,'language':'zh','enableLocalProxy':False,'enableStackMode':False}),encoding='utf-8')
env=os.environ.copy(); env['CC_SWITCH_TEST_HOME']=str(HOME); env['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS']='--remote-debugging-port=44197'; env['WEBVIEW2_USER_DATA_FOLDER']=str(ROOT/'resize-webview2')
log=open(ROOT/'resize-process2.log','wb'); p=subprocess.Popen([str(EXE)],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
out={}
try:
  for _ in range(80):
    if p.poll() is not None: raise RuntimeError(f'exited {p.returncode}')
    try: json.load(urllib.request.urlopen('http://127.0.0.1:44197/json/version',timeout=1)); break
    except Exception: time.sleep(.3)
  time.sleep(3)
  with sync_playwright() as pw:
    b=pw.chromium.connect_over_cdp('http://127.0.0.1:44197'); pages=[pg for c in b.contexts for pg in c.pages]; host=[pg for pg in pages if 'tauri.localhost' in pg.url][0]
    host.wait_for_load_state('networkidle')
    host.locator('[data-workbench-section="documents"]').click(force=True)
    reader=None
    for _ in range(120):
      pages=[pg for c in b.contexts for pg in c.pages]; rr=[pg for pg in pages if pg.url.startswith('https://clasho-reader.localhost')]
      if rr: reader=rr[-1]; break
      targets=json.load(urllib.request.urlopen('http://127.0.0.1:44197/json/list',timeout=2))
      if any(t.get('url','').startswith('https://clasho-reader.localhost') for t in targets):
        b=pw.chromium.connect_over_cdp('http://127.0.0.1:44197')
        pages=[pg for c in b.contexts for pg in c.pages]; rr=[pg for pg in pages if pg.url.startswith('https://clasho-reader.localhost')]
        if rr: reader=rr[-1]; break
      time.sleep(.25)
    if reader is None:
      print(json.dumps({'area':host.evaluate("document.querySelector('[data-workbench-section][aria-current]')?.getAttribute('data-workbench-section')"),'body':host.locator('body').inner_text()[-800:],'targets':json.load(urllib.request.urlopen('http://127.0.0.1:44197/json/list'))},ensure_ascii=False,indent=2),flush=True)
      raise RuntimeError('reader missing')
    expect(reader.locator('#open')).to_be_visible(timeout=20000)
    out['readerOpen']=True
    found=[]
    def cb(h,_):
      if win32process.GetWindowThreadProcessId(h)[1]==p.pid and win32gui.GetWindowText(h)=='Convia': found.append(h)
    win32gui.EnumWindows(cb,None); hwnd=found[0]
    out['rect0']=win32gui.GetWindowRect(hwnd)
    win32gui.MoveWindow(hwnd,760,0,1140,1100,True); time.sleep(3)
    out['targets']=[t.get('url') for t in json.load(urllib.request.urlopen('http://127.0.0.1:44197/json/list'))]
    out['hostText']=host.locator('body').inner_text()[-400:]
    out['regionText']=host.locator('.wb-reader-region').inner_text()[-400:]
    try: out['openVisible']=reader.locator('#open').is_visible(timeout=3000)
    except Exception as e: out['openVisible']=f'error {e}'
    (ROOT/'resize-results2.json').write_text(json.dumps(out,ensure_ascii=False,indent=2),encoding='utf-8')
    print(json.dumps(out,ensure_ascii=False,indent=2),flush=True)
    b.close()
finally:
  p.terminate(); p.wait(); log.close()
