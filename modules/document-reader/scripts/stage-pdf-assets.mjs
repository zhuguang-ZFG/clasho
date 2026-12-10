import { createHash } from 'node:crypto';
import { cp, mkdir, readFile, readdir, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { licenses, writeManifest } from './reader-manifest.mjs';

const root = new URL('../', import.meta.url);
const target = new URL(`${process.argv[2] ?? 'dist'}/pdf-resources/`, root);
const pdf = new URL('node_modules/pdfjs-dist/', root);
const wasm = new URL('wasm/', target);
await mkdir(wasm, { recursive: true });
await Promise.all([
  ...['cmaps', 'iccs', 'standard_fonts'].map(name => cp(new URL(name, pdf), new URL(name, target), { recursive: true })),
  cp(new URL('wasm/', pdf), wasm, { recursive: true, filter: name => !/quickjs-eval\./.test(name) }),
  cp(new URL('LICENSE', pdf), new URL('LICENSE.pdfjs', target)),
  cp(new URL('node_modules/@noble/hashes/LICENSE', root), new URL('LICENSE.noble-hashes', target)),
  ...['marked', 'dompurify', 'highlight.js', 'image-size'].map(name =>
    cp(new URL(`node_modules/${name}/LICENSE`, root), new URL(`LICENSE.${name}`, target))),
  cp(new URL('scripts/LICENSE.marked-footnote', root), new URL('LICENSE.marked-footnote', target)),
]);

const lock = JSON.parse(await readFile(new URL('package-lock.json', root)));
const packageJson = JSON.parse(await readFile(new URL('package.json', root)));
const dependencies = await Promise.all(Object.entries(licenses).map(async ([name, licenseFile]) => {
  const installed = JSON.parse(await readFile(new URL(`node_modules/${name}/package.json`, root)));
  const locked = lock.packages[`node_modules/${name}`];
  if (installed.version !== locked?.version || packageJson.dependencies[name] !== locked.version ||
      installed.license !== locked.license || !locked.integrity || !locked.resolved) {
    throw new Error(`Reader dependency differs from lock: ${name}`);
  }
  return { name, version: locked.version, license: installed.license,
    source: locked.resolved, integrity: locked.integrity, licenseFile: `pdf-resources/${licenseFile}` };
}));
const output = new URL(`${process.argv[2] ?? 'dist'}/`, root);
const manifest = await writeManifest(fileURLToPath(output), dependencies,
  process.argv[2] === 'dist-desktop' ? 'desktop' : 'browser');
console.log(`Verified ${manifest.assets.length} packaged reader assets and ${dependencies.length} dependency licenses.`);

if (process.argv[2] === 'dist-desktop') {
  const workspace = new URL('../../', root);
  const inputs = [
    'index.html', 'package.json', 'package-lock.json', 'vite.config.js', 'scripts/stage-pdf-assets.mjs',
    'scripts/reader-manifest.mjs',
    'scripts/LICENSE.marked-footnote',
    ...(await readdir(new URL('src/', root))).map(name => `src/${name}`),
  ].map(name => `modules/document-reader/${name}`);
  inputs.push('src/lib/api/nativeReaderFiles.ts');
  const hashes = Object.fromEntries(await Promise.all(inputs.sort().map(async name => [
    name, createHash('sha256').update(await readFile(new URL(name, workspace))).digest('hex'),
  ])));
  await writeFile(new URL('dist-desktop/source-hashes.json', root), JSON.stringify(hashes));
}
