import './reader.css';
import { browserFile, fileError, nativeReader, readWhole, selectBrowserImage } from './file-source.js';

const desktop = nativeReader !== null;
const ui = Object.fromEntries([...document.querySelectorAll('[id]')].map(node => [node.id, node]));
const zooms = new Set([...ui.zoom.options].map(option => option.value));
const documents = [];
const narrow = matchMedia('(max-width: 720px)');
const maxFiles = 12;
const documentLimits = { pdf: 256 * 1024 * 1024, markdown: 2 * 1024 * 1024 };
const pageZooms = [...ui.zoom.options].filter(option => option.value.startsWith('page-'));
let engine;
let positions;
let active;
let sidebarJob;
let sidebarMode = 'outline';
let unlockOwner;
let sequence = 0;
let selecting = false;

function notice(message = '', error = false) {
  ui.notice.textContent = message;
  ui.notice.hidden = !message;
  ui.notice.classList.toggle('error', error);
  ui['notice-row'].hidden = !message;
  ui.reopen.hidden = !message || active?.state !== 'error';
}

function button(label, name, onclick) {
  const node = document.createElement('button');
  node.type = 'button';
  node.textContent = label;
  node.setAttribute('aria-label', name);
  node.addEventListener('click', onclick);
  return node;
}

function refreshControls() {
  const ready = active?.ready;
  ui.tools.hidden = !ready;
  ui.empty.hidden = !!active;
  ui.tabs.hidden = !documents.length;
  ui['reader-status'].hidden = !active;
  ui['document-name'].textContent = active?.name ?? '';
  ui['document-name'].title = active?.name ?? '';
  ui['document-status'].textContent = ready
    ? active.kind === 'pdf' ? `第 ${active.page} / ${active.pdf.numPages} 页 · ${Math.round((active.scale ?? 1) * 100)}%` : 'Markdown · 只读'
    : active?.state === 'error' ? '打开失败' : '正在打开…';
  if (!ready) return;
  ui['clear-search'].disabled = !ui.query.value;
  const pdf = active.kind === 'pdf';
  ui['pdf-navigation'].hidden = !pdf;
  ui['thumbnails-toggle'].hidden = !pdf;
  ui['pdf-display'].hidden = !pdf;
  ui['view-mode'].value = active.mode ?? 'continuous';
  ui['outline-toggle'].setAttribute('aria-pressed', String(!pdf || sidebarMode === 'outline'));
  ui['sidebar-toggle'].textContent = pdf ? '目录与缩略图' : '目录';
  for (const option of pageZooms) option.hidden = !pdf;
  const custom = ui.zoom.querySelector('[data-custom]');
  if (custom) custom.remove();
  if (!zooms.has(active.zoom)) {
    const option = document.createElement('option');
    option.dataset.custom = '';
    option.value = active.zoom;
    option.textContent = `${Math.round(Number(active.zoom) * 100)}%`;
    ui.zoom.append(option);
  }
  ui.zoom.value = active.zoom;
  if (!pdf) return;
  if (document.activeElement !== ui.page) ui.page.value = active.page;
  ui.page.max = active.pdf.numPages;
  ui['page-count'].textContent = `/ ${active.pdf.numPages}`;
  ui.previous.disabled = active.page === 1;
  ui.next.disabled = active.page === active.pdf.numPages;
}

function setSidebar(open) {
  ui.sidebar.hidden = !open;
  ui['sidebar-toggle'].setAttribute('aria-expanded', String(open));
  refreshSidebar();
  if (active?.ready && active.zoom.startsWith('page-')) active.view.zoom(active.zoom);
}

