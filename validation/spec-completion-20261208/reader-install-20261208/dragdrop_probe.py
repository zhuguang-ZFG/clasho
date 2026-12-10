from pathlib import Path
import json, os, subprocess, time, urllib.request
from playwright.sync_api import sync_playwright, expect
from pywinauto import Application
import win32api, win32con, win32gui, win32process

ROOT=Path(__file__).parent.resolve()
FIX=Path(r'D:\Users\clasho\evidence\desktop-reader\product\READING-UX\20261208\fixtures')
EXE=Path(os.environ.get('CLASHO_EXE', r'D:\cargo-target\debug\clasho.exe'))
PORT=os.environ.get('CLASHO_PORT','44198')
HOME=ROOT/os.environ.get('CLASHO_DRAG_HOME','drag-home'); (HOME/'.clasho').mkdir(parents=True,exist_ok=True)
(HOME/'.clasho'/'settings.json').write_text(json.dumps({'firstRunNoticeConfirmed':True,'firstUsageNoticeConfirmed':True,'minimizeToTrayOnClose':False,'showInTray':False,'sessionAutoSyncEnabled':False,'autoUpdateEnabled':False,'language':'zh','enableLocalProxy':False,'enableStackMode':False}),encoding='utf-8')
env=os.environ.copy(); env['CC_SWITCH_TEST_HOME']=str(HOME); env['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS']=f'--remote-debugging-port={PORT}'; env['WEBVIEW2_USER_DATA_FOLDER']=str(ROOT/os.environ.get('CLASHO_DRAG_WEBVIEW','drag-webview'))
if os.environ.get('CLASHO_RESTRICT_PATH'): env['PATH']=r'C:\Windows\System32;C:\Windows'
RESULTS=ROOT/os.environ.get('CLASHO_DRAG_RESULTS','drag-results.json')
log=open(ROOT/'drag-process.log','wb'); p=subprocess.Popen([str(EXE)],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
result={}
try:
  for _ in range(80):
    if p.poll() is not None: raise RuntimeError(f'exited {p.returncode}')
    try: json.load(urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json/version',timeout=1)); break
    except Exception: time.sleep(.3)
  time.sleep(3)
  with sync_playwright() as pw:
    b=pw.chromium.connect_over_cdp(f'http://127.0.0.1:{PORT}'); pages=[pg for c in b.contexts for pg in c.pages]; host=[pg for pg in pages if 'tauri.localhost' in pg.url][0]
    found=[]
    def cb(h,_):
      if win32process.GetWindowThreadProcessId(h)[1]==p.pid and win32gui.GetWindowText(h)=='Convia': found.append(h)
    win32gui.EnumWindows(cb,None); hwnd=found[0]
    print('APP HWND',hwnd,win32gui.GetWindowRect(hwnd),flush=True)
    win32gui.ShowWindow(hwnd,win32con.SW_RESTORE)
    host.locator('[data-workbench-section="documents"]').click(); time.sleep(2)
    for _ in range(80):
      pages=[pg for c in b.contexts for pg in c.pages]; rr=[pg for pg in pages if pg.url.startswith('https://clasho-reader.localhost')]
      targets=json.load(urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json/list'))
      if any(t.get('url','').startswith('https://clasho-reader.localhost') for t in targets):
        b=pw.chromium.connect_over_cdp(f'http://127.0.0.1:{PORT}')
        pages=[pg for c in b.contexts for pg in c.pages]; rr=[pg for pg in pages if pg.url.startswith('https://clasho-reader.localhost')]
        if rr: break
      time.sleep(.25)
    reader=rr[-1]; expect(reader.locator('#open')).to_be_visible(timeout=20000); time.sleep(1)
    # Put Explorer on the left and the app on the right.
    win32gui.MoveWindow(hwnd,760,0,1140,1100,True)
    win32gui.SetWindowPos(hwnd,win32con.HWND_TOPMOST,760,0,1140,1100,win32con.SWP_SHOWWINDOW); time.sleep(1)
    subprocess.Popen(['explorer.exe','/select,'+str(FIX/'reading.pdf')]); time.sleep(3)
    app=Application(backend='uia').connect(path='explorer.exe'); ex=None
    for w in app.windows():
      if 'fixtures' in w.window_text() and w.class_name()=='CabinetWClass': ex=w
    assert ex is not None
    ex_hwnd=ex.handle; win32gui.MoveWindow(ex_hwnd,0,0,760,1100,True)
    win32gui.SetWindowPos(ex_hwnd,win32con.HWND_TOPMOST,0,0,760,1100,win32con.SWP_SHOWWINDOW); time.sleep(1)
    ex_app=Application(backend='uia').connect(handle=ex_hwnd)
    ex=ex_app.window(handle=ex_hwnd)
    item=ex.child_window(title='reading.pdf',control_type='ListItem'); item.wait('visible',timeout=10)
    start_point=item.rectangle().mid_point(); start=(start_point.x,start_point.y); print('START',start,flush=True)
    try: ex.set_focus()
    except Exception as focus_error: print('FOCUS',focus_error,flush=True)
    time.sleep(.3)
    box=host.locator('.wb-reader-region').bounding_box(); dpr=host.evaluate('devicePixelRatio'); ox,oy=win32gui.ClientToScreen(hwnd,(0,0))
    end=(ox+int((box['x']+box['width']*0.55)*dpr), oy+int((box['y']+box['height']*0.5)*dpr)); print('END',end,box,flush=True)
    win32api.SetCursorPos(start); time.sleep(.3)
    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTDOWN,0,0,0,0); time.sleep(.2)
    for i in range(1,12):
      win32api.SetCursorPos((start[0]+i*4,start[1]+i*2)); time.sleep(.05)
    time.sleep(.4)
    for i in range(1,26):
      x=start[0]+(end[0]-start[0])*i//25; y=start[1]+(end[1]-start[1])*i//25
      win32api.SetCursorPos((x,y)); time.sleep(.04)
    time.sleep(.5); win32api.mouse_event(win32con.MOUSEEVENTF_LEFTUP,0,0,0,0); time.sleep(2)
    result={'start':start,'end':end,'exit':p.poll()}
    try:
      targets=json.load(urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json/list',timeout=2)); result['targets']=[t.get('url') for t in targets]
      result['tabs']=reader.get_by_role('tab').all_inner_texts(); result['body']=reader.locator('body').inner_text()[:500]
      expect(reader.get_by_role('tab',name='reading.pdf',exact=True)).to_have_attribute('aria-selected','true',timeout=5000)
      result['drop']='pass'
    except Exception as e:
      result['drop']='fail'; result['error']=str(e)[:1000]
      try: host.screenshot(path=str(ROOT/'drag-failure-host.png'))
      except Exception: pass
    result['readerTargets']=[t.get('url') for t in json.load(urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json/list',timeout=2))]
    result['hostRegion']=host.locator('.wb-reader-region').inner_text()[:500]
    try: result['readerBody']=reader.locator('body').inner_text()[:500]
    except Exception as e: result['readerBody']=f'error {e}'
    print('RESULT',json.dumps(result,ensure_ascii=False),flush=True)
    RESULTS.write_text(json.dumps(result,ensure_ascii=False,indent=2),encoding='utf-8')
    b.close()
finally:
  p.terminate(); p.wait(); log.close()
