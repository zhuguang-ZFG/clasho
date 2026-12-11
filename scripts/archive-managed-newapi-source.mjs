#!/usr/bin/env node

import { spawnSync } from "node:child_process";
import { access, stat } from "node:fs/promises";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

export const sourceArchiveExcludes = [
  "./.git",
  "./.git/**",
  "./web/node_modules",
  "./web/node_modules/**",
  "./electron/node_modules",
  "./electron/node_modules/**",
  "./web/dist",
  "./web/dist/**",
  "./electron/dist",
  "./electron/dist/**",
];

export async function archiveManagedNewApiSource(sourceDirectory, outputPath) {
  const source = resolve(sourceDirectory);
  const output = resolve(outputPath);
  if (!(await stat(source)).isDirectory()) {
    throw new Error("NewAPI source archive root must be a directory");
  }
  await access(output).then(
    () => {
      throw new Error("NewAPI source archive output must not already exist");
    },
    (error) => {
      if (error.code !== "ENOENT") throw error;
    },
  );

  const args = [
    "-czf",
    output,
    ...sourceArchiveExcludes.map((pattern) => `--exclude=${pattern}`),
    "-C",
    source,
    ".",
  ];
  const result = spawnSync("tar", args, {
    encoding: "utf8",
    windowsHide: true,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(
      `Could not archive NewAPI source (tar exit ${result.status}): ${result.stderr.trim()}`,
    );
  }
  return output;
}

function parseArgs(argv) {
  const values = {};
  for (let index = 0; index < argv.length; index += 2) {
    const key = argv[index];
    const value = argv[index + 1];
    if (!key?.startsWith("--") || !value || value.startsWith("--")) {
      throw new Error("arguments must be --name value pairs");
    }
    const name = key.slice(2);
    if (!["source", "output"].includes(name) || Object.hasOwn(values, name)) {
      throw new Error(`unknown or duplicate argument: ${key}`);
    }
    values[name] = value;
  }
  if (!values.source || !values.output) {
    throw new Error("--source and --output are required");
  }
  return values;
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(resolve(process.argv[1])).href
) {
  try {
    const values = parseArgs(process.argv.slice(2));
    process.stdout.write(
      `${await archiveManagedNewApiSource(values.source, values.output)}\n`,
    );
  } catch (error) {
    process.stderr.write(`NewAPI source archive refused: ${error.message}\n`);
    process.exitCode = 2;
  }
}
