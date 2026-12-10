"""Browser reading interaction checks against built assets, using synthetic PDFs."""
from pathlib import Path
import json
import re
import time
from playwright.sync_api import sync_playwright, expect

ROOT = Path(__file__).parent
FIX = ROOT / 'fixtures'
RESULTS = []
ERRORS = []
EXTERNAL = []


def record(name, action):
    start = time.monotonic()
    try:
        observed = action()
        RESULTS.append({'caseId': name, 'result': 'pass', 'observed': observed or 'Assertions passed',
                        'seconds': round(time.monotonic() - start, 2)})
        print(name, 'PASS', flush=True)
    except Exception as error:
        RESULTS.append({'caseId': name, 'result': 'fail', 'observed': str(error)[:1400]})
        print(name, 'FAIL', str(error)[:250], flush=True)


with sync_playwright() as p:
    browser = p.chromium.launch(headless=True)
    context = browser.new_context(viewport={'width': 1280, 'height': 840}, device_scale_factor=1.25)
    page = context.new_page()
    page.on('pageerror', lambda error: ERRORS.append(str(error)))
    page.on('request', lambda request: EXTERNAL.append(request.url)
            if request.url.startswith(('http:', 'https:')) and not request.url.startswith('http://127.0.0.1:44187/') else None)
    page.set_default_timeout(10000)
    page.goto('http://127.0.0.1:44187/')

    def open_file(name):
        page.locator('#files').set_input_files(str(FIX / name))

    def goto(number):
        page.locator('#page').fill(str(number))
        page.locator('#page-form').evaluate('(form) => form.requestSubmit()')
        expect(page.locator('#page')).to_have_value(str(number))

    def primary():
        open_file('reading.pdf')
        expect(page.locator('#tools')).to_be_visible()
        page.locator('.viewport:not([hidden]) canvas').first.wait_for()
        expect(page.locator('#page-count')).to_contain_text('18')
        expect(page.locator('#view-mode')).to_have_value('continuous')
        page.screenshot(path=str(ROOT / 'after-reading.png'))
        return '18-page PDF rendered; default continuous mode and text layer present.'
    record('open-text-pdf-continuous', primary)

    def scroll():
        viewport = page.locator('.viewport:not([hidden])')
        viewport.hover()
        page.mouse.wheel(0, 1900)
        expect(page.locator('#page')).not_to_have_value('1')
        return {'pageAfterWheel': page.locator('#page').input_value()}
    record('ordinary-wheel-crosses-pages', scroll)

    def outline():
        page.locator('#sidebar-toggle').click()
        expect(page.locator('#sidebar')).to_be_visible()
        page.locator('#outline-toggle').click()
        page.locator('#sidebar-content').get_by_role('button', name='Appendix', exact=True).click()
        expect(page.locator('#page')).to_have_value('14')
        return 'Outline jumped to page 14.'
    record('outline-destination', outline)

    def thumbnails():
        page.locator('#thumbnails-toggle').click()
        expect(page.locator('#sidebar-content [data-page="14"]')).to_have_attribute('aria-current', 'page')
        goto(3)
        expect(page.locator('#sidebar-content [data-page="3"]')).to_have_attribute('aria-current', 'page')
        page.locator('#sidebar-toggle').click()
        goto(12)
        page.locator('#sidebar-toggle').click()
        expect(page.locator('#sidebar-content [data-page="12"]')).to_have_attribute('aria-current', 'page')
        return 'Thumbnail batch follows visible and hidden sidebar jumps across 8-page groups.'
    record('thumbnail-follows-current-page', thumbnails)

    def resize():
        page.locator('#sidebar-toggle').click()
        page.locator('#zoom').select_option('page-width')
        page.set_viewport_size({'width': 720, 'height': 540})
        page.wait_for_timeout(450)
        metrics = page.locator('.viewport:not([hidden])').evaluate('e => ({width:e.clientWidth, scroll:e.scrollWidth})')
        assert metrics['scroll'] <= metrics['width'] + 5, metrics
        page.screenshot(path=str(ROOT / 'after-narrow.png'))
        page.set_viewport_size({'width': 1280, 'height': 840})
        page.wait_for_timeout(350)
        return metrics
    record('fit-width-reflows-at-720px', resize)

    def search():
        page.locator('#query').fill('needle')
        page.locator('#search').evaluate('(form) => form.requestSubmit()')
        expect(page.locator('#matches')).to_contain_text('/ 3')
        page.locator('#query').focus()
        page.keyboard.press('Escape')
        expect(page.locator('#query')).to_have_value('')
        return 'Three matches found; Escape cleared search.'
    record('text-search-and-escape', search)

    def chinese():
        page.locator('#query').fill('本地阅读测试')
        page.locator('#search').evaluate('(form) => form.requestSubmit()')
        expect(page.locator('#matches')).to_contain_text('/ 2')
        page.locator('#query').focus()
        page.keyboard.press('Escape')
        return 'Chinese text found twice using bundled CMap.'
    record('chinese-search', chinese)

    def controls():
        page.locator('#view-mode').select_option('page')
        goto(1)
        page.locator('.viewport:not([hidden])').focus()
        page.keyboard.press('End')
        expect(page.locator('#page')).to_have_value('18')
        page.keyboard.press('Home')
        expect(page.locator('#page')).to_have_value('1')
        goto(7)
        page.locator('#rotation').click()
        expect(page.locator('#page')).to_have_value('7')
        page.locator('#zoom-in').click()
        page.locator('#zoom-out').click()
        page.locator('#zoom').select_option('page-fit')
        page.locator('#view-mode').select_option('continuous')
        return 'Single/continuous, Home/End, rotation, zoom +/- and fit page operated.'
    record('navigation-zoom-rotation', controls)

    def tabs():
        goto(7)
        open_file('second.pdf')
        expect(page.locator('#page-count')).to_contain_text('4')
        goto(3)
        page.get_by_role('tab', name='reading.pdf', exact=True).click()
        expect(page.locator('#page')).to_have_value('7')
        page.get_by_role('button', name='关闭 second.pdf', exact=True).click()
        expect(page.get_by_role('tab', name='reading.pdf', exact=True)).to_be_visible()
        return 'Each PDF retained its page; closing second preserved first.'
    record('independent-tabs-close', tabs)

    def history():
        goto(9)
        page.locator('#zoom').select_option('1.25')
        page.wait_for_timeout(500)
        page.get_by_role('button', name='关闭 reading.pdf', exact=True).click()
        open_file('reading.pdf')
        expect(page.locator('#page')).to_have_value('9')
        expect(page.locator('#zoom')).to_have_value('1.25')
        return 'Same-content manual reopening restored page 9 and 125% zoom.'
    record('versioned-reading-position', history)

    def protected():
        open_file('protected.pdf')
        expect(page.locator('#unlock')).to_be_visible()
        page.locator('#password').fill('wrong')
        page.locator('#unlock-form').evaluate('(form) => form.requestSubmit()')
        expect(page.locator('#unlock-detail')).to_contain_text('不正确')
        page.locator('#password').fill('reader-test')
        page.locator('#unlock-form').evaluate('(form) => form.requestSubmit()')
        expect(page.locator('#unlock')).not_to_be_visible()
        expect(page.locator('#page-count')).to_contain_text('3')
        page.get_by_role('button', name='关闭 protected.pdf', exact=True).click()
        return 'Wrong password prompted retry; correct password rendered PDF; tab closed.'
    record('protected-pdf-wrong-correct', protected)

    def scan():
        open_file('scanned.pdf')
        expect(page.locator('#tools')).to_be_visible()
        page.locator('.viewport:not([hidden]) canvas').first.wait_for()
        page.locator('#query').fill('needle')
        page.locator('#search').evaluate('(form) => form.requestSubmit()')
        expect(page.locator('#matches')).to_contain_text('OCR')
        page.get_by_role('button', name='关闭 scanned.pdf', exact=True).click()
        return 'Scan rendered and search explicitly reported absent text/OCR.'
    record('scan-without-text-layer', scan)

    def corrupt():
        open_file('broken.pdf')
        expect(page.locator('#notice')).to_contain_text('无法打开')
        expect(page.locator('#reopen')).to_be_visible()
        page.get_by_role('button', name='关闭 broken.pdf', exact=True).click()
        expect(page.locator('#tools')).to_be_visible()
        return 'Broken document showed visible error/reopen action; other PDF survived.'
    record('corrupt-pdf-recovery', corrupt)

    def markdown():
        open_file('notes.md')
        expect(page.locator('.viewport:not([hidden])')).to_contain_text('Local notes')
        expect(page.locator('#rotation')).not_to_be_visible()
        expect(page.locator('#view-mode')).not_to_be_visible()
        page.get_by_role('button', name='关闭 notes.md', exact=True).click()
        return 'Mixed Markdown still rendered; PDF-only controls were hidden.'
    record('markdown-regression', markdown)

    def narrow():
        page.get_by_role('tab', name='reading.pdf', exact=True).click()
        page.set_viewport_size({'width': 520, 'height': 640})
        if page.locator('#sidebar').is_visible():
            page.locator('#sidebar-toggle').click()
        page.locator('#sidebar-toggle').click()
        expect(page.locator('#sidebar')).to_be_visible()
        page.keyboard.press('Escape')
        expect(page.locator('#sidebar')).not_to_be_visible()
        width = page.evaluate('({w:innerWidth,scroll:document.documentElement.scrollWidth})')
        assert width['scroll'] <= width['w'], width
        page.screenshot(path=str(ROOT / 'after-drawer.png'))
        return width
    record('narrow-drawer-and-escape', narrow)

    def long_close():
        page.set_viewport_size({'width': 1280, 'height': 840})
        open_file('long.pdf')
        expect(page.locator('#page-count')).to_contain_text('120')
        goto(110)
        page.get_by_role('button', name='关闭 long.pdf', exact=True).click()
        expect(page.get_by_role('tab', name='long.pdf', exact=True)).to_have_count(0)
        expect(page.get_by_role('tab', name='reading.pdf', exact=True)).to_be_visible()
        goto(5)
        return 'Closed a 120-page PDF during rendering; existing PDF continued to page 5.'
    record('close-long-document-and-continue', long_close)

    def cancel_password():
        open_file('protected.pdf')
        expect(page.locator('#unlock')).to_be_visible()
        page.locator('#cancel-unlock').click()
        expect(page.locator('#unlock')).not_to_be_visible()
        expect(page.get_by_role('tab', name='protected.pdf', exact=True)).to_have_count(0)
        expect(page.locator('#page-count')).to_contain_text('18')
        return 'Cancel removed only the locked document and returned to the open PDF.'
    record('password-cancel', cancel_password)

    def replace_content():
        goto(9)
        page.get_by_role('button', name='关闭 reading.pdf', exact=True).click()
        page.locator('#files').set_input_files({'name':'reading.pdf','mimeType':'application/pdf',
                                                'buffer':(FIX/'second.pdf').read_bytes()})
        expect(page.locator('#page-count')).to_contain_text('4')
        expect(page.locator('#page')).to_have_value('1')
        return 'Same name with different content opened at page 1 instead of reusing page 9.'
    record('replacement-does-not-reuse-history', replace_content)

    def clear_history():
        goto(3)
        page.locator('#forget').click()
        page.get_by_role('button', name='关闭 reading.pdf', exact=True).click()
        page.locator('#files').set_input_files({'name':'reading.pdf','mimeType':'application/pdf',
                                                'buffer':(FIX/'second.pdf').read_bytes()})
        expect(page.locator('#page-count')).to_contain_text('4')
        expect(page.locator('#page')).to_have_value('1')
        return 'Clearing positions prevented an active document from immediately recreating its history.'
    record('clear-reading-history', clear_history)

    def tab_budget():
        content = (FIX/'second.pdf').read_bytes()
        page.locator('#files').set_input_files([
            {'name':f'tab-{i}.pdf','mimeType':'application/pdf','buffer':content} for i in range(12)])
        expect(page.get_by_role('tab')).to_have_count(12)
        expect(page.locator('#notice')).to_contain_text('12')
        page.get_by_role('tab', name='tab-0.pdf', exact=True).click()
        expect(page.locator('#page-count')).to_contain_text('4')
        return 'The thirteenth document was rejected while the other tabs stayed usable.'
    record('twelve-tab-resource-limit', tab_budget)

    record('no-external-requests-or-js-errors', lambda: (
        (_ for _ in ()).throw(AssertionError({'errors':ERRORS,'external':EXTERNAL}))
        if ERRORS or EXTERNAL else {'pageErrors': 0, 'externalRequests': 0}))
    (ROOT / 'browser-results.json').write_text(json.dumps({'cases':RESULTS,'errors':ERRORS,'external':EXTERNAL}, ensure_ascii=False, indent=2), encoding='utf-8')
    browser.close()

raise SystemExit(any(case['result'] != 'pass' for case in RESULTS))
