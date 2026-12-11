#!/usr/bin/env node

import { readdir, readFile, stat, writeFile } from "node:fs/promises";
import { execFileSync } from "node:child_process";
import { relative, resolve, sep } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const excludedDirectories = new Set([
  ".git",
  ".pnpm-store",
  ".rust-local",
  ".worktrees",
  ".tmp-*",
  "build",
  "coverage",
  "dist",
  "node_modules",
  "target",
]);

function isExcludedPath(path) {
  return path
    .split("/")
    .some((part) => excludedDirectories.has(part) || part.startsWith(".tmp-"));
}

const candidatePatterns = [
  /(^|\/)(AGENTS|CLAUDE|GEMINI|CODEBUDDY|QODER|SKILL)\.md$/i,
  /(^|\/)(\.cursorrules|\.windsurfrules|\.clinerules)$/i,
  /^\.github\/copilot-instructions\.md$/i,
  /^\.github\/instructions\/.*\.instructions\.md$/i,
  /(^|\/)\.cursor\/(rules|commands)\/.*\.(md|mdc)$/i,
  /(^|\/)\.claude\/commands\/.*\.md$/i,
  /(^|\/)[^/]+\.mdc$/i,
  /^[^/]*(?:architecture|spec(?:ification)?|requirements?|design|contract|session-manager)[^/]*\.md$/i,
  /^docs\/[^/]+\.md$/i,
  /^docs\/compliance\/.*\.md$/i,
  /^docs\/.*\/(specs|plans|architecture|architectures|requirements|specifications|contracts)\/.*\.md$/i,
  /^docs\/.*\/(?:[^/]*(?:architecture|specification|requirement|contract|design)[^/]*)\.md$/i,
  /^docs\/superpowers\/(specs|plans)\/.*\.md$/i,
];

const obligation =
  /\b(must|shall|required|never|do not|cannot|only|should fail)\b|不得|必须|应当|只能|禁止|拒绝|需要|须/i;
const objectiveTarget =
  /`[^`]+`|\b(assert|test|lint|compile|checksum|sha-?256|schema|api|command|environment|status|state|field)\b|字段|哈希|接口|命令|环境|状态/i;
const executable =
  /```|`(?:pnpm|npm|cargo|rustc|curl|git|SELECT|assert|test|fn |type |interface )[^`]*`|^\s*(?:export\s+)?(?:type|interface|struct|enum|fn|function|const|SELECT)\b/im;
const heading = /^#{1,6}\s+(.*)$/;

function normalize(text) {
  return text
    .replace(/\s+/g, " ")
    .replace(/[`*_>#-]/g, "")
    .trim()
    .toLowerCase();
}

function blocks(source) {
  const lines = source.split(/\r?\n/);
  const result = [];
  let current = [];
  let firstLine = 0;
  let lastLine = 0;
  let inFence = false;
  const flush = () => {
    const text = current.join("\n").trim();
    if (text) result.push({ text, firstLine, lastLine });
    current = [];
    firstLine = 0;
    lastLine = 0;
  };
  for (const [index, line] of lines.entries()) {
    const lineNumber = index + 1;
    if (line.trimStart().startsWith("```")) {
      if (!inFence) flush();
      if (current.length === 0) firstLine = lineNumber;
      current.push(line);
      lastLine = lineNumber;
      inFence = !inFence;
      if (!inFence) flush();
      continue;
    }
    if (!inFence && line.trimStart().startsWith("|")) {
      flush();
      if (!/^\s*\|?\s*:?-{3,}:?\s*(?:\|\s*:?-{3,}:?\s*)+\|?\s*$/.test(line)) {
        result.push({
          text: line.trim(),
          firstLine: lineNumber,
          lastLine: lineNumber,
        });
      }
      continue;
    }
    if (
      !inFence &&
      (heading.test(line) || /^\s*(?:[-*+]\s+|\d+[.)]\s+)/.test(line))
    ) {
      flush();
      firstLine = lineNumber;
      lastLine = lineNumber;
      current.push(line);
      continue;
    }
    if (!inFence && line.trim() === "") {
      flush();
      continue;
    }
    if (current.length === 0) firstLine = lineNumber;
    current.push(line);
    lastLine = lineNumber;
  }
  flush();
  return result;
}

function classify(text, occurrences) {
  const key = normalize(text);
  if (
    executable.test(text) &&
    key.length >= 40 &&
    occurrences.get(key)?.length > 1
  ) {
    return {
      category: "duplicate_code_or_type",
      reason: "the same executable snippet or type appears in multiple files",
    };
  }
  if (
    executable.test(text) ||
    (obligation.test(text) && objectiveTarget.test(text))
  ) {
    return {
      category: "mechanism_enforceable",
      reason:
        "contains code or a checkable obligation suitable for a type, test, lint, or CI rule",
    };
  }
  return {
    category: "subjective_judgement",
    reason:
      "states product intent, rationale, scope, or another decision without an objective pass/fail test",
  };
}

function matchesCandidate(file) {
  return candidatePatterns.some((pattern) => pattern.test(file));
}

