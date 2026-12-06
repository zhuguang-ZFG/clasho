import { cp, mkdir } from 'node:fs/promises';

const root = new URL('../', import.meta.url);
const target = new URL('dist/pdf-resources/', root);
const pdf = new URL('node_modules/pdfjs-dist/', root);
const wasm = new URL('wasm/', target);
await mkdir(wasm, { recursive: true });
await Promise.all([
  ...['cmaps', 'iccs', 'standard_fonts'].map(name => cp(new URL(name, pdf), new URL(name, target), { recursive: true })),
  cp(new URL('wasm/', pdf), wasm, { recursive: true, filter: name => !/quickjs-eval\./.test(name) }),
  cp(new URL('LICENSE', pdf), new URL('LICENSE.pdfjs', target)),
  cp(new URL('node_modules/@noble/hashes/LICENSE', root), new URL('LICENSE.noble-hashes', target)),
]);
