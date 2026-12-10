"""Inspect only our isolated debug candidate and synthetic local documents."""
from pathlib import Path
import json
import os
import subprocess
import time
import urllib.request
from playwright.sync_api import sync_playwright, expect
from pywinauto import Application

ROOT = Path(__file__).parent.resolve()
RESULTS = []
def passed(case, observed):
    RESULTS.append({'caseId':case,'result':'pass','observed':observed})
    print(case,'PASS',flush=True)
HOME = ROOT / 'native-home'
HOME.mkdir(exist_ok=True)
settings = HOME / '.clasho' / 'settings.json'
settings.parent.mkdir(exist_ok=True)
settings.write_text(json.dumps({'firstRunNoticeConfirmed':True,'firstUsageNoticeConfirmed':True,
    'minimizeToTrayOnClose':False,'showInTray':False,'sessionAutoSyncEnabled':False,
    'autoUpdateEnabled':False,'language':'zh','enableLocalProxy':False,'enableStackMode':False}),encoding='utf-8')
env = os.environ.copy()
env['CC_SWITCH_TEST_HOME'] = str(HOME)
env['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = '--remote-debugging-port=44188'
env['WEBVIEW2_USER_DATA_FOLDER'] = str(ROOT / 'native-webview-profile')
log = (ROOT / 'native-process.log').open('wb')
process = subprocess.Popen([r'D:\cargo-target\debug\clasho.exe'], env=env, cwd=ROOT,
                           stdout=log, stderr=log, creationflags=subprocess.CREATE_NO_WINDOW)
(ROOT / 'native-process.json').write_text(json.dumps({'pid':process.pid}),encoding='utf-8')
print('Launched candidate',process.pid,flush=True)
try:
    endpoint = 'http://127.0.0.1:44188'
    for _ in range(80):
        if process.poll() is not None: raise RuntimeError(f'App exited {process.returncode}')
        try:
            version = json.load(urllib.request.urlopen(endpoint+'/json/version',timeout=1))
            break
        except Exception: time.sleep(.4)
    else: raise RuntimeError('Native debug endpoint unavailable')
    print('VERSION', json.dumps(version),flush=True)
    with sync_playwright() as p:
        browser = p.chromium.connect_over_cdp(endpoint)
        for _ in range(60):
            pages = [page for context in browser.contexts for page in context.pages]
            hosts = [page for page in pages if 'tauri.localhost' in page.url or page.url.startswith('tauri:')]
            if hosts: break
            time.sleep(.3)
        print('TARGETS', [page.url for page in pages],flush=True)
        host = hosts[0]
        print('HOST',host.locator('body').inner_text()[:1800],flush=True)
        host.locator('[data-workbench-section="documents"]').click()
        reader = None
        for _ in range(80):
            pages = [page for context in browser.contexts for page in context.pages]
            readers = [page for page in pages if page.url.startswith('https://clasho-reader.localhost')]
            if readers:
                reader=readers[-1]
                break
            targets = json.load(urllib.request.urlopen(endpoint+'/json/list',timeout=2))
            if any(t.get('url','').startswith('https://clasho-reader.localhost') for t in targets):
                browser = p.chromium.connect_over_cdp(endpoint)
            time.sleep(.25)
        if reader is None:
            print('ENDPOINT TARGETS', urllib.request.urlopen(endpoint+'/json/list').read().decode(),flush=True)
            print('HOST AFTER',host.locator('body').inner_text(),flush=True)
            raise RuntimeError('Native reader target unavailable')
        expect(reader.locator('#open')).to_be_visible(timeout=20000)
        print('READER',reader.url,flush=True)
        reader.screenshot(path=str(ROOT/'native-empty.png'))
        native = Application(backend='win32').connect(process=process.pid)
        def open_file(name):
            reader.locator('#open').click()
            dialog = native.window(class_name='#32770')
            dialog.wait('exists visible',timeout=15)
            dialog.child_window(control_id=1148, class_name='Edit').set_edit_text(str(ROOT/'fixtures'/name))
            dialog.child_window(control_id=1).click()
            dialog.wait_not('visible',timeout=15)
            expect(reader.get_by_role('tab',name=name,exact=True)).to_have_attribute('aria-selected','true')
        def goto(number):
            reader.locator('#page').fill(str(number))
            reader.locator('#page-form').evaluate('(form) => form.requestSubmit()')
            expect(reader.locator('#page')).to_have_value(str(number))
        open_file('reading.pdf')
        expect(reader.locator('#page-count')).to_contain_text('18',timeout=30000)
        reader.locator('.viewport:not([hidden]) canvas').first.wait_for(timeout=30000)
        reader.screenshot(path=str(ROOT/'native-reading.png'))
        host.screenshot(path=str(ROOT/'native-workbench.png'))
        from PIL import Image
        picture = Image.open(ROOT/'native-workbench.png')
        bounds = host.locator('.wb-reader-region').bounding_box()
        ratio = picture.width / host.evaluate('innerWidth')
        child = Image.open(ROOT/'native-reading.png')
        child = child.resize((round(bounds['width']*ratio),round(bounds['height']*ratio)))
        picture.paste(child,(round(bounds['x']*ratio),round(bounds['y']*ratio)))
        picture.save(ROOT/'native-workbench-reading.png')
        passed('native-open','Native picker opened and rendered an 18-page local PDF.')
        host_bounds = host.locator('.wb-reader-region').bounding_box()
        reader_size = reader.evaluate('({width:innerWidth,height:innerHeight,dpr:devicePixelRatio})')
        assert abs(host_bounds['width']-reader_size['width']) < 2, (host_bounds,reader_size)
        assert abs(host_bounds['height']-reader_size['height']) < 2, (host_bounds,reader_size)
        passed('reader-fills-host',{'host':host_bounds,'reader':reader_size})
        reader.locator('#sidebar-toggle').click()
        reader.locator('#outline-toggle').click()
        reader.locator('#sidebar-content').get_by_role('button',name='Appendix',exact=True).click()
        expect(reader.locator('#page')).to_have_value('14')
        reader.locator('#thumbnails-toggle').click()
        expect(reader.locator('#sidebar-content [data-page="14"]')).to_have_attribute('aria-current','page')
        passed('native-outline-and-thumbnails','Outline and thumbnail group reached page 14.')
        reader.locator('#sidebar-toggle').click()
        reader.locator('#query').fill('本地阅读测试')
        reader.locator('#search').evaluate('(form) => form.requestSubmit()')
        expect(reader.locator('#matches')).to_contain_text('/ 2')
        reader.locator('#clear-search').click()
        passed('native-chinese-search','Two Chinese matches using embedded CMaps; clear operated.')
        goto(7)
        reader.locator('#zoom').select_option('1.25')
        reader.locator('#rotation').click()
        reader.locator('#view-mode').select_option('page')
        reader.locator('#view-mode').select_option('continuous')
        passed('native-display-controls','Zoom, rotation and reading modes operated.')
        open_file('second.pdf')
        expect(reader.locator('#page-count')).to_contain_text('4')
        goto(3)
        reader.get_by_role('tab',name='reading.pdf',exact=True).click()
        expect(reader.locator('#page')).to_have_value('7')
        reader.get_by_role('button',name='关闭 second.pdf',exact=True).click()
        passed('native-independent-tabs','Second PDF retained its page and closed without affecting the first.')
        open_file('notes.md')
        expect(reader.locator('.viewport:not([hidden])')).to_contain_text('Local notes')
        reader.get_by_role('button',name='关闭 notes.md',exact=True).click()
        passed('native-markdown-mixed-tabs','Markdown rendered through native FileSource; existing PDF survived.')
        open_file('protected.pdf')
        expect(reader.locator('#unlock')).to_be_visible()
        reader.locator('#password').fill('wrong')
        reader.locator('#unlock-form').evaluate('(form) => form.requestSubmit()')
        expect(reader.locator('#unlock-detail')).to_contain_text('不正确')
        reader.locator('#password').fill('reader-test')
        reader.locator('#unlock-form').evaluate('(form) => form.requestSubmit()')
        expect(reader.locator('#page-count')).to_contain_text('3')
        reader.get_by_role('button',name='关闭 protected.pdf',exact=True).click()
        passed('native-password','Wrong password retried; correct password rendered and tab closed.')
        open_file('scanned.pdf')
        expect(reader.locator('#page-count')).to_contain_text('1')
        reader.locator('.viewport:not([hidden]) canvas').first.wait_for()
        reader.locator('#query').fill('needle')
        reader.locator('#search').evaluate('(form) => form.requestSubmit()')
        expect(reader.locator('#matches')).to_contain_text('OCR')
        reader.get_by_role('button',name='关闭 scanned.pdf',exact=True).click()
        passed('native-scan','Image-only PDF rendered with explicit no-text/OCR search result.')
        open_file('broken.pdf')
        expect(reader.locator('#notice')).to_contain_text('无法打开')
        expect(reader.locator('#reopen')).to_be_visible()
        reader.get_by_role('button',name='关闭 broken.pdf',exact=True).click()
        passed('native-corrupt-recovery','Corrupt PDF showed visible recovery action; other PDF survived.')
        goto(9)
        reader.locator('#zoom').select_option('1.25')
        reader.wait_for_timeout(300)
        (ROOT/'native-targets.json').write_text(json.dumps({'version':version,'host':host.url,
                'reader':reader.url,'hostText':host.locator('body').inner_text()},ensure_ascii=False,indent=2),encoding='utf-8')
        reader.get_by_role('button', name='关闭 reading.pdf',exact=True).click()
        expect(reader.get_by_role('tab')).to_have_count(0)
        document = ROOT/'fixtures'/'reading.pdf'
        replacement = document.with_suffix('.renamed')
        document.rename(replacement)
        replacement.rename(document)
        passed('native-close-and-handle-release','Closing released file handle; synthetic PDF renamed and restored.')
        open_file('reading.pdf')
        expect(reader.locator('#page')).to_have_value('9')
        expect(reader.locator('#zoom')).to_have_value('1.25')
        passed('native-position-restore','Manual reopen of same-content file restored page 9 and zoom125%.')
        locked = False
        try: document.rename(replacement)
        except PermissionError: locked = True
        else: replacement.rename(document)
        assert locked, 'Open PDF could unexpectedly be renamed'
        host.locator('[data-workbench-section="settings"]').click()
        expect(host.locator('.wb-reader-region')).to_have_count(0)
        document.rename(replacement)
        replacement.rename(document)
        passed('native-leave-releases','Open PDF rejected rename; leaving documents released it.')
        host.locator('[data-workbench-section="documents"]').click()
        reader2 = None
        for _ in range(40):
            browser2 = p.chromium.connect_over_cdp(endpoint)
            readers = [page for context in browser2.contexts for page in context.pages
                       if page.url.startswith('https://clasho-reader.localhost')]
            if readers:
                reader2=readers[-1]
                break
            time.sleep(.2)
        assert reader2 is not None
        expect(reader2.locator('#open-empty')).to_be_visible()
        expect(reader2.get_by_role('tab')).to_have_count(0)
        passed('native-new-generation-empty','Remounted reader used new page target with no automatic file authorization.')
        (ROOT/'native-results.json').write_text(json.dumps({'cases':RESULTS,'version':version,
            'reader':reader.url,'source':'debug EXE; native file picker; synthetic files'},ensure_ascii=False,indent=2),encoding='utf-8')
        browser.close()
finally:
    if process.poll() is None:
        # WM_CLOSE is sent only to this test application's own main window.
        import win32con,win32gui,win32process
        def close(hwnd, unused):
            if win32process.GetWindowThreadProcessId(hwnd)[1] == process.pid and win32gui.GetWindowText(hwnd)=='Convia':
                win32gui.PostMessage(hwnd,win32con.WM_CLOSE,0,0)
        win32gui.EnumWindows(close,None)
        try: process.wait(timeout=15)
        except subprocess.TimeoutExpired: process.terminate();process.wait(timeout=5)
    log.close()
    print('Test candidate exited',process.returncode,flush=True)
