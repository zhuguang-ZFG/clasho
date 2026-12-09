import { invoke } from "@tauri-apps/api/core";

export interface ManagedNewApiStatus {
  state: "unavailable" | "stopped";
  reason:
    | "resource_dir_unavailable"
    | "managed_backend_not_packaged"
    | "managed_backend_digest_mismatch"
    | "managed_backend_candidate_unaccepted"
    | "managed_backend_bundle_invalid"
    | "runtime_supervisor_not_implemented"
    | "verified_bundle_not_started";
  version: string | null;
  executableSha256: string | null;
}

const reasons = new Set<ManagedNewApiStatus["reason"]>([
  "resource_dir_unavailable",
  "managed_backend_not_packaged",
  "managed_backend_digest_mismatch",
  "managed_backend_candidate_unaccepted",
  "managed_backend_bundle_invalid",
  "runtime_supervisor_not_implemented",
  "verified_bundle_not_started",
]);
const sha256Pattern = /^[0-9a-f]{64}$/;

function parseManagedNewApiStatus(value: unknown): ManagedNewApiStatus {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new Error("managed_newapi_status_invalid");
  }

  const record = value as Record<string, unknown>;
  const keys = Object.keys(record).sort();
  if (
    keys.join(",") !==
    ["executableSha256", "reason", "state", "version"].join(",")
  ) {
    throw new Error("managed_newapi_status_invalid");
  }

  if (
    (record.state !== "unavailable" && record.state !== "stopped") ||
    typeof record.reason !== "string" ||
    !reasons.has(record.reason as ManagedNewApiStatus["reason"])
  ) {
    // In particular, reject ready/running: the bundled manifest is not
    // runtime-accepted, so a status response cannot claim the service is live.
    throw new Error("managed_newapi_status_invalid");
  }

  if (record.state === "stopped") {
    if (
      record.reason !== "verified_bundle_not_started" ||
      typeof record.version !== "string" ||
      !record.version.trim() ||
      typeof record.executableSha256 !== "string" ||
      !sha256Pattern.test(record.executableSha256)
    ) {
      throw new Error("managed_newapi_status_invalid");
    }
    return value as ManagedNewApiStatus;
  }

  if (record.reason === "runtime_supervisor_not_implemented") {
    if (
      typeof record.version !== "string" ||
      !record.version.trim() ||
      typeof record.executableSha256 !== "string" ||
      !sha256Pattern.test(record.executableSha256)
    ) {
      throw new Error("managed_newapi_status_invalid");
    }
    return value as ManagedNewApiStatus;
  }

  if (
    record.reason === "verified_bundle_not_started" ||
    record.version !== null ||
    record.executableSha256 !== null
  ) {
    throw new Error("managed_newapi_status_invalid");
  }
  return value as ManagedNewApiStatus;
}

export async function readManagedNewApiStatus(): Promise<ManagedNewApiStatus> {
  const value: unknown = await invoke<unknown>("managed_newapi_status");
  return parseManagedNewApiStatus(value);
}
