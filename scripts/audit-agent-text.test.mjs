import assert from "node:assert/strict";
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { execFileSync } from "node:child_process";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { dirname, join, resolve } from "node:path";
import { auditAgentText, collectAgentTextFiles } from "./audit-agent-text.mjs";
import {
  archiveManagedNewApiSource,
  sourceArchiveExcludes,
} from "./archive-managed-newapi-source.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");

test("inventory is bounded to repository agent-facing candidate documents", async () => {
  const report = await auditAgentText();
  assert.equal(report.schemaVersion, 2);
  assert.ok(report.documents.length >= 27);
  assert.ok(report.documents.every((doc) => doc.bytes > 0 && doc.lines > 0));
  assert.ok(report.documents.every((doc) => /\.(md|mdc)$/i.test(doc.file)));
  assert.equal(report.blindAblation.status, "invalidated_no_deletion");
  assert.equal(report.blindAblation.validRuns, 0);
  assert.deepEqual(report.blindAblation.scores, { A: [], B: [], C: [] });
  assert.equal(report.accessEvidence.conversationTranscriptAvailable, false);
  assert.deepEqual(report.accessEvidence.agentInstructionFilesFound, []);
  assert.equal(report.blindAblation.decision, "retain_all_28_documents");
  assert.match(
    report.blindAblation.scorecard,
    /agent-text-ablation-scorecard\.json$/,
  );
  assert.ok(
    report.documents.every((doc) =>
      doc.statements.every(
        (statement) =>
          statement.firstLine > 0 && statement.lastLine >= statement.firstLine,
      ),
    ),
  );
});

test("document byte counts match canonical LF UTF-8 sizes", async () => {
  const report = await auditAgentText();
  for (const document of report.documents) {
    const source = await readFile(resolve(root, document.file), "utf8");
    assert.equal(
      document.bytes,
      Buffer.byteLength(source.replace(/\r\n/g, "\n"), "utf8"),
      document.file,
    );
  }
});

test("every statement receives exactly one audit category", async () => {
  const report = await auditAgentText();
  const categories = new Set([
    "duplicate_code_or_type",
    "mechanism_enforceable",
    "subjective_judgement",
  ]);
  const statements = report.documents.flatMap((doc) => doc.statements);
  assert.ok(statements.length > 0);
  assert.ok(
    statements.every((statement) => categories.has(statement.category)),
  );
  assert.equal(
    statements.length,
    Object.values(report.counts).reduce((sum, count) => sum + count, 0),
  );
});

test("plans do not repeat tool-orchestration skill boilerplate", async () => {
  const report = await auditAgentText();
  const statements = report.documents.flatMap((doc) => doc.statements);
  assert.ok(
    statements.every(
      ({ text }) =>
        !/for agentic workers|required sub-skill|subagent-driven-development|executing-plans/i.test(
          text,
        ),
    ),
  );
});

test("checked-in audit card matches the current inventory and classifications", async () => {
  const expected = JSON.parse(
    await readFile(resolve(root, "validation-agent-text-audit.json"), "utf8"),
  );
  const actual = await auditAgentText();
  expected.generatedAt = actual.generatedAt;
  assert.deepEqual(expected, actual);
});

test("incomplete blind ablation cannot authorize document deletion", async () => {
  const scorecard = JSON.parse(
    await readFile(
      resolve(
        root,
        "validation/spec-completion-20261212/agent-text-ablation-scorecard.json",
      ),
      "utf8",
    ),
  );
  assert.equal(scorecard.decision, "retain_all_candidate_documents");
  assert.deepEqual(scorecard.deletionDecision.deletedFiles, []);
  assert.equal(scorecard.scoring.medians.A, null);
  assert.equal(scorecard.scoring.medians.B, null);
  assert.equal(scorecard.scoring.medians.C, null);
  assert.equal(scorecard.inventory.currentDocumentCount, 28);
});

