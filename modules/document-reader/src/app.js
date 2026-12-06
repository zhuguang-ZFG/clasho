import './reader.css';

const ui = Object.fromEntries([...document.querySelectorAll('[id]')].map(node => [node.id, node]));
const zooms = new Set([...ui.zoom.options].map(option => option.value));
const documents = [];
const narrow = matchMedia('(max-width: 720px)');
const maxFiles = 12;
const maxSize = 256 * 1024 * 1024;
let engine;
let positions;
let active;
let sidebarJob;
let sidebarMode = 'outline';
let unlockOwner;
let sequence = 0;

function notice(message = '', error = false) {
  ui.notice.textContent = message;
  ui.notice.hidden = !message;
  ui.notice.classList.toggle('error', error);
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
  if (!ready) return;
  ui.page.value = active.page;
  ui.page.max = active.pdf.numPages;
  ui['page-count'].textContent = `/ ${active.pdf.numPages}`;
  ui.previous.disabled = active.page === 1;
  ui.next.disabled = active.page === active.pdf.numPages;
  ui.zoom.value = active.zoom;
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
  const { signal } = (sidebarJob = new AbortController());
  const panel = ui['sidebar-content'];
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
  if (doc.id && !doc.saved && doc.ready && doc.displayed) positions.savePosition(doc.id, doc.page, doc.zoom);
}