function refreshSidebar() {
  sidebarJob?.abort();
  ui['sidebar-content'].replaceChildren();
  const doc = active;
  if (ui.sidebar.hidden || !doc?.ready) return;
  const panel = ui['sidebar-content'];
  if (doc.kind === 'markdown') {
    const outline = document.createElement('ul');
    outline.className = 'outline md-outline';
    for (const { label, depth, target } of doc.view.outline) {
      const item = document.createElement('li');
      const jump = button(label, label, () => {
        if (narrow.matches) setSidebar(false);
        doc.view.jump(target);
      });
      jump.dataset.depth = depth;
      item.append(jump);
      outline.append(item);
    }
    if (outline.childElementCount) panel.append(outline);
    else {
      const hint = document.createElement('p');
      hint.textContent = '这份 Markdown 没有标题。';
      panel.append(hint);
    }
    return;
  }
  const { signal } = (sidebarJob = new AbortController());
  const onPage = number => {
    if (active !== doc) return;
    navigate(number);
    if (narrow.matches) { setSidebar(false); doc.viewport.focus(); }
  };
  if (sidebarMode === 'thumbnails') {
    doc.thumbStart ??= doc.engine.thumbnailBatch(doc.page);
    void doc.engine.renderThumbnails({
      panel, pdf: doc.pdf, page: doc.page, start: doc.thumbStart, signal, thumbnail: doc.engine.thumbnail, onPage,
      onBatch(start) { doc.thumbStart = start; refreshSidebar(); },
    });
    return;
  }
  const hint = document.createElement('p');
  hint.textContent = '正在读取目录…';
  panel.append(hint);
  doc.pdf.getOutline().then(items => {
    if (signal.aborted) return;
    if (!items?.length) { hint.textContent = '这份 PDF 没有目录。可用缩略图或页码跳转。'; return; }
    panel.replaceChildren(doc.engine.renderOutline(items, dest => {
      if (active !== doc) return;
      doc.interacted = true;
      if (narrow.matches) { setSidebar(false); doc.viewport.focus(); }
      void doc.view.destination(dest).catch(() => { if (active === doc) notice('无法跳到此书签。', true); });
    }));
  }, () => { if (!signal.aborted) hint.textContent = '无法读取目录。'; });
}

function persist(doc) {
  if (!doc.id || doc.saved || !doc.ready || !doc.displayed) return;
  if (doc.kind === 'markdown') {
    let ratio = doc.ratio;
    if (!doc.viewport.hidden && doc.viewport.clientHeight > 0) {
      ratio = positions.scrollRatio(doc.viewport.scrollTop, doc.viewport.scrollHeight, doc.viewport.clientHeight);
      doc.ratio = ratio;
    }
    positions.saveMarkdownPosition(doc.id, ratio ?? 0, doc.zoom);
  } else positions.savePosition(doc.id, doc.page, doc.zoom);
}

function captureScroll(doc) {
  if (doc.kind !== 'markdown' || !doc.ready || doc !== active || doc.viewport.hidden) return;
  const scroll = doc.viewport.scrollTop;
  doc.ratio = positions.scrollRatio(scroll, doc.viewport.scrollHeight, doc.viewport.clientHeight);
  if (doc.scroll === scroll) return;
  doc.scroll = scroll;
  doc.interacted = true;
  doc.saved = null;
  clearTimeout(doc.scrollSave);
  doc.scrollSave = setTimeout(() => persist(doc), 180);
}

function restore(doc) {
  if (!doc.ready || !doc.saved || doc.interacted || active !== doc) return;
  const saved = doc.saved;
  doc.saved = null;
  const markdown = doc.kind === 'markdown';
  doc.zoom = validZoom(saved.zoom) && !(markdown && saved.zoom.startsWith('page-'))
    ? saved.zoom : markdown ? '1' : 'page-width';
  doc.view.zoom(doc.zoom);
  if (markdown) {
    doc.viewport.scrollTop = positions.scrollTopForRatio(saved.scrollRatio,
      doc.viewport.scrollHeight, doc.viewport.clientHeight);
    doc.scroll = doc.viewport.scrollTop;
    doc.ratio = saved.scrollRatio;
  } else doc.view.page(Math.min(saved.page, doc.pdf.numPages));
  refreshControls();
}

function setStatus(doc, message, error = false) {
  doc.message = message;
  doc.error = error;
  if (active === doc) notice(message, error);
}

