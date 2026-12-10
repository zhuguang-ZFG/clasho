"""A keyboard scroll must win over a later content-identity result."""
from pathlib import Path
from hashlib import sha256
import json
from playwright.sync_api import sync_playwright, expect

root = Path(__file__).parent
fixture = root / 'fixtures' / 'reading.pdf'
identity = sha256(b'reading.pdf\0' + fixture.read_bytes()).hexdigest()
with sync_playwright() as p:
    browser = p.chromium.launch()
    context = browser.new_context(viewport={'width':1000,'height':650})
    context.add_init_script('''
        const original = File.prototype.stream;
        File.prototype.stream = function() {
          const reader = original.call(this).getReader();
          return new ReadableStream({
            async pull(controller) {
              await new Promise(resolve => { window.finishReaderIdentity = resolve; });
              const result = await reader.read();
              if (result.done) controller.close(); else controller.enqueue(result.value);
            },
            cancel() { return reader.cancel(); }
          });
        };
    ''')
    page = context.new_page()
    page.goto('http://127.0.0.1:44187/')
    page.evaluate('(record) => localStorage.setItem("clasho.reader.positions.v1", JSON.stringify([record]))',
                  [identity, 15, 'page-width'])
    page.reload()
    page.locator('#files').set_input_files(str(fixture))
    expect(page.locator('#page-count')).to_contain_text('18')
    viewport = page.locator('.viewport:not([hidden])')
    viewport.focus()
    page.keyboard.press('PageDown')
    page.keyboard.press('PageDown')
    before = viewport.evaluate('(e) => e.scrollTop')
    assert before > 0, before
    page.evaluate('async () => { finishReaderIdentity(); await new Promise(r => setTimeout(r, 30)); finishReaderIdentity(); }')
    page.wait_for_timeout(300)
    expect(page.locator('#page')).not_to_have_value('15')
    after = viewport.evaluate('(e) => e.scrollTop')
    assert abs(after - before) < 10, (before,after)
    result = {'caseId':'keyboard-before-delayed-identity','result':'pass','before':before,'after':after,
              'page':page.locator('#page').input_value()}
    (root/'delayed-history-result.json').write_text(json.dumps(result,indent=2),encoding='utf-8')
    print(json.dumps(result))
    browser.close()
