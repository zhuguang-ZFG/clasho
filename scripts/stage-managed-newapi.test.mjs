import assert from 'node:assert/strict';
import { mkdtemp, mkdir, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import {
  executableName,
  manifestName,
  patchName,
  requiredLicense,
  sourceArchiveName,
  stageManagedNewApi,
  verifyManagedNewApiStage,
} from './stage-managed-newapi.mjs';

const metadata = {
  version: 'v1.0.0-rc.52',
  sourceCommit: '04dfcbb7128982d78b63a2ecb15f6d20c7305f44',
  license: requiredLicense,
};

function syntheticPeX64() {
  const bytes = Buffer.alloc(0x5a);
  bytes.write('MZ', 0, 'ascii');
  bytes.writeUInt32LE(0x40, 0x3c);
  bytes.write('PE\0\0', 0x40, 'binary');
  bytes.writeUInt16LE(0x8664, 0x44);
  bytes.writeUInt16LE(0xf0, 0x54);
  bytes.writeUInt16LE(0x20b, 0x58);
  return bytes;
}

async function inputs(t, exe = syntheticPeX64()) {
  const root = await mkdtemp(join(tmpdir(), 'managed-newapi-stage-test-'));
  t.after(() => rm(root, { recursive: true, force: true }));
  const paths = {
    root,
    sourceExecutable: join(root, 'candidate.exe'),
    sourceArchive: join(root, 'newapi-source.tar.gz'),
    patch: join(root, 'managed.patch'),
    outputDirectory: join(root, 'stage', 'newapi'),
  };
  await mkdir(join(root, 'stage'));
  await writeFile(paths.sourceExecutable, exe);
  await writeFile(paths.sourceArchive, Buffer.from('synthetic corresponding source archive'));
  await writeFile(paths.patch, Buffer.from('synthetic managed patch'));
  return paths;
}

test('stages pinned PE x64 plus source and patch with reproducible hashes', async t => {
  const paths = await inputs(t);
  const manifest = await stageManagedNewApi({ ...paths, metadata });

  assert.equal(manifest.component, 'newapi');
  assert.equal(manifest.version, metadata.version);
  assert.equal(manifest.sourceCommit, metadata.sourceCommit);
  assert.equal(manifest.license, 'AGPL-3.0');
  assert.equal(manifest.architecture, 'x64');
  assert.equal(manifest.executableFormat, 'PE32+');
  assert.equal(manifest.acceptance.state, 'staged_only');
  assert.equal(manifest.acceptance.runtimeEnabled, false);
  assert.equal(manifest.acceptance.packageAccepted, false);
  assert.equal(await readFile(join(paths.outputDirectory, executableName)).then(bytes => bytes.toString('hex')),
    syntheticPeX64().toString('hex'));
  assert.equal(JSON.parse(await readFile(join(paths.outputDirectory, manifestName), 'utf8')).executableSha256,
    manifest.executableSha256);
  assert.ok((await readFile(join(paths.outputDirectory, sourceArchiveName))).length > 0);
  assert.ok((await readFile(join(paths.outputDirectory, patchName))).length > 0);
  assert.equal(manifest.sourceArchivePath, sourceArchiveName);
  assert.equal(manifest.patchPath, patchName);
});

test('stage verification detects changed bytes, extra files, and false acceptance metadata', async t => {
  const paths = await inputs(t);
  await stageManagedNewApi({ ...paths, metadata });

  const executable = join(paths.outputDirectory, executableName);
  const modifiedPe = syntheticPeX64();
  modifiedPe[0x30] = 1;
  await writeFile(executable, modifiedPe);
  await assert.rejects(verifyManagedNewApiStage(paths.outputDirectory), /manifest/);
  await writeFile(executable, syntheticPeX64());

  await writeFile(join(paths.outputDirectory, 'unexpected.bin'), 'extra');
  await assert.rejects(verifyManagedNewApiStage(paths.outputDirectory), /unexpected files/);
  await rm(join(paths.outputDirectory, 'unexpected.bin'));

  const manifestPath = join(paths.outputDirectory, manifestName);
  const staged = JSON.parse(await readFile(manifestPath, 'utf8'));
  staged.acceptance.packageAccepted = true;
  await writeFile(manifestPath, JSON.stringify(staged));
  await assert.rejects(verifyManagedNewApiStage(paths.outputDirectory), /staged_only/);
});

test('rejects non-PE, non-x64, and PE32 candidates without publishing output', async t => {
  for (const bytes of [
    Buffer.from('not an executable'),
    (() => { const value = syntheticPeX64(); value.writeUInt16LE(0x14c, 0x44); return value; })(),
    (() => { const value = syntheticPeX64(); value.writeUInt16LE(0x10b, 0x58); return value; })(),
  ]) {
    const paths = await inputs(t, bytes);
    await assert.rejects(stageManagedNewApi({ ...paths, metadata }), /PE|x64/);
    await assert.rejects(readFile(join(paths.outputDirectory, manifestName)));
  }
});

test('requires complete pinned version, commit and exact license metadata', async t => {
  const paths = await inputs(t);
  for (const invalid of [
    { ...metadata, version: 'latest' },
    { ...metadata, sourceCommit: '04dfcbb' },
    { ...metadata, license: 'MIT' },
  ]) {
    await assert.rejects(stageManagedNewApi({ ...paths, metadata: invalid }), /pinned|full 40|license/);
    await assert.rejects(readFile(join(paths.outputDirectory, manifestName)));
  }
});

test('refuses to merge into an existing output directory and preserves its content', async t => {
  const paths = await inputs(t);
  await mkdir(paths.outputDirectory, { recursive: true });
  const sentinel = join(paths.outputDirectory, 'keep.txt');
  await writeFile(sentinel, 'existing data');

  await assert.rejects(stageManagedNewApi({ ...paths, metadata }), /already exists/);
  assert.equal(await readFile(sentinel, 'utf8'), 'existing data');
});

test('rejects non-file source inputs and a missing output parent', async t => {
  const paths = await inputs(t);
  await assert.rejects(stageManagedNewApi({
    ...paths,
    sourceArchive: paths.root,
    metadata,
  }), /regular file/);

  const other = await inputs(t);
  await rm(join(other.root, 'stage'), { recursive: true });
  await assert.rejects(stageManagedNewApi({ ...other, metadata }), /does not exist/);
});

test('rejects source symlinks when the host permits creating them', async t => {
  const paths = await inputs(t);
  const linkedExecutable = join(paths.root, 'linked-candidate.exe');
  try {
    await symlink(paths.sourceExecutable, linkedExecutable, 'file');
  } catch (error) {
    if (['EPERM', 'EACCES', 'ENOTSUP'].includes(error.code)) {
      t.skip('Windows symbolic-link creation is not available for this account');
      return;
    }
    throw error;
  }

  await assert.rejects(stageManagedNewApi({
    ...paths,
    sourceExecutable: linkedExecutable,
    metadata,
  }), /symbolic link/);
  await assert.rejects(readFile(join(paths.outputDirectory, manifestName)));
});