function closeUnlock() {
  unlockOwner = null;
  ui.password.value = '';
  if (ui.unlock.open) ui.unlock.close();
}

function showUnlock(doc) {
  const request = doc?.passwordRequest;
  if (!request || doc !== active) return;
  unlockOwner = doc;
  ui.password.value = '';
  ui['unlock-detail'].textContent = request.reason === 2 ? '密码不正确，请重试。' : `请输入「${doc.name}」的阅读密码。`;
  if (!ui.unlock.open) ui.unlock.showModal();
  ui.password.focus();
}

function fail(doc, message) {
  if (doc.controller.signal.aborted) return;
  doc.state = 'error';
  doc.ready = false;
  doc.view?.close();
  doc.view = doc.pdf = doc.passwordRequest = null;
  doc.controller.abort();
  void release(doc).catch(() => {}); // Keep the tab so a failed close can be retried.
  doc.viewport.hidden = true;
  if (unlockOwner === doc) closeUnlock();
  if (active === doc) { setSidebar(false); refreshControls(); }
  setStatus(doc, message, true);
}

function makeViewer(doc) {
  doc.view = doc.engine.makePageView(doc.viewport, doc.controller.signal, {
    init() {
      if (doc.controller.signal.aborted) return;
      doc.ready = true;
      if (active === doc) {
        doc.view.zoom(doc.zoom);
        restore(doc);
        refreshControls();
        refreshSidebar();
      }
    },
    page(number) {
      doc.page = number;
      if (active !== doc) return;
      refreshControls();
      const highlighted = ui['sidebar-content'].querySelector('[aria-current="page"]');
      if (highlighted) highlighted.removeAttribute('aria-current');
      ui['sidebar-content'].querySelector(`[data-page="${number}"]`)?.setAttribute('aria-current', 'page');
      if (doc.thumbStart !== doc.engine.thumbnailBatch(number)) {
        doc.thumbStart = doc.engine.thumbnailBatch(number);
        if (!ui.sidebar.hidden && sidebarMode === 'thumbnails') refreshSidebar();
      }
      if (doc.displayed) persist(doc);
    },
    scale(scale, preset) {
      doc.scale = scale;
      if (!doc.saved) doc.zoom = preset || String(scale);
      if (active === doc) refreshControls();
    },
    mode(value) {
      doc.mode = value;
      if (active === doc) refreshControls();
    },
    rendered(number, error) {
      if (error) {
        if (active === doc && number === doc.page) setStatus(doc, '此页无法显示；可尝试其他页或重新打开。', true);
      } else if (number === doc.page) {
        if (doc.state === 'reading' && doc.message) setStatus(doc, '');
        doc.displayed = true;
        persist(doc);
      }
    },
    matches(query, { current, total }, missing) {
      if (!query || query !== doc.query) return;
      if (total) {
        doc.textCheck = null;
        setMatch(doc, `${current} / ${total} 处`);
      } else if (missing) {
        void describeNoMatches(doc, query);
      }
    },
  });
  doc.view.attach(doc.pdf);
}

function loadIdentity(doc) {
  const { signal } = doc.controller;
  void doc.file.identity(signal).then(id => {
    if (signal.aborted || doc.keepHistory === false) return;
    doc.id = id;
    if (!doc.interacted) doc.saved = doc.kind === 'markdown'
      ? positions.loadMarkdownPosition(id) : positions.loadPosition(id);
    if (doc.saved) restore(doc);
    else persist(doc);
  }).catch(error => {
    if (!signal.aborted && error.name === 'NotReadableError') fail(doc, '文件不可读或已被替换。请重新打开。');
  });
}

