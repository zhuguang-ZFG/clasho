import { invoke } from "@tauri-apps/api/core";

export type ChipDeckCheckCommand = "version" | "model_help" | "task_help";
export type ChipDeckCheckStatus =
  | "passed"
  | "failed"
  | "timeout"
  | "invalid_output"
  | "output_limit";

export interface ChipDeckCandidateReport {
  executablePath: string;
  sha256: string;
  version: string | null;
  checks: {
    command: ChipDeckCheckCommand;
    status: ChipDeckCheckStatus;
    exitCode: number | null;
  }[];
  blockers: string[];
  configurationReadEnabled: false;
  configurationWriteEnabled: false;
}

export const chipDeckBlockers = [
  "candidate_origin_unverified",
  "public_contract_version_unverified",
  "workspace_routing_unverified",
  "configuration_schema_unverified",
  "supported_actions_unverified",
  "authoritative_operation_lookup_unverified",
  "business_actions_disabled",
  "candidate_checks_failed",
] as const;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export async function checkChipDeckCandidate(
  executablePath: string,
): Promise<ChipDeckCandidateReport> {
  const report = await invoke<unknown>("check_chipdeck_candidate", {
    executablePath,
  });
  const commands = ["version", "model_help", "task_help"];
  const statuses = [
    "passed",
    "failed",
    "timeout",
    "invalid_output",
    "output_limit",
  ];
  if (
    !isRecord(report) ||
    typeof report.executablePath !== "string" ||
    !report.executablePath ||
    typeof report.sha256 !== "string" ||
    !/^[a-f0-9]{64}$/i.test(report.sha256) ||
    !(
      report.version === null ||
      (typeof report.version === "string" && report.version.length <= 100)
    ) ||
    report.configurationReadEnabled !== false ||
    report.configurationWriteEnabled !== false ||
    !Array.isArray(report.checks) ||
    report.checks.length !== commands.length ||
    !report.checks.every(
      (check) =>
        isRecord(check) &&
        typeof check.command === "string" &&
        commands.includes(check.command) &&
        typeof check.status === "string" &&
        statuses.includes(check.status) &&
        (check.exitCode === null || Number.isSafeInteger(check.exitCode)),
    ) ||
    new Set(report.checks.map((check) => check.command)).size !==
      commands.length ||
    !Array.isArray(report.blockers) ||
    !report.blockers.every((blocker) => typeof blocker === "string")
  ) {
    throw new Error("invalid_candidate_report");
  }
  return report as unknown as ChipDeckCandidateReport;
}
