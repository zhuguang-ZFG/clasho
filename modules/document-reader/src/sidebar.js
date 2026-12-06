const batchSize = 8;

function button(text, onClick) {
  const node = document.createElement('button');
  node.type = 'button';
  node.textContent = text;
  node.addEventListener('click', onClick);
  return node;
}

export function renderOutline(items, onNavigate) {
  const root = document.createElement('ul');
  root.className = 'outline';
  const stack = [{ items, list: root, index: 0 }];
  while (stack.length) {
    const frame = stack.at(-1);
    const item = frame.items[frame.index++];
    if (!item) { stack.pop(); continue; }
    const row = document.createElement('li');
    const title = item.title || '未命名书签';
    if (item.dest && !item.url && !item.unsafeUrl && !item.action && !item.attachment) {
      row.append(button(title, () => onNavigate(item.dest)));
    } else {
      row.textContent = title;
    }
    frame.list.append(row);
    if (item.items?.length) {
      const children = document.createElement('ul');
      children.className = 'outline';
      row.append(children);
      stack.push({ items: item.items, list: children, index: 0 });
    }
  }
  return root;
}

export async function renderThumbnails({ panel, pdf, page, start, signal, thumbnail, onPage, onBatch }) {
  const end = Math.min(start + batchSize - 1, pdf.numPages);
  const nav = document.createElement('div');
  nav.className = 'row';
  const earlier = button('上一组', () => onBatch(start - batchSize));
  const later = button('下一组', () => onBatch(start + batchSize));
  earlier.disabled = start === 1;
  later.disabled = end === pdf.numPages;
  nav.append(earlier, `${start}–${end} / ${pdf.numPages}`, later);
  const grid = document.createElement('div');
  grid.className = 'thumbnails';
  panel.replaceChildren(nav, grid);
  const tiles = [];
  for (let number = start; number <= end; number++) {
    const tile = button(`${number}`, () => onPage(number));
    tile.setAttribute('aria-label', `第 ${number} 页`);
    tile.dataset.page = number;
    if (number === page) tile.setAttribute('aria-current', 'page');
    grid.append(tile);
    tiles.push(tile);
  }
  for (let i = 0; i < tiles.length && !signal.aborted; i++) {
    try {
      const pdfPage = await pdf.getPage(start + i);
      if (signal.aborted) return;
      const canvas = document.createElement('canvas');
      canvas.setAttribute('aria-hidden', 'true');
      const task = thumbnail(pdfPage, canvas);
      const cancel = () => task.cancel();
      signal.addEventListener('abort', cancel, { once: true });
      try {
        await task.promise;
        if (!signal.aborted) tiles[i].prepend(canvas);
      } finally {
        signal.removeEventListener('abort', cancel);
      }
    } catch {
      if (signal.aborted) return;
      tiles[i].title = '缩略图不可用；仍可尝试打开该页';
    }
  }
}

export function thumbnailBatch(page) { return Math.floor((page - 1) / batchSize) * batchSize + 1; }
