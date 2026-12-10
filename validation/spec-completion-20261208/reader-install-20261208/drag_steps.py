from pathlib import Path
import json, os, subprocess, time, urllib.request
from playwright.sync_api import sync_playwright, expect
from pywinauto import Application
import win32api, win32con, win32gui, win32process

ROOT=Path(r'D:/Users/clasho/.worktrees/clasho-public/validation/spec-completion-20261208/reader-install-20261208')
FIX=Path(r'D:\Users\clasho\evidence\desktop-reader\product\READING-UX\20261208\fixtures')
EXE=Path(r'D:\cargo-target\debug\clasho.exe')
PORT=44199
HOME=ROOT/'drag-steps-home'; (HOME/'.clasho').mkdir(parents=True,exist_ok=True)
(HOME/'.clasho'/'settings.json').write_text(json.dumps({'firstRunNoticeConfirmed':True,'firstUsageNoticeConfirmed':True,'minimizeToTrayOnClose':False,'showInTray':False,'sessionAutoSyncEnabled':False,'autoUpdateEnabled':False,'language':'zh','enableLocalProxy':False,'enableStackMode':False}),encoding='utf-8')
env=os.environ.copy(); env['CC_SWITCH_TEST_HOME']=str(HOME); env['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS']=f'--remote-debugging-port={PORT}'; env['WEBVIEW2_USER_DATA_FOLDER']=str(ROOT/'drag-steps-webview')
log=open(ROOT/'drag-steps-process.log','wb'); p=subprocess.Popen([str(EXE)],env=env,stdout=log,stderr=log,creationflags=subprocess.CREATE_NO_WINDOW)
steps=[]
def targets():
  try: return [t.get('url') for t in json.load(urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json/list',timeout=1))]
  except Exception as e: return [f'error {e}']
def poll(label, host, reader, seconds=2.0):
  end=time.time()+seconds; seen=[]; last=None
  while time.time()<end:
    t=[u for u in targets() if 'clasho-reader.localhost' in u]
    try: region=host.locator('.wb-reader-region').inner_text()[:80]
    except Exception: region='host-lost'
    cur=(bool(t), region)
    if cur!=last: seen.append([round(time.time()-start,2),label,cur]); last=cur
    time.sleep(.1)
  steps.extend(seen)
  return seen
try:
  for _ in range(80):
    if p.poll() is not None: raise RuntimeError(f'exited {p.returncode}')
    try: json.load(urllib.request.urlopen(f'http://127.0.0.1:{PORT}/json/version',timeout=1)); break
    except Exception: time.sleep(.3)
  time.sleep(3)
  start=time.time()
  with sync_playwright() as pw:
    b=pw.chromium.connect_over_cdp(f'http://127.0.0.1:{PORT}'); pages=[pg for c in b.contexts for pg in c.pages]; host=[pg for pg in pages if 'tauri.localhost' in pg.url][0]
    host.wait_for_load_state('networkidle')
    host.locator('[data-workbench-section="documents"]').click(force=True)
    reader=None
    for _ in range(120):
      pages=[pg for c in b.contexts for pg in c.pages]; rr=[pg for pg in pages if pg.url.startswith('https://clasho-reader.localhost')]
      if rr: reader=rr[-1]; break
      if any('clasho-reader.localhost' in u for u in targets()):
        b=pw.chromium.connect_over_cdp(f'http://127.0.0.1:{PORT}')
        pages=[pg for c in b.contexts for pg in c.pages]; rr=[pg for pg in pages if pg.url.startswith('https://clasho-reader.localhost')]
        if rr: reader=rr[-1]; break
      time.sleep(.25)
    if reader is None: raise RuntimeError('no reader')
    reader.on('close', lambda: steps.append([round(time.time()-start,2),'reader-close',None]))
    expect(reader.locator('#open')).to_be_visible(timeout=20000)
    found=[]
    def cb(h,_):
      if win32process.GetWindowThreadProcessId(h)[1]==p.pid and win32gui.GetWindowText(h)=='Convia': found.append(h)
    win32gui.EnumWindows(cb,None); hwnd=found[0]
    poll('initial',host,reader,1)
    win32gui.ShowWindow(hwnd,win32con.SW_RESTORE); poll('restore',host,reader,1)
    win32gui.MoveWindow(hwnd,760,0,1140,1100,True); poll('move-app',host,reader,2)
    win32gui.SetWindowPos(hwnd,win32con.HWND_TOPMOST,760,0,1140,1100,win32con.SWP_SHOWWINDOW); poll('topmost-app',host,reader,2)
    subprocess.Popen(['explorer.exe','/select,'+str(FIX/'reading.pdf')]); time.sleep(3); poll('explorer-launch',host,reader,2)
    app=Application(backend='uia').connect(path='explorer.exe'); ex=None
    for w in app.windows():
      if 'fixtures' in w.window_text() and w.class_name()=='CabinetWClass': ex=w
    assert ex is not None
    ex_hwnd=ex.handle; win32gui.MoveWindow(ex_hwnd,0,0,760,1100,True)
    win32gui.SetWindowPos(ex_hwnd,win32con.HWND_TOPMOST,0,0,760,1100,win32con.SWP_SHOWWINDOW); poll('move-explorer',host,reader,2)
    ex_app=Application(backend='uia').connect(handle=ex_hwnd); ex=ex_app.window(handle=ex_hwnd)
    item=ex.child_window(title='reading.pdf',control_type='ListItem'); item.wait('visible',timeout=10)
    pt=item.rectangle().mid_point(); startp=(pt.x,pt.y)
    box=host.locator('.wb-reader-region').bounding_box(); dpr=host.evaluate('devicePixelRatio'); ox,oy=win32gui.ClientToScreen(hwnd,(0,0))
    endp=(ox+int((box['x']+box['width']*0.55)*dpr), oy+int((box['y']+box['height']*0.5)*dpr))
    steps.append([round(time.time()-start,2),'drag-coords',[startp,endp]])
    try: ex.set_focus()
    except Exception as e: steps.append([round(time.time()-start,2),'focus-error',str(e)])
    time.sleep(.3)
    win32api.SetCursorPos(startp); time.sleep(.3)
    win32api.mouse_event(win32con.MOUSEEVENTF_LEFTDOWN,0,0,0,0); time.sleep(.2)
    for i in range(1,12):
      win32api.SetCursorPos((startp[0]+i*4,startp[1]+i*2)); time.sleep(.05)
    time.sleep(.4)
    for i in range(1,26):
      x=startp[0]+(endp[0]-startp[0])*i//25; y=startp[1]+(endp[1]-startp[1])*i//25
      win32api.SetCursorPos((x,y)); time.sleep(.04)
    time.sleep(.5); win32api.mouse_event(win32con.MOUSEEVENTF_LEFTUP,0,0,0,0)
    poll('after-drop',host,reader,3)
    (ROOT/'drag-steps.json').write_text(json.dumps(steps,ensure_ascii=False,indent=2),encoding='utf-8')
    print(json.dumps(steps,ensure_ascii=False,indent=2),flush=True)
    try: b.close()
    except Exception: pass
finally:
  p.terminate(); p.wait(); log.close()
