import assert from 'node:assert/strict';
import test from 'node:test';

const storageKey = 'clasho.reader.positions.v2';
const legacyKey = 'clasho.reader.positions.v1';
const nativeIndex = 'A'.repeat(43);
const browserIndex = 'b'.repeat(64);
let moduleId = 0;

function fakeStorage(initial = {}) {
  const values = new Map(Object.entries(initial));
  return {
    getItem(key) { return values.has(key) ? values.get(key) : null; },
    setItem(key, value) { values.set(key, String(value)); },
    removeItem(key) { values.delete(key); },
    read(key) { return this.getItem(key); },
  };
}

async function load(storage) {
  globalThis.localStorage = storage;
  return import(`../src/positions.js?test=${++moduleId}`);
}

test('scroll ratio preserves relative position across viewport sizes', async () => {
  const { scrollRatio, scrollTopForRatio } = await load(fakeStorage());
  assert.equal(scrollRatio(250, 1000, 500), 0.5);
  assert.equal(scrollRatio(999, 1000, 500), 1);
  assert.equal(scrollRatio(-10, 1000, 500), 0);
  assert.equal(scrollRatio(50, 400, 500), 0);
  assert.equal(scrollRatio(Number.NaN, 1000, 500), 0);
  assert.equal(scrollTopForRatio(0.25, 1000, 500), 125);
  assert.equal(scrollTopForRatio(2, 1000, 500), 500);
  assert.equal(scrollTopForRatio(Number.NaN, 1000, 500), 0);
  assert.equal(scrollTopForRatio(0.5, 300, 500), 0);
});

test('markdown history is v2 and round-trips through storage', async () => {
  const storage = fakeStorage();
  const id = `1:${nativeIndex}`;
  const history = await load(storage);
  history.saveMarkdownPosition(id, 0.375, '1.2');
  assert.deepEqual(history.loadMarkdownPosition(id), { scrollRatio: 0.375, zoom: '1.2' });

  const saved = JSON.parse(storage.read(storageKey));
  assert.deepEqual(saved, [{
    schemaVersion: 2,
    index: nativeIndex,
    version: 1,
    kind: 'markdown',
    position: { scrollRatio: 0.375 },
    zoom: '1.2',
  }]);

  const reloaded = await load(storage);
  assert.deepEqual(reloaded.loadMarkdownPosition(id), { scrollRatio: 0.375, zoom: '1.2' });
});

test('legacy entries migrate as PDF only', async () => {
  const storage = fakeStorage({
    [legacyKey]: JSON.stringify([
      [`1:${nativeIndex}`, 7, 'page-width'],
      [`md:${browserIndex}`, 123, '1'],
      [browserIndex, 3, '1.25'],
      ['not-an-identity', 1, '1'],
    ]),
  });
  const history = await load(storage);
  assert.deepEqual(history.loadPosition(`1:${nativeIndex}`), { page: 7, zoom: 'page-width' });
  assert.deepEqual(history.loadPosition(browserIndex), { page: 3, zoom: '1.25' });
  assert.equal(history.loadMarkdownPosition(browserIndex), undefined);
  assert.equal(storage.read(legacyKey), null);
  assert.equal(JSON.parse(storage.read(storageKey)).length, 2);
});

test('clear removes both history formats', async () => {
  const storage = fakeStorage({
    [storageKey]: JSON.stringify([]),
    [legacyKey]: JSON.stringify([[`1:${nativeIndex}`, 2, '1']]),
  });
  const history = await load(storage);
  assert.equal(history.clearPositions(), true);
  assert.equal(storage.read(storageKey), null);
  assert.equal(storage.read(legacyKey), null);
});
