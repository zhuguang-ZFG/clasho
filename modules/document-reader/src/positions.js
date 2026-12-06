import { sha256 } from '@noble/hashes/sha2.js';
import { bytesToHex } from '@noble/hashes/utils.js';

const storageKey = 'clasho.reader.positions.v1';
const limit = 100;
const entries = new Map();

try {
  const saved = JSON.parse(localStorage.getItem(storageKey) ?? '[]');
  if (Array.isArray(saved)) {
    for (const [id, page, zoom] of saved.slice(-limit)) {
      if (typeof id === 'string' && Number.isSafeInteger(page) && page > 0 && typeof zoom === 'string') {
        entries.set(id, { page, zoom });
      }
    }
  }
} catch { /* Storage may be unavailable in a private or restricted context. */ }

export async function fileIdentity(file, signal) {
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

export function loadPosition(id) { return entries.get(id); }

export function savePosition(id, page, zoom) {
  const old = entries.get(id);
  if (old?.page === page && old.zoom === zoom) return;
  entries.delete(id);
  entries.set(id, { page, zoom });
  if (entries.size > limit) entries.delete(entries.keys().next().value);
  try { localStorage.setItem(storageKey, JSON.stringify(Array.from(entries, ([key, p]) => [key, p.page, p.zoom]))); }
  catch { /* This session can still read without persistent history. */ }
}

export function clearPositions() {
  try { localStorage.removeItem(storageKey); }
  catch { return false; }
  entries.clear();
  return true;
}
