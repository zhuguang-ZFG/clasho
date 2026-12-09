import { sha256 } from '@noble/hashes/sha2.js';
import { bytesToHex } from '@noble/hashes/utils.js';

const storageKey = 'clasho.reader.positions.v2';
const legacyKey = 'clasho.reader.positions.v1';
const limit = 100;
const entries = new Map();

function validZoom(value) {
  return typeof value === 'string' && value.length > 0 && value.length <= 32;
}

function parseIdentity(id) {
  if (typeof id !== 'string') return null;
  const native = /^(\d+):([A-Za-z0-9_-]{1,128})$/.exec(id);
  if (native) {
    const version = Number(native[1]);
    return Number.isSafeInteger(version) ? { index: native[2], version } : null;
  }
  return /^[0-9a-f]{64}$/.test(id) ? { index: id, version: 1 } : null;
}

function keyOf(entry) {
  return `${entry.version}\0${entry.index}\0${entry.kind}`;
}

function validEntry(entry) {
  if (!entry || entry.schemaVersion !== 2 || typeof entry.index !== 'string'
    || !entry.index || entry.index.length > 128 || !/^[A-Za-z0-9_-]+$/.test(entry.index)
    || !Number.isSafeInteger(entry.version) || entry.version < 0 || !validZoom(entry.zoom)) return null;
  if (entry.kind === 'pdf') {
    const page = entry.position?.page;
    return Number.isSafeInteger(page) && page >= 1
      ? { index: entry.index, version: entry.version, kind: 'pdf', position: { page }, zoom: entry.zoom }
      : null;
  }
  if (entry.kind === 'markdown') {
    const scrollRatio = entry.position?.scrollRatio;
    return Number.isFinite(scrollRatio) && scrollRatio >= 0 && scrollRatio <= 1
      ? { index: entry.index, version: entry.version, kind: 'markdown', position: { scrollRatio }, zoom: entry.zoom }
      : null;
  }
  return null;
}

function insert(entry) {
  const key = keyOf(entry);
  const old = entries.get(key);
  if (old && old.zoom === entry.zoom && old.position.page === entry.position.page
    && old.position.scrollRatio === entry.position.scrollRatio) return false;
  entries.delete(key);
  entries.set(key, entry);
  if (entries.size > limit) entries.delete(entries.keys().next().value);
  return true;
}

function persist() {
  const value = JSON.stringify(Array.from(entries.values(),
    entry => ({ schemaVersion: 2, index: entry.index, version: entry.version, kind: entry.kind, position: entry.position, zoom: entry.zoom })));
  try {
    localStorage.setItem(storageKey, value);
    localStorage.removeItem(legacyKey);
    return true;
  } catch {
    return false;
  }
}

function loadV2(raw) {
  try {
    const saved = JSON.parse(raw);
    if (!Array.isArray(saved)) return;
    for (const candidate of saved.slice(-limit)) {
      const entry = validEntry(candidate);
      if (entry) insert(entry);
    }
  } catch { /* Storage may be unavailable in a private or restricted context. */ }
}

function migrateLegacy() {
  let saved;
  try { saved = JSON.parse(localStorage.getItem(legacyKey) ?? '[]'); }
  catch { return; }
  if (!Array.isArray(saved)) return;
  let migrated = false;
  for (const item of saved.slice(-limit)) {
    if (!Array.isArray(item) || item.length !== 3) continue;
    const [id, page, zoom] = item;
    if (typeof id !== 'string' || id.startsWith('md:') || !Number.isSafeInteger(page) || page < 1 || !validZoom(zoom)) continue;
    const identity = parseIdentity(id);
    if (!identity) continue;
    migrated = insert({ ...identity, kind: 'pdf', position: { page }, zoom }) || migrated;
  }
  if (migrated) persist();
}

try {
  const stored = localStorage.getItem(storageKey);
  if (stored === null) migrateLegacy();
  else loadV2(stored);
} catch { /* Storage may be unavailable in a private or restricted context. */ }

export async function browserIdentity(file, signal) {
  const hash = sha256.create().update(new TextEncoder().encode(`${file.name}\0`));
  const reader = file.stream().getReader();
  const cancel = () => { void reader.cancel().catch(() => {}); };
  signal.addEventListener('abort', cancel, { once: true });
  try {
    signal.throwIfAborted();
    for (;;) {
      const { value, done } = await reader.read();
      signal.throwIfAborted();
      if (done) return bytesToHex(hash.digest());
      hash.update(value);
    }
  } finally {
    signal.removeEventListener('abort', cancel);
    reader.releaseLock();
    hash.destroy();
  }
}

export function scrollRatio(scrollTop, scrollHeight, clientHeight) {
  const range = scrollHeight - clientHeight;
  if (!Number.isFinite(scrollTop) || !Number.isFinite(range) || range <= 0) return 0;
  return Math.min(1, Math.max(0, scrollTop / range));
}

export function scrollTopForRatio(ratio, scrollHeight, clientHeight) {
  const range = scrollHeight - clientHeight;
  if (!Number.isFinite(ratio) || !Number.isFinite(range) || range <= 0) return 0;
  return Math.min(1, Math.max(0, ratio)) * range;
}

export function loadPosition(id) {
  const identity = parseIdentity(id);
  if (!identity) return;
  const entry = entries.get(keyOf({ ...identity, kind: 'pdf' }));
  return entry && { page: entry.position.page, zoom: entry.zoom };
}

export function loadMarkdownPosition(id) {
  const identity = parseIdentity(id);
  if (!identity) return;
  const entry = entries.get(keyOf({ ...identity, kind: 'markdown' }));
  return entry && { scrollRatio: entry.position.scrollRatio, zoom: entry.zoom };
}

export function savePosition(id, page, zoom) {
  const identity = parseIdentity(id);
  if (identity && Number.isSafeInteger(page) && page >= 1 && validZoom(zoom)) {
    if (insert({ ...identity, kind: 'pdf', position: { page }, zoom })) persist();
  }
}

export function saveMarkdownPosition(id, ratio, zoom) {
  const identity = parseIdentity(id);
  if (identity && Number.isFinite(ratio) && ratio >= 0 && ratio <= 1 && validZoom(zoom)) {
    if (insert({ ...identity, kind: 'markdown', position: { scrollRatio: ratio }, zoom })) persist();
  }
}

export function clearPositions() {
  try {
    localStorage.removeItem(storageKey);
    localStorage.removeItem(legacyKey);
  } catch { return false; }
  entries.clear();
  return true;
}