test("inventory includes ignored agent files but skips vendor trees and user guides", async () => {
  const fixture = await mkdtemp(join(tmpdir(), "agent-text-audit-"));
  try {
    const files = [
      "AGENTS.md",
      "CLAUDE.md",
      ".github/copilot-instructions.md",
      "nested/SKILL.md",
      ".tmp-generated/AGENTS.md",
      ".cursorrules",
      ".cursor/rules/security.mdc",
      "docs/superpowers/specs/runtime.md",
      "node_modules/example/AGENTS.md",
      "docs/guides/installation.md",
    ];
    for (const file of files) {
      const target = join(fixture, file);
      await mkdir(dirname(target), { recursive: true });
      await writeFile(target, "Check this requirement.\n", "utf8");
    }
    assert.deepEqual(await collectAgentTextFiles(fixture), [
      ".cursor/rules/security.mdc",
      ".cursorrules",
      ".github/copilot-instructions.md",
      "AGENTS.md",
      "CLAUDE.md",
      "docs/superpowers/specs/runtime.md",
      "nested/SKILL.md",
    ]);
  } finally {
    await rm(fixture, { recursive: true, force: true });
  }
});

test("per-user MSI installs flat NewAPI files with registry key path and folder cleanup", async () => {
  const config = JSON.parse(
    await readFile(
      resolve(root, "src-tauri/tauri.windows-x64.conf.json"),
      "utf8",
    ),
  );
  assert.equal(config.bundle.resources, undefined);
  assert.deepEqual(config.bundle.windows.wix.fragmentPaths, [
    "wix/newapi-resources.wxs",
  ]);
  assert.deepEqual(config.bundle.windows.wix.componentRefs, [
    "NewApiManifest",
    "NewApiExecutable",
    "NewApiSourceArchive",
    "NewApiManagedPatch",
    "NewApiResourceDirectoryCleanup",
  ]);

  const wix = await readFile(
    resolve(root, "src-tauri/wix/newapi-resources.wxs"),
    "utf8",
  );
  assert.equal(
    (wix.match(/Source="\$\(sys\.SOURCEFILEDIR\)/g) ?? []).length,
    4,
  );
  assert.equal((wix.match(/KeyPath="yes"/g) ?? []).length, 5);
  assert.match(wix, /RegistryKey Root="HKCU"/);
  assert.match(wix, /RemoveFolder[^>]+Directory="NewApiResourceDirectory"/);
});

test("NewAPI source archives exclude generated dependency and build trees", async (t) => {
  const fixture = await mkdtemp(join(tmpdir(), "newapi-source-archive-"));
  t.after(() => rm(fixture, { recursive: true, force: true }));
  const source = join(fixture, "source");
  const archive = join(fixture, "newapi-source.tar.gz");
  const included = [
    "LICENSE",
    "NOTICE",
    "THIRD-PARTY-LICENSES.md",
    "go.mod",
    "BUILD-MANAGED-NEWAPI.ps1",
    "main.go",
  ];
  const excluded = [
    ".git/config",
    "web/node_modules/pkg/index.js",
    "electron/node_modules/pkg/index.js",
    "web/dist/index.html",
    "electron/dist/index.html",
  ];
  for (const file of [...included, ...excluded]) {
    const target = join(source, file);
    await mkdir(dirname(target), { recursive: true });
    await writeFile(target, file, "utf8");
  }

  assert.deepEqual(
    [
      ...new Set(sourceArchiveExcludes.map((pattern) => pattern.split("/")[1])),
    ].sort(),
    [".git", "electron", "web"],
  );
  await archiveManagedNewApiSource(source, archive);
  const entries = execFileSync("tar", ["-tzf", archive], {
    encoding: "utf8",
  })
    .split(/\r?\n/)
    .filter(Boolean);
  for (const file of included) {
    assert.ok(entries.includes(`./${file}`), `archive must include ${file}`);
  }
  for (const file of excluded) {
    assert.ok(
      !entries.includes(`./${file}`),
      `archive must exclude generated file ${file}`,
    );
  }
});