async function loadMarkdown(doc) {
  const { signal } = doc.controller;
  const [{ decodeMarkdown, makeMarkdownView }, history, bytes] = await Promise.all([
    import('./markdown-view.js'), import('./positions.js'), readWhole(doc.file, signal),
  ]);
  if (signal.aborted) return;
  positions = history;
  doc.view = makeMarkdownView(doc.viewport, decodeMarkdown(bytes),
    nativeReader ? () => nativeReader.select('image') : selectBrowserImage, signal, () => {
      doc.interacted = true;
      doc.saved = null;
    });
  doc.viewport.addEventListener('scroll', () => captureScroll(doc), { passive: true, signal });
  signal.addEventListener('abort', () => clearTimeout(doc.scrollSave), { once: true });
  doc.state = 'reading';
  doc.ready = doc.displayed = true;
  doc.view.zoom(doc.zoom);
  setStatus(doc, '');
  if (active === doc) {
    refreshControls();
    refreshSidebar();
  }
  loadIdentity(doc);
}

async function load(doc) {
  doc.state = 'loading';
  const markdown = doc.kind === 'markdown';
  setStatus(doc, markdown ? '正在打开 Markdown…' : '正在打开 PDF…');
  const file = doc.file;
  const { signal } = doc.controller;
  try {
    if (markdown) { await loadMarkdown(doc); return; }
    const [pdfEngine, history, navigation] = await Promise.all([
      (engine ??= import('./pdf-session.js')),
      import('./positions.js'),
      import('./sidebar.js'),
    ]);
    if (signal.aborted) return;
    positions = history;
    doc.engine = { ...pdfEngine, ...navigation };
    if (!desktop) loadIdentity(doc);
    const pdf = await pdfEngine.openPdf(file, signal, (submit, reason) => {
      if (signal.aborted) return;
      doc.passwordRequest = { submit, reason };
      showUnlock(doc);
    }, message => fail(doc, message));
    if (signal.aborted) return;
    doc.pdf = pdf;
    doc.passwordRequest = null;
    if (unlockOwner === doc) closeUnlock();
    if (doc.pdf.numPages > 20000) { fail(doc, '文件超过本阅读器的 20,000 页限制。'); return; }
    if (desktop) loadIdentity(doc);
    await doc.pdf.getPage(1);
    if (signal.aborted) return;
    doc.state = 'reading';
    if (active === doc) makeViewer(doc);
  } catch (error) {
    const invalid = markdown ? '无法打开 Markdown。' : '无法打开 PDF：文件损坏、加密格式不支持或解析未完成。';
    fail(doc, error.code ? fileError(error) : error.name === 'NotReadableError' ? '文件不可读或已被替换。请重新打开。' : invalid);
  }
}

function activate(doc, focus = false) {
  if (active && active !== doc) {
    captureScroll(active);
    if (active.kind === 'markdown') persist(active);
    active.viewport.hidden = true;
    active.view?.suspend();
    active.tab.setAttribute('aria-selected', 'false');
    active.tab.tabIndex = -1;
  }
  active = doc;
  if (doc) {
    doc.tab.setAttribute('aria-selected', 'true');
    doc.tab.tabIndex = 0;
    doc.viewport.hidden = doc.closing || doc.state === 'error';
    ui.query.value = doc.query;
    ui.matches.textContent = doc.matchStatus;
    if (!doc.closing) {
      if (doc.state === 'pending') void load(doc);
      else if (doc.kind === 'pdf' && doc.state === 'reading' && !doc.view) makeViewer(doc);
    }
    if (doc.ready) {
      if (doc.zoom.startsWith('page-')) doc.view.zoom(doc.zoom);
      if (doc.kind === 'markdown') doc.viewport.scrollTop = doc.scroll;
      restore(doc);
      doc.view.resume();
    }
    notice(doc.message, doc.error);
    doc.tab.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    if (focus) doc.tab.focus();
    showUnlock(doc);
  }
  if (!doc?.ready) setSidebar(false);
  else refreshSidebar();
  refreshControls();
}

function release(doc) {
  doc.release ??= doc.file.close().catch(error => {
    doc.release = undefined;
    throw error;
  });
  return doc.release;
}

