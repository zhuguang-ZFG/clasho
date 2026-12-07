import { Marked } from 'marked';
import footnote from 'marked-footnote';
import DOMPurify from 'dompurify';
import hljs from 'highlight.js/lib/common';
import { bindImage } from './markdown-image.js';
import './markdown.css';

const sanitizeOptions = {
  RETURN_DOM_FRAGMENT: true,
  ALLOWED_TAGS: ['a', 'p', 'br', 'hr', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'ul', 'ol', 'li', 'blockquote', 'em', 'strong', 'del', 's', 'table', 'thead', 'tbody', 'tr', 'th', 'td', 'pre', 'code', 'span', 'input', 'sup', 'section'],
  ALLOWED_ATTR: ['href', 'id', 'class', 'title', 'type', 'checked', 'disabled', 'start', 'align', 'aria-label', 'aria-describedby', 'data-md-image'],
  ALLOW_DATA_ATTR: false,
  ADD_URI_SAFE_ATTR: ['data-md-image', 'type', 'start', 'align'],
  ALLOWED_URI_REGEXP: /^#/,
};
const escapes = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };
const escape = text => text.replace(/[&<>"']/g, char => escapes[char]);
const titleHeadings = 'h1,h2,h3,h4,h5,h6';

function localReference(href) {
  return href && !/^[#\s/\\]|:|[\u0000-\u001f\u007f]/.test(href) ? href : '';
}

function render(source, prefix) {
  const images = [];
  const compiler = new Marked({ gfm: true, async: false });
  compiler.use(footnote({ prefixId: `${prefix}-fn-`, description: '脚注', headingClass: '', backRefLabel: '返回脚注引用' }), {
    renderer: {
      html({ text }) { return escape(text); },
      link({ href, tokens }) {
        const label = this.parser.parseInline(tokens);
        return href.startsWith('#')
          ? `<a href="${escape(href)}">${label}</a>`
          : `<span class="md-reference" title="${escape(href)}">${label}</span>`;
      },
      image({ href, text }) {
        const index = images.push(localReference(href)) - 1;
        return `<span data-md-image="${index}">${escape(text || '图片')}</span>`;
      },
      code({ text, lang }) {
        const language = lang?.trim().split(/\s+/, 1)[0]?.toLowerCase();
        // Unknown and very large code fences remain readable without autodetection.
        const value = text.length <= 32_768 && /^[a-z][a-z0-9.+_-]{0,31}$/.test(language ?? '') && hljs.getLanguage(language)
          ? hljs.highlight(text, { language, ignoreIllegals: true }).value : escape(text);
        return `<pre><code>${value}\n</code></pre>\n`;
      },
      checkbox({ checked }) { return `<input type="checkbox" disabled${checked ? ' checked' : ''}>`; },
    },
  });
  const fragment = DOMPurify.sanitize(compiler.parse(source), sanitizeOptions);
  const headingTargets = new Map();
  const nextSuffix = new Map();
  const outline = [];
  for (const heading of fragment.querySelectorAll(titleHeadings)) {
    const label = heading.textContent.trim();
    if (!label) continue;
    const base = label.toLowerCase().replace(/[^\p{L}\p{N}\p{M}\s_-]/gu, '').replace(/ /g, '-') || 'section';
    let anchor = base;
    let suffix = nextSuffix.get(base) ?? 1;
    while (headingTargets.has(anchor)) anchor = `${base}-${suffix++}`;
    nextSuffix.set(base, suffix);
    headingTargets.set(anchor, heading);
    outline.push({ label, depth: Number(heading.tagName[1]), target: heading });
  }
  const idTargets = new Map([...fragment.querySelectorAll('[id]')].map(node => [node.id, node]));
  for (const table of fragment.querySelectorAll('table')) {
    const scroll = document.createElement('div');
    scroll.className = 'md-table-scroll';
    table.replaceWith(scroll);
    scroll.append(table);
  }
  return { fragment, outline, headingTargets, idTargets, images };
}

export function decodeMarkdown(bytes) {
  const encoding = bytes[0] === 0xff && bytes[1] === 0xfe ? 'utf-16le'
    : bytes[0] === 0xfe && bytes[1] === 0xff ? 'utf-16be' : 'utf-8';
  try {
    const text = new TextDecoder(encoding, { fatal: true }).decode(bytes);
    if (!text.includes('\0')) return text;
  } catch { /* Non-text input must not render as replacement characters. */ }
  throw Object.assign(new Error('Unsupported Markdown encoding'), { code: 'markdown_encoding' });
}

const highlightKey = 'clasho-md-match';
const currentKey = 'clasho-md-current';
const maxMatches = 10000;
const surroundingBlock = 'p,h1,h2,h3,h4,h5,h6,li,pre,td,th,blockquote';

function textIndex(article) {
  const chunks = [];
  const nodes = [];
  const walker = document.createTreeWalker(article, NodeFilter.SHOW_TEXT);
  let position = 0;
  let previousBlock;
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const parent = node.parentElement;
    if (!node.length || parent.closest('.md-image-slot button,.md-image-status')) continue;
    const block = parent.closest(surroundingBlock);
    if (position && previousBlock !== block) {
      chunks.push('\n');
      position++;
    }
    chunks.push(node.data);
    nodes.push({ node, start: position, end: position += node.length });
    previousBlock = block;
  }
  return { text: chunks.join(''), nodes };
}

function matches(index, query) {
  const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'giu');
  const { text, nodes } = index;
  const ranges = [];
  let first = 0;
  for (const match of text.matchAll(pattern)) {
    if (ranges.length === maxMatches) return { ranges, capped: true };
    const begin = match.index;
    const end = begin + match[0].length;
    while (nodes[first].end <= begin) first++;
    let last = first;
    while (nodes[last].end < end) last++;
    const range = document.createRange();
    range.setStart(nodes[first].node, begin - nodes[first].start);
    range.setEnd(nodes[last].node, end - nodes[last].start);
    ranges.push(range);
  }
  return { ranges, capped: false };
}

export function makeMarkdownView(viewport, source, selectImage, signal, onNavigate) {
  const { fragment, outline, headingTargets, idTargets, images } = render(source, viewport.id);
  const article = document.createElement('article');
  article.className = 'markdown-body';
  let index;
  let query = '';
  let ranges = [];
  let current = -1;
  let capped = false;
  let visible = !viewport.hidden;
  function showHighlights() {
    if (!visible || !globalThis.Highlight) return;
    if (ranges.length) {
      CSS.highlights.set(highlightKey, new Highlight(...ranges));
      CSS.highlights.set(currentKey, new Highlight(ranges[current]));
    } else clearHighlights();
  }
  function clearHighlights() {
    CSS.highlights?.delete(highlightKey);
    CSS.highlights?.delete(currentKey);
  }
  function jump(target) {
    onNavigate();
    target.tabIndex = -1;
    target.focus({ preventScroll: true });
    target.scrollIntoView({ block: 'start' });
  }
  for (const link of fragment.querySelectorAll('a[href]')) {
    const hash = link.getAttribute('href').slice(1);
    let anchor = hash;
    try { anchor = decodeURIComponent(hash); } catch { /* Leave a literal malformed fragment untouched. */ }
    const target = idTargets.get(hash) ?? headingTargets.get(anchor);
    link.removeAttribute('href');
    if (!target) continue;
    link.setAttribute('role', 'link');
    link.tabIndex = 0;
    link.addEventListener('click', () => jump(target), { signal });
    link.addEventListener('keydown', event => {
      if (event.key === 'Enter') { event.preventDefault(); jump(target); }
    }, { signal });
  }
  for (const slot of fragment.querySelectorAll('[data-md-image]')) {
    const destination = images[Number(slot.dataset.mdImage)];
    slot.removeAttribute('data-md-image');
    const link = slot.closest('a[role="link"]');
    if (link) link.replaceWith(...link.childNodes);
    bindImage(slot, destination, selectImage, signal);
  }
  article.append(fragment);
  viewport.append(article);
  return {
    outline,
    jump,
    find(value, previous) {
      if (!value) {
        query = '';
        ranges = [];
        showHighlights();
        return null;
      }
      if (value !== query) {
        query = value;
        index ??= textIndex(article);
        ({ ranges, capped } = matches(index, value));
        current = previous ? ranges.length - 1 : 0;
      } else if (ranges.length) current = (current + ranges.length + (previous ? -1 : 1)) % ranges.length;
      showHighlights();
      if (!ranges.length) return '未找到匹配';
      const range = ranges[current];
      viewport.scrollTop += range.getBoundingClientRect().top - viewport.getBoundingClientRect().top - viewport.clientHeight / 4;
      return `${current + 1} / ${ranges.length}${capped ? '+' : ''} 处`;
    },
    zoom(value) { article.style.zoom = value.startsWith('page-') ? '1' : value; },
    resume() { visible = true; showHighlights(); },
    suspend() { visible = false; clearHighlights(); },
    close() {
      if (visible) clearHighlights();
      visible = false;
      article.remove();
    },
  };
}