function restore(doc) {
  if (!doc.ready || !doc.saved || doc.interacted || active !== doc) return;
  const { page, zoom } = doc.saved;
  doc.saved = null;
  doc.zoom = zooms.has(zoom) ? zoom : 'page-width';
  doc.view.zoom(doc.zoom);
  doc.view.page(Math.min(page, doc.pdf.numPages));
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
  doc.view = doc.pdf = doc.file = doc.passwordRequest = null;
  doc.controller.abort();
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
      if (doc.displayed) persist(doc);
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

async function load(doc) {
  doc.state = 'loading';
  setStatus(doc, '正在打开 PDF…');
  const file = doc.file;
  const { signal } = doc.controller;
  try {
    const [pdfEngine, history, navigation] = await Promise.all([
      (engine ??= import('./pdf-session.js')),
      import('./positions.js'),
      import('./sidebar.js'),
    ]);
    if (signal.aborted) return;
    positions = history;
    doc.engine = { ...pdfEngine, ...navigation };
    // Start rendering before hashing completes; don't move a user who has begun reading.
    void history.fileIdentity(file, signal).then(id => {
      if (signal.aborted || doc.keepHistory === false) return;
      doc.id = id;
      if (!doc.interacted) doc.saved = history.loadPosition(id);
      if (doc.saved) restore(doc);
      else persist(doc);
    }).catch(error => {
      if (!signal.aborted && error.name === 'NotReadableError') fail(doc, '文件不可读或已被替换。请重新打开。');
    });
    doc.pdf = await pdfEngine.openPdf(file, signal, (submit, reason) => {
      doc.passwordRequest = { submit, reason };
      showUnlock(doc);
    }, message => fail(doc, message));
    doc.file = doc.passwordRequest = null;
    if (signal.aborted) return;
    if (unlockOwner === doc) closeUnlock();
    if (doc.pdf.numPages > 20000) { fail(doc, '文件超过本阅读器的 20,000 页限制。'); return; }
    await doc.pdf.getPage(1);
    if (signal.aborted) return;
    doc.state = 'reading';
    if (active === doc) makeViewer(doc);
  } catch (error) {
    fail(doc, error.name === 'NotReadableError' ? '文件不可读或已被替换。请重新打开。' : '无法打开 PDF：文件损坏、加密格式不支持或解析未完成。');
  }
}

function activate(doc, focus = false) {
  if (active && active !== doc) {
    active.viewport.hidden = true;
    active.view?.suspend();
    active.tab.setAttribute('aria-selected', 'false');
    active.tab.tabIndex = -1;
  }
  active = doc;
  if (doc) {
    doc.tab.setAttribute('aria-selected', 'true');
    doc.tab.tabIndex = 0;
    doc.viewport.hidden = doc.state === 'error';
    ui.query.value = doc.query;
    ui.matches.textContent = doc.matchStatus;
    if (doc.state === 'pending') void load(doc);
    else if (doc.state === 'reading' && !doc.view) makeViewer(doc);
    if (doc.ready) {
      if (doc.zoom.startsWith('page-')) doc.view.zoom(doc.zoom);
      restore(doc);
      doc.view.resume();
    }
    notice(doc.message, doc.error);
    if (focus) doc.tab.focus();
    showUnlock(doc);
  }
  if (!doc?.ready) setSidebar(false);
  else refreshSidebar();
  refreshControls();
}

function closeDocument(doc) {
  const index = documents.indexOf(doc);
  if (index < 0) return;
  const wasActive = active === doc;
  if (wasActive) sidebarJob?.abort();
  if (unlockOwner === doc) closeUnlock();
  if (!doc.saved) persist(doc);
  doc.view?.close();
  doc.controller.abort();
  doc.file = doc.pdf = doc.view = doc.passwordRequest = null;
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
    if (!/\.pdf$/i.test(file.name)) { errors.push('仅支持本地 PDF 文件。'); continue; }
    if (file.size === 0 || file.size > maxSize) { errors.push('文件为空或超过 256 MiB。'); continue; }
    if (documents.length >= maxFiles) { errors.push('最多打开 12 份 PDF。'); break; }
    const id = `doc-${++sequence}`;
    const doc = {
      file, name: file.name, controller: new AbortController(),
      state: 'pending', page: 1, zoom: 'page-width', query: '', matchStatus: '', message: '',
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
    const pages = document.createElement('div');
    pages.className = 'pdfViewer';
    doc.viewport.append(pages);
    ui.stage.append(doc.viewport);
    documents.push(doc);
    selected ??= doc;
  }
  if (selected) activate(selected, true);
  if (errors.length) notice([...new Set(errors)].join(' '), true);
}

function navigate(page) {
  if (!active?.ready || !Number.isInteger(page) || page < 1 || page > active.pdf.numPages) return;
  active.interacted = true;
  active.saved = null;
  active.view.page(page);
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
  doc.textCheck = null;
  setMatch(doc, '正在搜索…');
  const again = query === doc.lastFind;
  doc.lastFind = doc.query = query;
  doc.view.find(query, previous, again);
}

ui.open.addEventListener('click', () => ui.files.click());
ui['open-empty'].addEventListener('click', () => ui.files.click());
ui.files.addEventListener('change', () => { openFiles(ui.files.files); ui.files.value = ''; });
window.addEventListener('dragover', event => {
  event.preventDefault();
  if (event.dataTransfer?.types.includes('Files')) ui['drop-area'].classList.add('dragging');
});
window.addEventListener('dragleave', event => { if (!event.relatedTarget) ui['drop-area'].classList.remove('dragging'); });
window.addEventListener('drop', event => {
  event.preventDefault();
  ui['drop-area'].classList.remove('dragging');
  if (event.dataTransfer?.files.length) openFiles(event.dataTransfer.files);
});
ui.previous.addEventListener('click', () => navigate(active.page - 1));
ui.next.addEventListener('click', () => navigate(active.page + 1));
ui['page-form'].addEventListener('submit', event => { event.preventDefault(); navigate(ui.page.valueAsNumber); });
ui.zoom.addEventListener('change', () => {
  if (!active?.ready || !zooms.has(ui.zoom.value)) return;
  active.interacted = true;
  active.saved = null;
  active.zoom = ui.zoom.value;
  active.view.zoom(active.zoom);
  persist(active);
});
ui['sidebar-toggle'].addEventListener('click', () => setSidebar(ui.sidebar.hidden));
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
ui.query.addEventListener('input', () => {
  if (!active?.ready) return;
  active.query = ui.query.value.trim();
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