async function closeDocument(doc) {
  if (!doc || doc.closing || !documents.includes(doc)) return;
  captureScroll(doc);
  doc.closing = true;
  if (active === doc) sidebarJob?.abort();
  if (unlockOwner === doc) closeUnlock();
  if (!doc.saved) persist(doc);
  doc.view?.close();
  doc.controller.abort();
  doc.pdf = doc.view = doc.passwordRequest = null;
  doc.ready = false;
  doc.viewport.hidden = true;
  if (desktop) {
    setStatus(doc, '正在释放文件访问权限…');
    if (active === doc) { setSidebar(false); refreshControls(); }
  }
  try {
    await release(doc);
  } catch (error) {
    doc.closing = false;
    doc.state = 'error';
    setStatus(doc, fileError(error), true);
    return;
  }
  const index = documents.indexOf(doc);
  const wasActive = active === doc;
  doc.viewport.remove();
  doc.tab.parentElement.remove();
  documents.splice(index, 1);
  if (wasActive) {
    active = null;
    const next = documents[Math.min(index, documents.length - 1)];
    activate(next, true);
    if (!next) { notice(); ui.open.focus(); }
  }
}

function openFiles(files) {
  const errors = [];
  let selected;
  for (const file of files) {
    const kind = /\.pdf$/i.test(file.name) ? 'pdf' : /\.(md|markdown)$/i.test(file.name) ? 'markdown' : null;
    if (!kind || file.size === 0 || file.size > documentLimits[kind] || documents.length >= maxFiles) {
      errors.push(documents.length >= maxFiles ? '最多打开 12 份文档。' : !kind ? '请选择 PDF、.md 或 .markdown 文件。'
        : kind === 'pdf' ? '请选择非空且不超过 256 MiB 的 PDF 文件。' : '请选择非空且不超过 2 MiB 的 Markdown 文件。');
      void file.close().catch(error => notice(fileError(error), true));
      continue;
    }
    const id = `doc-${++sequence}`;
    const doc = {
      file, kind, name: file.name, controller: new AbortController(),
      state: 'pending', page: 1, scroll: 0, ratio: 0, mode: 'continuous', scale: 1, zoom: kind === 'pdf' ? 'page-width' : '1', query: '', matchStatus: '', message: '',
    };
    const pair = document.createElement('div');
    pair.className = 'tab-pair';
    pair.setAttribute('role', 'presentation');
    doc.tab = button(file.name, file.name, () => activate(doc));
    doc.tab.id = `${id}-tab`;
    doc.tab.setAttribute('role', 'tab');
    doc.tab.setAttribute('aria-controls', id);
    doc.tab.setAttribute('aria-selected', 'false');
    doc.tab.tabIndex = -1;
    doc.tab.title = file.name;
    pair.dataset.kind = kind;
    const close = button('×', `关闭 ${file.name}`, () => closeDocument(doc));
    close.className = 'close';
    pair.append(doc.tab, close);
    ui.tabs.append(pair);
    doc.viewport = document.createElement('div');
    doc.viewport.id = id;
    doc.viewport.className = 'viewport';
    doc.viewport.setAttribute('role', 'tabpanel');
    doc.viewport.setAttribute('aria-labelledby', doc.tab.id);
    doc.viewport.tabIndex = 0;
    doc.viewport.hidden = true;
    const interacted = () => { doc.interacted = true; doc.saved = null; };
    for (const type of ['wheel', 'pointerdown', 'touchstart']) {
      doc.viewport.addEventListener(type, interacted, { passive: true, signal: doc.controller.signal });
    }
    doc.viewport.addEventListener('keydown', event => {
      if (!event.ctrlKey && !event.metaKey && !event.altKey &&
          ['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', ' '].includes(event.key) &&
          !event.target.closest?.('input, textarea, select, button, a, [contenteditable]')) interacted();
    }, { signal: doc.controller.signal });
    if (kind === 'pdf') {
      const pages = document.createElement('div');
      pages.className = 'pdfViewer';
      doc.viewport.append(pages);
    }
    ui.stage.append(doc.viewport);
    documents.push(doc);
    selected ??= doc;
  }
  if (selected) activate(selected, true);
  if (errors.length) notice([...new Set(errors)].join(' '), true);
}

