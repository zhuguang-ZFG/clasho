// Clasho Z0 runtime probe: SDT-free Zotero Reader web build in headless Chrome.
import puppeteer from 'puppeteer-core';
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';

const root = process.argv[2];
const pdfPath = process.argv[3];
const useSource = process.argv.includes('--source');
const types = { '.html': 'text/html', '.js': 'text/javascript', '.mjs': 'text/javascript', '.css': 'text/css', '.pdf': 'application/pdf', '.json': 'application/json', '.wasm': 'application/wasm', '.svg': 'image/svg+xml', '.woff2': 'font/woff2', '.bcmap': 'application/octet-stream', '.pfb': 'application/octet-stream', '.ttf': 'font/ttf' };
const server = http.createServer((req, res) => {
	const u = decodeURIComponent(new URL(req.url, 'http://x').pathname);
	const f = u === '/probe.pdf' ? pdfPath : path.join(root, path.normalize(u));
	if (!f.startsWith(root) && f !== pdfPath) { res.writeHead(403); return res.end(); }
	fs.readFile(f, (e, b) => { if (e) { res.writeHead(404); return res.end(); } res.writeHead(200, { 'content-type': types[path.extname(f)] || 'application/octet-stream' }); res.end(b); });
});
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const origin = `http://127.0.0.1:${server.address().port}`;

const browser = await puppeteer.launch({ executablePath: '/usr/bin/google-chrome', headless: true, args: ['--no-sandbox', '--disable-gpu', '--no-first-run', '--disable-background-networking', '--disable-component-update', '--disable-sync', '--disable-default-apps'] });
const page = await browser.newPage();
const external = [];
const consoleErrors = [];
const pageErrors = [];
const notFound = [];
browser.on('targetcreated', () => {});
page.on('request', (r) => { const u = r.url(); if (!u.startsWith(origin) && !u.startsWith('data:') && !u.startsWith('blob:') && !u.startsWith('about:')) external.push(u); });
page.on('console', (m) => { if (m.type() === 'error') consoleErrors.push(m.text()); });
page.on('response', (res) => { if (res.status() >= 400) notFound.push(res.status() + ' ' + res.url().replace(origin, '')); });
page.on('pageerror', (e) => pageErrors.push(String(e)));
await page.goto(`${origin}/reader.html`, { waitUntil: 'load' });

const r = await page.evaluate(async (useSource) => {
	const out = { saves: [], deletes: [], viewStates: [], addToNote: 0, sdtPackCalls: 0 };
	const buf = new Uint8Array(await (await fetch('/probe.pdf')).arrayBuffer());
	const h1 = { id: 'CLSH0001', type: 'highlight', color: '#ffd400', sortIndex: '00000|000100|00100', pageLabel: '1', position: { pageIndex: 0, rects: [[60, 700, 200, 712]] }, text: 'probe one', comment: '', tags: [], dateCreated: '2026-12-10T00:00:00.000Z', dateModified: '2026-12-10T00:00:00.000Z', authorName: 'probe' };
	const reader = window.createReader({
		type: 'pdf',
		data: useSource ? { source: (() => {
			const st = out.source = { reads: 0, maxRead: 0, inFlight: 0, maxInFlight: 0, bytes: 0, size: buf.byteLength, afterAbort: 0, aborted: 0 };
			window.__probeSourceStats = st;
			return { name: 'probe.pdf', size: buf.byteLength,
				async read(offset, length, signal) {
					if (window.__probeDestroyed) st.afterAbort++;
					st.reads++; st.maxRead = Math.max(st.maxRead, length); st.inFlight += length; st.maxInFlight = Math.max(st.maxInFlight, st.inFlight);
					try { await new Promise((r) => setTimeout(r, 2)); if (signal.aborted) { st.aborted++; signal.throwIfAborted(); } st.bytes += length; return buf.slice(offset, offset + length); }
					finally { st.inFlight -= length; }
				},
				async identity() { return 'probe'; }, async close() {} };
		})() } : { buf, url: location.origin + '/' },
		annotations: [h1],
		primaryViewState: { pageIndex: 0, scale: 'page-width' },
		readOnly: false, showAnnotations: true, title: 'probe', authorName: 'probe', sidebarOpen: true, sidebarWidth: 240,
		getSDTPack: () => { out.sdtPackCalls++; return null; },
		onSaveAnnotations: async (a) => { out.saves.push(a.map((x) => x.id)); (window.__probeSaveIds = window.__probeSaveIds || []).push(...a.map((x) => x.type)); },
		onDeleteAnnotations: (ids) => { out.deletes.push(ids); },
		onAddToNote: () => { out.addToNote++; window.__probeAddToNote = (window.__probeAddToNote || 0) + 1; },
		onChangeViewState: (s, primary) => { if (primary) out.viewStates.push(s.pageIndex); },
		onConfirm: () => true,
		onOpenLink: () => {}, onOpenContextMenu: () => {}, onToggleSidebar: () => {}, onChangeSidebarWidth: () => {}, onChangeSidebarView: () => {}, onSetDataTransferAnnotations: () => {},
	});
	const wait = (ms) => new Promise((res) => setTimeout(res, ms));
	const am = reader._annotationManager;
	const count = () => am._annotations.length;
	// wait for the PDF view to finish loading
	for (let i = 0; i < 100 && !(reader._primaryView && reader._primaryView._pdfPages && Object.keys(reader._primaryView._pdfPages).length); i++) await wait(100);
	await wait(1500);
	const iframe = document.querySelector('#primary-view iframe');
	const idoc = iframe && iframe.contentDocument;
	out.pagesRendered = idoc ? idoc.querySelectorAll('.page canvas, .page .canvasWrapper').length : -1;
	out.numPages = reader._primaryView?._iframeWindow?.PDFViewerApplication?.pdfDocument?.numPages ?? null;
	out.initialAnnotations = count();
	const h2 = { ...h1, id: 'CLSH0002', sortIndex: '00000|000200|00200', text: 'probe two' };
	reader.setAnnotations([h2]); await wait(200);
	out.afterSet = count();
	reader.unsetAnnotations(['CLSH0002']); await wait(200);
	out.afterUnset = count();
	am.updateAnnotations([{ id: 'CLSH0001', comment: 'edited by probe' }]);
	for (let i = 0; i < 50 && !out.saves.length; i++) await wait(100);
	reader.deleteAnnotations(['CLSH0001']);
	for (let i = 0; i < 50 && !out.deletes.some((d) => d.includes('CLSH0001')); i++) await wait(100);
	out.afterDelete = count();
	const before = out.viewStates.length;
	await reader.navigate({ pageIndex: (out.numPages || 2) - 1 });
	for (let i = 0; i < 50 && out.viewStates.length === before; i++) await wait(100);
	out.lastViewPage = out.viewStates[out.viewStates.length - 1] ?? null;
	out.readingModeButton = !!document.querySelector('#readingMode');
	out.sdtReader = await reader.getSDTReader();
	return out;
}, useSource);

