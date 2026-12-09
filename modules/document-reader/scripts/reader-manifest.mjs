import { createHash } from 'node:crypto';
import { lstat, readFile, readdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

export const manifestName = 'reader-manifest.json';
export const licenses = {
  'pdfjs-dist': 'LICENSE.pdfjs',
  '@noble/hashes': 'LICENSE.noble-hashes',
  marked: 'LICENSE.marked',
  'marked-footnote': 'LICENSE.marked-footnote',
  dompurify: 'LICENSE.dompurify',
  'highlight.js': 'LICENSE.highlight.js',
  'image-size': 'LICENSE.image-size',
};
export const resourceNotices = [
  'cmaps/LICENSE', 'iccs/LICENSE', 'standard_fonts/LICENSE_FOXIT', 'standard_fonts/LICENSE_LIBERATION',
  'wasm/LICENSE_JBIG2', 'wasm/LICENSE_OPENJPEG', 'wasm/LICENSE_QCMS',
  'wasm/LICENSE_PDFJS_JBIG2', 'wasm/LICENSE_PDFJS_OPENJPEG', 'wasm/LICENSE_PDFJS_QCMS',
];
const required = [
  'index.html',
  ...Object.values(licenses).map(name => `pdf-resources/${name}`),
  ...resourceNotices.map(name => `pdf-resources/${name}`),
  'pdf-resources/cmaps/Adobe-GB1-UCS2.bcmap',
  'pdf-resources/cmaps/UniGB-UCS2-H.bcmap',
  'pdf-resources/iccs/CGATS001Compat-v2-micro.icc',
  'pdf-resources/standard_fonts/LiberationSans-Regular.ttf',
  'pdf-resources/wasm/openjpeg.wasm',
  'pdf-resources/wasm/jbig2.wasm',
  'pdf-resources/wasm/qcms_bg.wasm',
];
const safePath = path => typeof path === 'string' && path.split('/').every(
  part => /^[a-zA-Z0-9_.-]+$/.test(part) && part !== '.' && part !== '..');
const hash = bytes => createHash('sha256').update(bytes).digest('hex');

async function inventory(directory, prefix = '') {
  const entries = [];
  for (const name of (await readdir(directory)).sort()) {
    const path = `${prefix}${name}`;
    if (!prefix && [manifestName, 'source-hashes.json'].includes(name)) continue;
    if (!safePath(path) || /quickjs/i.test(path)) throw new Error(`Unsafe reader asset: ${path}`);
    const absolute = join(directory, name);
    const info = await lstat(absolute);
    if (info.isDirectory()) entries.push(...await inventory(absolute, `${path}/`));
    else {
      if (!info.isFile() || info.isSymbolicLink()) throw new Error(`Reader asset is not a regular file: ${path}`);
      const bytes = await readFile(absolute);
      entries.push({ path, byteLength: bytes.length, sha256: hash(bytes) });
    }
  }
  return entries;
}

function validateShape(manifest, dependencies) {
  if (manifest.schemaVersion !== 1 || !['browser', 'desktop'].includes(manifest.buildMode) ||
      !Array.isArray(manifest.assets) || !Array.isArray(manifest.dependencies)) {
    throw new Error('Unsupported reader manifest');
  }
  if (JSON.stringify(manifest.dependencies) !== JSON.stringify(dependencies)) {
    throw new Error('Reader dependency manifest does not match locked inputs');
  }
  const paths = new Set();
  for (const asset of manifest.assets) {
    if (!safePath(asset.path) || /quickjs/i.test(asset.path) || paths.has(asset.path) ||
        !Number.isSafeInteger(asset.byteLength) || asset.byteLength <= 0 || !/^[a-f0-9]{64}$/.test(asset.sha256)) {
      throw new Error('Invalid reader asset manifest entry');
    }
    paths.add(asset.path);
  }
  for (const path of required) if (!paths.has(path)) throw new Error(`Missing reader asset: ${path}`);
  if ([...paths].filter(path => /^assets\/pdf\.worker\.min-[\w-]+\.mjs$/.test(path)).length !== 1) {
    throw new Error('Expected exactly one packaged PDF worker');
  }
}

export async function verifyManifest(directory, dependencies) {
  const bytes = await readFile(join(directory, manifestName));
  if (bytes.length > 2 * 1024 * 1024) throw new Error('Reader manifest exceeds size limit');
  const manifest = JSON.parse(bytes);
  validateShape(manifest, dependencies);
  const actual = await inventory(directory);
  if (JSON.stringify(manifest.assets) !== JSON.stringify(actual)) {
    throw new Error('Reader assets differ from packaged manifest');
  }
  return manifest;
}

export async function writeManifest(directory, dependencies, buildMode) {
  const manifest = { schemaVersion: 1, buildMode, dependencies, assets: await inventory(directory) };
  validateShape(manifest, dependencies);
  await writeFile(join(directory, manifestName), `${JSON.stringify(manifest, null, 2)}\n`);
  return verifyManifest(directory, dependencies);
}