function navigate(page) {
  if (!active?.ready || active.kind !== 'pdf' || !Number.isInteger(page) || page < 1 || page > active.pdf.numPages) return;
  active.interacted = true;
  active.saved = null;
  active.view.page(page);
  ui.page.value = active.page;
}

function validZoom(value) {
  return zooms.has(value) || (/^\d+(\.\d+)?$/.test(value) && Number(value) >= 0.25 && Number(value) <= 5);
}

function changeZoom(value) {
  if (!active?.ready || !validZoom(value)) return;
  active.interacted = true;
  active.saved = null;
  active.zoom = value;
  active.view.zoom(value);
  captureScroll(active);
  persist(active);
  refreshControls();
}

function stepZoom(direction) {
  if (!active?.ready) return;
  active.interacted = true;
  active.saved = null;
  if (active.kind === 'pdf') active.view.stepZoom(direction);
  else changeZoom(String(Math.max(0.5, Math.min(3, Math.round((Number(active.zoom) + direction * 0.1) * 100) / 100))));
  persist(active);
}

function clearSearch() {
  ui.query.value = '';
  ui['clear-search'].disabled = true;
  if (!active?.ready) return;
  active.query = '';
  active.textCheck = active.lastFind = null;
  active.view.find('');
  setMatch(active, '');
}

function setMatch(doc, value) {
  doc.matchStatus = value;
  if (active === doc) ui.matches.textContent = value;
}

async function describeNoMatches(doc, query) {
  if (doc.textCheck === query) return;
  doc.textCheck = query;
  setMatch(doc, '正在检查文本…');
  try {
    for (let page = 1; page <= doc.pdf.numPages; page++) {
      const { items } = await (await doc.pdf.getPage(page)).getTextContent();
      if (doc.textCheck !== query || doc.controller.signal.aborted) return;
      if (items.some(item => item.str?.trim())) { setMatch(doc, '未找到匹配'); return; }
    }
    setMatch(doc, '无可搜索文本（未运行 OCR）');
  } catch {
    if (doc.textCheck === query && !doc.controller.signal.aborted) setMatch(doc, '无法确认文档文本');
  }
}

function find(previous) {
  if (!active?.ready) return;
  const query = ui.query.value.trim();
  if (!query) return;
  const doc = active;
  doc.interacted = true;
  doc.saved = null;
  if (doc.kind === 'markdown') {
    setMatch(doc, doc.view.find(query, previous));
    return;
  }
  doc.textCheck = null;
  setMatch(doc, '正在搜索…');
  const again = query === doc.lastFind;
  doc.lastFind = doc.query = query;
  doc.view.find(query, previous, again);
}

async function chooseFile() {
  if (!desktop) { ui.files.click(); return; }
  if (selecting) return;
  const opener = document.activeElement;
  selecting = true;
  try {
    const source = await nativeReader.select();
    if (source) await acceptFiles([source]);
    else if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
  } catch (error) { notice(fileError(error), true); }
  finally { selecting = false; }
}