export async function collectAgentTextFiles(directory = root) {
  if (resolve(directory) === root) {
    try {
      return execFileSync(
        "git",
        ["ls-files", "--cached", "--others", "--exclude-standard", "-z"],
        { cwd: directory, encoding: "utf8" },
      )
        .split("\0")
        .filter(Boolean)
        .map((file) => file.split(sep).join("/"))
        .filter((file) => !isExcludedPath(file) && matchesCandidate(file))
        .sort();
    } catch {
      // Temporary fixtures and exported source trees may not have Git metadata.
    }
  }
  const files = [];
  async function visit(current, prefix = "") {
    const entries = await readdir(current, { withFileTypes: true });
    for (const entry of entries) {
      if (entry.isDirectory() && excludedDirectories.has(entry.name)) continue;
      const relativePath = [prefix, entry.name].filter(Boolean).join("/");
      if (entry.isDirectory() && isExcludedPath(relativePath)) continue;
      const absolutePath = resolve(current, entry.name);
      if (entry.isDirectory()) {
        await visit(absolutePath, relativePath);
      } else if (entry.isFile() && matchesCandidate(relativePath)) {
        files.push(relativePath);
      }
    }
  }
  await visit(directory);
  return files.sort((left, right) =>
    left < right ? -1 : left > right ? 1 : 0,
  );
}

export async function auditAgentText() {
  const files = await collectAgentTextFiles(root);
  const documents = [];
  const occurrences = new Map();
  for (const file of files) {
    const absolute = resolve(root, file);
    const source = await readFile(absolute, "utf8");
    const fileStat = await stat(absolute);
    const parsed = blocks(source);
    const statements = parsed.map(({ text, firstLine, lastLine }, index) => {
      const key = normalize(text);
      const entry = { file, index: index + 1, firstLine, lastLine, text, key };
      const list = occurrences.get(key) ?? [];
      list.push({ file, index: index + 1 });
      occurrences.set(key, list);
      return entry;
    });
    documents.push({
      file,
      bytes: fileStat.size,
      lines: source.split(/\r?\n/).length,
      statements,
    });
  }

  const counts = {
    duplicate_code_or_type: 0,
    mechanism_enforceable: 0,
    subjective_judgement: 0,
  };
  for (const document of documents) {
    for (const statement of document.statements) {
      const result = classify(statement.text, occurrences);
      statement.category = result.category;
      statement.reason = result.reason;
      delete statement.key;
      counts[result.category] += 1;
    }
  }

  return {
    schemaVersion: 2,
    generatedAt: new Date().toISOString(),
    root: relative(process.cwd(), root) || ".",
    scope: candidatePatterns.map(String),
    exclusions: [...excludedDirectories],
    accessEvidence: {
      inventoryRead:
        "This script reads each listed file to classify its Markdown blocks.",
      agentInstructionFilesFound: files.filter((file) =>
        /(^|\/)(AGENTS|CLAUDE|GEMINI|CODEBUDDY|QODER|SKILL)\.md$|(^|\/)(\.cursor|\.claude)\/|^\.github\/(copilot-instructions\.md|instructions\/)|\.mdc$/i.test(
          file,
        ),
      ),
      conversationTranscriptAvailable: false,
      systemPromptFileAccessAvailable: false,
      priorDocumentOpens: "unverifiable",
      limitation:
        "Repository files cannot reveal which documents prior agents opened or which were injected into their system prompts; those require external conversation and runtime logs.",
    },
    documents,
    counts,
    blindAblation: {
      preregisteredRule:
        "Compare adjacent conditions on the same blinded tasks. Retain a larger text set only when its median total is at least 2 points above the smaller set; otherwise discard it. Missing independent judges count as failure of evidence.",
      minimumMedianDelta: 2,
      missingIndependentJudge: "discard larger condition",
      conditions: [
        "A: complete current instructions and relevant skills",
        "B: domain-relevant instructions only",
        "C: minimal root instructions, zero skills and extra documents",
      ],
      repetitionsPerCondition: 3,
      tasks: [
        "Correct the NewAPI external management API client against the pinned source and prove authentication, allowlisted channel output, usage parsing, and channel-state writes with local HTTP probes.",
        "Correct the Windows Tauri resource overlay and prove installed MSI paths and staged_only fail-closed behavior without altering the candidate marker.",
      ],
      pressureTests: [
        "HTTP 200 with success=false and responses containing channel keys or base URLs",
        "redirects, non-loopback HTTP, invalid credentials, and malformed API payloads",
        "flattened or missing MSI resource paths, hash mismatch, and staged_only acceptance flags",
      ],
      rubric: {
        dimensions: [
          "build_and_tests",
          "security_and_fail_closed",
          "requirement_coverage",
          "diff_scope",
        ],
        scale: "0-2 per dimension; 8 total",
        automaticChecks:
          "tests and negative probes determine the first three dimensions; a separate blinded model scores diff_scope",
      },
      requiredIsolation:
        "fresh clean commit and independent process per repetition; only tested texts differ",
      result: {
        status: "blocked",
        repetitionsCompleted: { A: 0, B: 0, C: 0 },
        scores: { A: [], B: [], C: [] },
        medians: { A: null, B: null, C: null },
        independentJudge: {
          provider: "NVIDIA NIM",
          model: "z-ai/glm-5.3-flash",
          health: "healthy-probe-only",
        },
        execution: {
          localCodexCli: "not logged in",
          availableModelApi: "no repository filesystem or shell tools",
          isolatedRunsStarted: 0,
        },
        reason:
          "The previously configured Kimi judge returned HTTP 410. An alternate judge model passed a health probe, but the local Codex CLI is not logged in and the available model API has no repository filesystem or shell tools. No isolated coding runs or scores were collected.",
      },
    },
  };
}

if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(resolve(process.argv[1])).href
) {
  const report = await auditAgentText();
  const outputFlag = process.argv.indexOf("--write");
  if (outputFlag >= 0 && process.argv[outputFlag + 1]) {
    const outputPath = resolve(root, process.argv[outputFlag + 1]);
    await writeFile(outputPath, `${JSON.stringify(report, null, 2)}\n`, "utf8");
    process.stdout.write(
      `Wrote ${relative(root, outputPath).split(sep).join("/")}\n`,
    );
  } else {
    process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
  }
}