// UI phase: select text with the mouse, highlight via selection popup, then Add to note
await page.evaluate(() => { window._reader.enableAddToNote(true); return window._reader.navigate({ pageIndex: 0 }); });
await new Promise((res) => setTimeout(res, 1200));
const ui = { selectionPopup: false, highlightSaved: false, addToNote: 0 };
const frameHandle = await page.$('#primary-view iframe');
const fbox = await frameHandle.boundingBox();
const frame = await frameHandle.contentFrame();
const pbox = await frame.evaluate(() => { const p = document.querySelector('.page[data-page-number="1"]') || document.querySelector('.page'); const r = p.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; });
const y = fbox.y + pbox.y + pbox.h * 0.30;
const x0 = fbox.x + pbox.x + pbox.w * 0.12, x1 = fbox.x + pbox.x + pbox.w * 0.45;
await page.mouse.move(x0, y); await page.mouse.down(); await page.mouse.move((x0 + x1) / 2, y, { steps: 5 }); await page.mouse.move(x1, y, { steps: 5 }); await page.mouse.up();
for (let i = 0; i < 30 && !ui.selectionPopup; i++) { ui.selectionPopup = !!(await page.$('.selection-popup')); if (!ui.selectionPopup) await new Promise((res) => setTimeout(res, 100)); }
if (ui.selectionPopup) {
	const savesBefore = await page.evaluate(() => window.__probeSaves = window.__probeSaves || 0);
	const atn = await page.$$('.selection-popup .wide-button');
	ui.addToNoteButton = atn.length;
	if (atn.length) { await atn[0].click(); await new Promise((res) => setTimeout(res, 300)); }
	ui.addToNote = await page.evaluate(() => window.__probeAddToNote || 0);
	// select again and pick a color -> new highlight annotation saved
	await page.mouse.move(x0, y); await page.mouse.down(); await page.mouse.move(x1, y, { steps: 8 }); await page.mouse.up();
	await new Promise((res) => setTimeout(res, 500));
	const color = await page.$('.selection-popup .color-button');
	if (color) { await color.click(); }
	for (let i = 0; i < 40; i++) { const n = await page.evaluate(() => window._reader._annotationManager._annotations.length); if (n > 0) { ui.highlightSaved = true; break; } await new Promise((res) => setTimeout(res, 100)); }
	ui.newAnnotationTypes = await page.evaluate(() => window._reader._annotationManager._annotations.map((a) => a.type));
	ui.saveCallbacks = await page.evaluate(() => window.__probeSaveIds || []);
}
r.ui = ui;
if (useSource) {
	r.source = await page.evaluate(async () => {
		const st = window.__probeSourceStats;
		const before = st.reads;
		window.__probeDestroyed = true;
		window._reader._primaryView.destroy();
		await new Promise((res) => setTimeout(res, 300));
		return { ...st, readsAfterDestroy: st.reads - before };
	});
}
await browser.close();
server.close();
const result = { ...r, sdtShimThrows: [...consoleErrors, ...pageErrors].filter((t) => t.includes('structured-document-text is not included')).length, pageErrors: pageErrors.length, consoleErrors: consoleErrors.length, externalRequests: external.length, notFound };
console.log(JSON.stringify(result));
if (pageErrors.length) console.log('pageErrors:', pageErrors.slice(0, 5));
if (consoleErrors.length) console.log('consoleErrors:', consoleErrors.slice(0, 5));
