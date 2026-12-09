import assert from 'node:assert/strict';
import { mkdtemp, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import test from 'node:test';
import { licenses, manifestName, resourceNotices, verifyManifest, writeManifest } from './reader-manifest.mjs';

const dependencies = Object.keys(licenses).map(name => ({ name, version: '1.0.0', licenseFile: `pdf-resources/${licenses[name]}` }));
const required = [
  'index.html', 'assets/pdf.worker.min-fixture.mjs',
  ...Object.values(licenses).map(name => `pdf-resources/${name}`),
  ...resourceNotices.map(name => `pdf-resources/${name}`),
  'pdf-resources/cmaps/Adobe-GB1-UCS2.bcmap', 'pdf-resources/cmaps/UniGB-UCS2-H.bcmap',
  'pdf-resources/iccs/CGATS001Compat-v2-micro.icc',
  'pdf-resources/standard_fonts/LiberationSans-Regular.ttf',
  'pdf-resources/wasm/openjpeg.wasm', 'pdf-resources/wasm/jbig2.wasm', 'pdf-resources/wasm/qcms_bg.wasm',
];

async function fixture(t) {
  const root = await mkdtemp(join(tmpdir(), 'reader-manifest-'));
  t.after(() => rm(root, { recursive: true, force: true }));
  for (const name of required) {
    await mkdir(dirname(join(root, name)), { recursive: true });
    await writeFile(join(root, name), `fixture:${name}`);
  }
  await writeManifest(root, dependencies, 'desktop');
  return root;
}

test('inventory includes worker, resources and licenses with reproducible hashes', async t => {
  const root = await fixture(t);
  const first = await readFile(join(root, manifestName), 'utf8');
  const result = await writeManifest(root, dependencies, 'desktop');
  assert.equal(await readFile(join(root, manifestName), 'utf8'), first);
  assert.equal(result.assets.length, required.length);
});

test('verification rejects modified, missing and additional packaged bytes', async t => {
  const root = await fixture(t);
  const worker = join(root, 'assets/pdf.worker.min-fixture.mjs');
  await writeFile(worker, 'changed content');
  await assert.rejects(verifyManifest(root, dependencies), /differ/);
  await writeManifest(root, dependencies, 'desktop');
  await rm(worker);
  await assert.rejects(verifyManifest(root, dependencies), /differ/);
  await writeFile(worker, 'restored worker');
  await writeManifest(root, dependencies, 'desktop');
  await writeFile(join(root, 'unexpected.js'), 'extra');
  await assert.rejects(verifyManifest(root, dependencies), /differ/);
});

test('staging refuses missing CMaps, duplicate workers and PDF scripting runtime', async t => {
  const root = await fixture(t);
  const cmap = join(root, 'pdf-resources/cmaps/UniGB-UCS2-H.bcmap');
  await rm(cmap);
  await assert.rejects(writeManifest(root, dependencies, 'desktop'), /Missing reader asset/);
  await writeFile(cmap, 'CMap');
  const second = join(root, 'assets/pdf.worker.min-second.mjs');
  await writeFile(second, 'worker');
  await assert.rejects(writeManifest(root, dependencies, 'desktop'), /exactly one/);
  await rm(second);
  await writeFile(join(root, 'pdf-resources/wasm/quickjs-eval.wasm'), 'runtime');
  await assert.rejects(writeManifest(root, dependencies, 'desktop'), /Unsafe reader asset/);
});

test('verification rejects dependency drift and manifest path traversal', async t => {
  const root = await fixture(t);
  await assert.rejects(verifyManifest(root, [...dependencies, { name: 'unknown', version: '2' }]), /locked inputs/);
  const manifest = JSON.parse(await readFile(join(root, manifestName)));
  manifest.assets[0].path = '../outside';
  await writeFile(join(root, manifestName), JSON.stringify(manifest));
  await assert.rejects(verifyManifest(root, dependencies), /Invalid reader asset/);
});

test('resource staging requires the included font and decoder legal notices', async t => {
  const root = await fixture(t);
  await rm(join(root, 'pdf-resources/standard_fonts/LICENSE_LIBERATION'));
  await assert.rejects(writeManifest(root, dependencies, 'desktop'), /Missing reader asset/);
});
