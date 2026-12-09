#!/usr/bin/env node
/**
 * Stage a pinned Windows NewAPI candidate and its corresponding source inputs.
 * This tool never executes the candidate and does not constitute package or
 * runtime acceptance. It writes only to a new, caller-selected output folder.
 */
import { createHash, randomUUID } from 'node:crypto';
import {
  constants as fsConstants,
  lstat,
  mkdir,
  open,
  readFile,
  readdir,
  rename,
  rm,
  stat,
} from 'node:fs/promises';
import { dirname, isAbsolute, join, parse, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const manifestName = 'manifest.json';
export const executableName = 'new-api.exe';
export const sourceArchiveName = 'newapi-source.tar.gz';
export const patchName = 'newapi-managed.patch';
export const requiredLicense = 'AGPL-3.0';
const manifestFields = [
  'schemaVersion', 'component', 'version', 'sourceCommit', 'license',
  'executablePath', 'executableSha256', 'executableByteLength', 'executableFormat', 'architecture',
  'sourceArchivePath', 'sourceArchiveSha256', 'sourceArchiveByteLength',
  'patchPath', 'patchSha256', 'patchByteLength', 'acceptance',
];

const VERSION = /^v?\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$/;
const COMMIT = /^[0-9a-f]{40}$/;
const SHA256 = /^[0-9a-f]{64}$/;

function fail(message) {
  throw new Error(message);
}

function sha256(bytes) {
  return createHash('sha256').update(bytes).digest('hex');
}

function parsePeX64(bytes) {
  if (bytes.length < 0x40 || bytes.toString('ascii', 0, 2) !== 'MZ') {
    fail('candidate is not a Windows PE executable (missing MZ header)');
  }
  const peOffset = bytes.readUInt32LE(0x3c);
  if (peOffset < 0x40 || peOffset + 26 > bytes.length ||
      bytes.toString('binary', peOffset, peOffset + 4) !== 'PE\0\0') {
    fail('candidate has an invalid PE header');
  }
  const machine = bytes.readUInt16LE(peOffset + 4);
  const optionalHeaderSize = bytes.readUInt16LE(peOffset + 20);
  const optionalHeaderOffset = peOffset + 24;
  if (machine !== 0x8664 || optionalHeaderSize < 2 || optionalHeaderOffset + 2 > bytes.length ||
      bytes.readUInt16LE(optionalHeaderOffset) !== 0x20b) {
    fail('candidate must be a Windows x64 PE32+ executable');
  }
  return { format: 'PE32+', architecture: 'x64' };
}

async function assertPathHasNoSymlinks(inputPath, label) {
  const absolute = resolve(inputPath);
  const root = parse(absolute).root;
  const relative = absolute.slice(root.length);
  let cursor = root;
  for (const part of relative.split(/[\\/]+/).filter(Boolean)) {
    cursor = join(cursor, part);
    let info;
    try {
      info = await lstat(cursor);
    } catch (error) {
      if (error.code === 'ENOENT') fail(`${label} does not exist: ${absolute}`);
      throw error;
    }
    if (info.isSymbolicLink()) fail(`${label} traverses a symbolic link`);
  }
  return absolute;
}

async function readRegularInput(inputPath, label) {
  const absolute = await assertPathHasNoSymlinks(inputPath, label);
  const before = await lstat(absolute);
  if (!before.isFile() || before.isSymbolicLink()) fail(`${label} must be a regular file`);
  const handle = await open(absolute, fsConstants.O_RDONLY | (fsConstants.O_NOFOLLOW ?? 0));
  try {
    const opened = await handle.stat();
    if (!opened.isFile() || (before.ino && opened.ino && before.ino !== opened.ino)) {
      fail(`${label} changed while being opened`);
    }
    const bytes = await handle.readFile();
    if (!bytes.length) fail(`${label} is empty`);
    return { absolute, bytes };
  } finally {
    await handle.close();
  }
}

function validateMetadata(metadata) {
  if (!metadata || typeof metadata !== 'object' || Array.isArray(metadata)) fail('metadata is required');
  if (typeof metadata.version !== 'string' || !VERSION.test(metadata.version)) fail('a pinned NewAPI version is required');
  if (typeof metadata.sourceCommit !== 'string' || !COMMIT.test(metadata.sourceCommit)) fail('a full 40-character source commit is required');
  if (metadata.license !== requiredLicense) fail(`license must be exactly ${requiredLicense}`);
}

/**
 * Stage a new verified candidate directory.
 *
 * `sourceExecutable`, `sourceArchive`, and `patch` must be regular, link-free
 * files. `outputDirectory` must not already exist. The source archive and patch
 * are copied beside the executable so a release builder can publish matching
 * source material; this function does not validate AGPL fulfillment.
 */
export async function stageManagedNewApi({
  sourceExecutable,
  sourceArchive,
  patch,
  outputDirectory,
  metadata,
}) {
  validateMetadata(metadata);
  if (!sourceExecutable || !sourceArchive || !patch || !outputDirectory) {
    fail('sourceExecutable, sourceArchive, patch, and outputDirectory are required');
  }

  const executable = await readRegularInput(sourceExecutable, 'candidate executable');
  const source = await readRegularInput(sourceArchive, 'corresponding source archive');
  const patchInput = await readRegularInput(patch, 'managed patch');
  const pe = parsePeX64(executable.bytes);

  const output = resolve(outputDirectory);
  if (!isAbsolute(output)) fail('output directory must resolve to an absolute path');
  const parent = dirname(output);
  await assertPathHasNoSymlinks(parent, 'output parent');
  const parentInfo = await stat(parent);
  if (!parentInfo.isDirectory()) fail('output parent must be a directory');
  try {
    await lstat(output);
    fail('output directory already exists; refusing to overwrite or merge');
  } catch (error) {
    if (error.message?.startsWith('output directory already exists')) throw error;
    if (error.code !== 'ENOENT') throw error;
  }

  const temporary = join(parent, `.managed-newapi-${randomUUID()}.tmp`);
  let published = false;
  try {
    await mkdir(temporary, { recursive: false, mode: 0o700 });
    await mkdir(join(temporary, 'source'), { recursive: false, mode: 0o700 });
    await writeExclusive(join(temporary, executableName), executable.bytes, 0o700);
    await writeExclusive(join(temporary, 'source', sourceArchiveName), source.bytes, 0o600);
    await writeExclusive(join(temporary, 'source', patchName), patchInput.bytes, 0o600);

    const manifest = {
      schemaVersion: 1,
      component: 'newapi',
      version: metadata.version,
      sourceCommit: metadata.sourceCommit,
      license: requiredLicense,
      executablePath: executableName,
      executableSha256: sha256(executable.bytes),
      executableByteLength: executable.bytes.length,
      executableFormat: pe.format,
      architecture: pe.architecture,
      sourceArchivePath: `source/${sourceArchiveName}`,
      sourceArchiveSha256: sha256(source.bytes),
      sourceArchiveByteLength: source.bytes.length,
      patchPath: `source/${patchName}`,
      patchSha256: sha256(patchInput.bytes),
      patchByteLength: patchInput.bytes.length,
      acceptance: {
        state: 'staged_only',
        runtimeEnabled: false,
        packageAccepted: false,
        note: 'Staging hashes inputs; it does not prove runtime, license, or package acceptance.',
      },
    };
    await writeAtomicJson(join(temporary, manifestName), manifest);
    await verifyManagedNewApiStage(temporary);

    // Recheck the parent and publish without replacing an existing path.
    await assertPathHasNoSymlinks(parent, 'output parent');
    try {
      await lstat(output);
      fail('output directory appeared during staging; refusing to overwrite');
    } catch (error) {
      if (error.message?.startsWith('output directory appeared')) throw error;
      if (error.code !== 'ENOENT') throw error;
    }
    await rename(temporary, output);
    published = true;
    return manifest;
  } finally {
    if (!published) await rm(temporary, { recursive: true, force: true });
  }
}

/** Validate a staged directory without executing the candidate. */
export async function verifyManagedNewApiStage(directory) {
  const root = await assertPathHasNoSymlinks(directory, 'staged candidate directory');
  const rootInfo = await stat(root);
  if (!rootInfo.isDirectory()) fail('staged candidate must be a directory');
  const manifestInput = await readRegularInput(join(root, manifestName), 'candidate manifest');
  if (manifestInput.bytes.length > 64 * 1024) fail('candidate manifest exceeds size limit');
  let manifest;
  try {
    manifest = JSON.parse(manifestInput.bytes.toString('utf8'));
  } catch {
    fail('candidate manifest is invalid JSON');
  }
  if (!manifest || typeof manifest !== 'object' || Array.isArray(manifest) ||
      JSON.stringify(Object.keys(manifest).sort()) !== JSON.stringify([...manifestFields].sort()) ||
      manifest.schemaVersion !== 1 || manifest.component !== 'newapi' ||
      !VERSION.test(manifest.version ?? '') || !COMMIT.test(manifest.sourceCommit ?? '') ||
      manifest.license !== requiredLicense || manifest.executablePath !== executableName ||
      manifest.executableFormat !== 'PE32+' || manifest.architecture !== 'x64' ||
      manifest.sourceArchivePath !== `source/${sourceArchiveName}` ||
      manifest.patchPath !== `source/${patchName}` ||
      !SHA256.test(manifest.executableSha256 ?? '') ||
      !SHA256.test(manifest.sourceArchiveSha256 ?? '') ||
      !SHA256.test(manifest.patchSha256 ?? '') ||
      !Number.isSafeInteger(manifest.executableByteLength) || manifest.executableByteLength <= 0 ||
      !Number.isSafeInteger(manifest.sourceArchiveByteLength) || manifest.sourceArchiveByteLength <= 0 ||
      !Number.isSafeInteger(manifest.patchByteLength) || manifest.patchByteLength <= 0) {
    fail('candidate manifest has an unsupported or incomplete schema');
  }
  const acceptanceFields = ['state', 'runtimeEnabled', 'packageAccepted', 'note'];
  if (!manifest.acceptance || typeof manifest.acceptance !== 'object' ||
      JSON.stringify(Object.keys(manifest.acceptance).sort()) !== JSON.stringify(acceptanceFields.sort()) ||
      manifest.acceptance.state !== 'staged_only' || manifest.acceptance.runtimeEnabled !== false ||
      manifest.acceptance.packageAccepted !== false || typeof manifest.acceptance.note !== 'string') {
    fail('candidate acceptance state must remain staged_only');
  }

  const exe = await readRegularInput(join(root, executableName), 'staged executable');
  const archive = await readRegularInput(join(root, 'source', sourceArchiveName), 'staged source archive');
  const patchInput = await readRegularInput(join(root, 'source', patchName), 'staged managed patch');
  const pe = parsePeX64(exe.bytes);
  if (exe.bytes.length !== manifest.executableByteLength || sha256(exe.bytes) !== manifest.executableSha256 ||
      archive.bytes.length !== manifest.sourceArchiveByteLength || sha256(archive.bytes) !== manifest.sourceArchiveSha256 ||
      patchInput.bytes.length !== manifest.patchByteLength || sha256(patchInput.bytes) !== manifest.patchSha256 ||
      pe.architecture !== manifest.architecture || pe.format !== manifest.executableFormat) {
    fail('staged files do not match the candidate manifest');
  }
  const actualFiles = await listRegularFiles(root);
  const expectedFiles = [manifestName, executableName, `source/${sourceArchiveName}`, `source/${patchName}`].sort();
  if (JSON.stringify(actualFiles.sort()) !== JSON.stringify(expectedFiles)) {
    fail('staged directory contains missing or unexpected files');
  }
  return manifest;
}

async function listRegularFiles(directory, prefix = '') {
  const files = [];
  for (const name of await readdir(directory)) {
    if (!/^[A-Za-z0-9_.-]+$/.test(name) || name === '.' || name === '..') fail('staged directory contains an unsafe path');
    const relative = prefix ? `${prefix}/${name}` : name;
    const absolute = join(directory, name);
    const info = await lstat(absolute);
    if (info.isSymbolicLink()) fail('staged directory must not contain symlinks');
    if (info.isDirectory()) files.push(...await listRegularFiles(absolute, relative));
    else if (info.isFile()) files.push(relative);
    else fail('staged directory contains a non-regular file');
  }
  return files;
}

async function writeExclusive(path, bytes, mode) {
  const handle = await open(path, 'wx', mode);
  try {
    await handle.writeFile(bytes);
    await handle.sync();
  } finally {
    await handle.close();
  }
}

async function writeAtomicJson(path, value) {
  const temp = `${path}.${randomUUID()}.tmp`;
  await writeExclusive(temp, Buffer.from(`${JSON.stringify(value, null, 2)}\n`), 0o600);
  try {
    await rename(temp, path);
  } finally {
    await rm(temp, { force: true });
  }
}

function parseArgs(argv) {
  const result = {};
  for (let index = 0; index < argv.length; index += 2) {
    const key = argv[index];
    const value = argv[index + 1];
    if (!key?.startsWith('--') || !value || value.startsWith('--')) fail('arguments must be --name value pairs');
    const name = key.slice(2);
    if (!['source-exe', 'source-archive', 'patch', 'output', 'version', 'source-commit', 'license'].includes(name)) {
      fail(`unknown argument: ${key}`);
    }
    if (Object.hasOwn(result, name)) fail(`duplicate argument: ${key}`);
    result[name] = value;
  }
  const required = ['source-exe', 'source-archive', 'patch', 'output', 'version', 'source-commit', 'license'];
  for (const name of required) if (!result[name]) fail(`missing --${name}`);
  return {
    sourceExecutable: result['source-exe'],
    sourceArchive: result['source-archive'],
    patch: result.patch,
    outputDirectory: result.output,
    metadata: { version: result.version, sourceCommit: result['source-commit'], license: result.license },
  };
}

const invokedPath = process.argv[1] ? resolve(process.argv[1]) : '';
if (invokedPath && invokedPath === resolve(fileURLToPath(import.meta.url))) {
  try {
    const manifest = await stageManagedNewApi(parseArgs(process.argv.slice(2)));
    process.stdout.write(`${JSON.stringify({ status: 'staged_only', output: resolve(process.argv[process.argv.indexOf('--output') + 1]), manifest: manifestName, sha256: manifest.executableSha256 })}\n`);
  } catch (error) {
    process.stderr.write(`NewAPI staging refused: ${error.message}\n`);
    process.exitCode = 2;
  }
}