async function acceptFiles(files) {
  const failed = active?.state === 'error' ? active : null;
  if (files.length && failed) {
    await closeDocument(failed);
    if (documents.includes(failed)) {
      await Promise.allSettled(files.map(file => file.close()));
      return;
    }
  }
  openFiles(files);
}
ui.open.addEventListener('click', chooseFile);
ui['open-empty'].addEventListener('click', chooseFile);
ui.reopen.addEventListener('click', chooseFile);
if (desktop) {
  let lastFocus;
  document.addEventListener('focusin', event => {
    if (!ui.unlock.contains(event.target)) lastFocus = event.target;
  });
  window.addEventListener('clasho-reader-focus', () => {
    if (ui.unlock.open) return;
    const target = lastFocus?.isConnected && !lastFocus.matches(':disabled') && lastFocus.getClientRects().length
      ? lastFocus : ui.open;
    target.focus();
  });
  document.addEventListener('keydown', event => {
    if (event.key !== 'Tab' || event.defaultPrevented || event.ctrlKey || event.altKey || ui.unlock.open) return;
    const stops = [...document.querySelectorAll('button, input, select, textarea, a[href], [tabindex]')]
      .filter(node => node.tabIndex >= 0 && !node.matches(':disabled') && node.getClientRects().length);
    const first = stops[0];
    const last = stops.at(-1);
    if (!first) return;
    const focused = document.activeElement;
    if (!stops.includes(focused) || focused === (event.shiftKey ? first : last)) {
      event.preventDefault();
      (event.shiftKey ? last : first).focus();
    }
  });
  window.addEventListener('reader-drop', event => {
    const { opened, rejected, overflow } = event.detail;
    openFiles(opened.map(nativeReader.fromGrant));
    const errors = [...new Set(rejected.map(fileError))];
    if (overflow) errors.push(`另有 ${overflow} 项未处理。`);
    if (errors.length) notice(errors.join(' '), true);
  });
  globalThis.clashoReaderStart = async () => {
    const response = await fetch('/__reader/ready', { method: 'POST', mode: 'same-origin', credentials: 'omit', redirect: 'error', referrerPolicy: 'same-origin' });
    if (!response.ok) throw new Error('Reader mount acknowledgment rejected');
  };
} else {
  ui.files.addEventListener('change', () => {
    const files = [...ui.files.files].map(browserFile);
    ui.files.value = '';
    void acceptFiles(files);
  });
  window.addEventListener('dragover', event => {
    event.preventDefault();
    if (event.dataTransfer?.types.includes('Files')) ui['drop-area'].classList.add('dragging');
  });
  window.addEventListener('dragleave', event => { if (!event.relatedTarget) ui['drop-area'].classList.remove('dragging'); });
  window.addEventListener('drop', event => {
    event.preventDefault();
    ui['drop-area'].classList.remove('dragging');
    if (event.dataTransfer?.files.length) openFiles([...event.dataTransfer.files].map(browserFile));
  });
}
window.addEventListener('pagehide', () => {
  if (active?.kind !== 'markdown') return;
  captureScroll(active);
  persist(active);
});
window.addEventListener('keydown', event => {
  if (event.defaultPrevented || event.altKey || ui.unlock.open) return;
  if (event.ctrlKey || event.metaKey) {
    const key = event.key.toLowerCase();
    if (key === 'o' && desktop) { event.preventDefault(); void chooseFile(); }
    else if (key === 'w' && active && desktop) { event.preventDefault(); void closeDocument(active); }
    else if (key === 'f' && active?.ready) { event.preventDefault(); ui.query.focus(); }
    else if (active?.ready && !event.target.closest?.('input, textarea, select, [contenteditable]')) {
      if (['+', '=', '-'].includes(key)) { event.preventDefault(); stepZoom(key === '-' ? -1 : 1); }
      else if (key === '0') { event.preventDefault(); changeZoom(active.kind === 'pdf' ? 'page-width' : '1'); }
    }
  } else if (event.key === 'Escape') {
    if (ui.query.value || document.activeElement === ui.query) { event.preventDefault(); clearSearch(); active?.viewport.focus(); }
    else if (!ui.sidebar.hidden) { event.preventDefault(); setSidebar(false); ui['sidebar-toggle'].focus(); }
  } else if (active?.ready && !event.shiftKey && event.target.closest?.('.viewport') && !event.target.closest?.('input, textarea, select, [contenteditable]')) {
    const key = event.key;
    if (active.kind === 'pdf' && ['ArrowLeft', 'ArrowRight', 'Home', 'End', 'r', 'R'].includes(key)) {
      event.preventDefault();
      if (key === 'Home') navigate(1);
      else if (key === 'End') navigate(active.pdf.numPages);
      else if (key.toLowerCase() === 'r') active.view.rotate();
      else navigate(active.page + (key === 'ArrowRight' ? 1 : -1));
    } else if (key === 'PageDown' || key === 'PageUp') {
      event.preventDefault();
      const direction = key === 'PageDown' ? 1 : -1;
      if (active.kind === 'pdf' && active.mode === 'page') navigate(active.page + direction);
      else active.viewport.scrollBy({ top: direction * active.viewport.clientHeight * 0.9 });
    }
  }
});
ui.previous.addEventListener('click', () => navigate(active.page - 1));
ui.next.addEventListener('click', () => navigate(active.page + 1));
ui['page-form'].addEventListener('submit', event => { event.preventDefault(); navigate(ui.page.valueAsNumber); });
ui.page.addEventListener('blur', () => { if (active?.ready && active.kind === 'pdf') ui.page.value = active.page; });
ui.zoom.addEventListener('change', () => changeZoom(ui.zoom.value));
ui['zoom-in'].addEventListener('click', () => stepZoom(1));
ui['zoom-out'].addEventListener('click', () => stepZoom(-1));
ui.rotation.addEventListener('click', () => { if (active?.ready && active.kind === 'pdf') active.view.rotate(); });
ui['view-mode'].addEventListener('change', () => {
  if (active?.ready && active.kind === 'pdf') active.view.mode(ui['view-mode'].value);
});
ui['sidebar-toggle'].addEventListener('click', () => setSidebar(ui.sidebar.hidden));
ui['sidebar-close'].addEventListener('click', () => { setSidebar(false); ui['sidebar-toggle'].focus(); });
function selectSidebarMode(mode) {
  sidebarMode = mode;
  ui['outline-toggle'].setAttribute('aria-pressed', String(mode === 'outline'));
  ui['thumbnails-toggle'].setAttribute('aria-pressed', String(mode === 'thumbnails'));
  refreshSidebar();
}
ui['outline-toggle'].addEventListener('click', () => selectSidebarMode('outline'));
ui['thumbnails-toggle'].addEventListener('click', () => selectSidebarMode('thumbnails'));
ui.search.addEventListener('submit', event => { event.preventDefault(); find(false); });
ui['find-previous'].addEventListener('click', () => find(true));
ui['clear-search'].addEventListener('click', () => { clearSearch(); ui.query.focus(); });
ui.query.addEventListener('keydown', event => {
  if (event.key === 'Enter' && event.shiftKey) { event.preventDefault(); find(true); }
});
ui.query.addEventListener('input', () => {
  if (!active?.ready) return;
  active.query = ui.query.value.trim();
  ui['clear-search'].disabled = !ui.query.value;
  active.textCheck = active.lastFind = null;
  active.view.find('');
  setMatch(active, '');
});
ui['unlock-form'].addEventListener('submit', event => {
  event.preventDefault();
  if (!unlockOwner?.passwordRequest) return;
  const { submit } = unlockOwner.passwordRequest;
  unlockOwner.passwordRequest = null;
  const password = ui.password.value;
  closeUnlock();
  submit(password);
});
ui['cancel-unlock'].addEventListener('click', () => closeDocument(unlockOwner));
ui.unlock.addEventListener('cancel', event => { event.preventDefault(); closeDocument(unlockOwner); });
ui.forget.addEventListener('click', async () => {
  const history = positions ?? await import('./positions.js');
  if (!history.clearPositions()) { notice('无法清空阅读位置：本地存储不可用。', true); return; }
  for (const doc of documents) {
    doc.saved = null;
    doc.id = null;
    doc.keepHistory = false;
  }
  notice('已清空阅读位置。');
});
ui.tabs.addEventListener('keydown', event => {
  const doc = documents.find(item => item.tab === event.target);
  if (!doc) return;
  const index = documents.indexOf(doc);
  let next;
  if (event.key === 'ArrowRight') next = (index + 1) % documents.length;
  else if (event.key === 'ArrowLeft') next = (index + documents.length - 1) % documents.length;
  else if (event.key === 'Home') next = 0;
  else if (event.key === 'End') next = documents.length - 1;
  else if (event.key === 'Delete') { event.preventDefault(); closeDocument(doc); return; }
  else return;
  event.preventDefault();
  activate(documents[next], true);
});
