import { invoke } from "@tauri-apps/api/core";

export type ManagedNewApiState =
  | "unavailable"
  | "stopped"
  | "starting"
  | "ready"
  | "stopping"
  | "failed"
  | "conflict"
  | "pending_restore";

export interface ManagedNewApiStatus {
  state: ManagedNewApiState;
  reason: string;
  version: string | null;
  executableSha256: string | null;
  instanceId: string | null;
  port: number | null;
  lastVerifiedUnix: number | null;
}

const STATES: Record<ManagedNewApiState, true> = {
  unavailable: true,
  stopped: true,
  starting: true,
  ready: true,
  stopping: true,
  failed: true,
  conflict: true,
  pending_restore: true,
};
const statusKeys = [
  "executableSha256",
  "instanceId",
  "lastVerifiedUnix",
  "port",
  "reason",
  "state",
  "version",
].join(",");
const sha256Pattern = /^[0-9a-f]{64}$/;
const uuidPattern =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const reasonPattern = /^[a-z0-9_]{3,64}$/;

function parseManagedNewApiStatus(value: unknown): ManagedNewApiStatus {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    throw new Error("managed_newapi_status_invalid");
  }

  const record = value as Record<string, unknown>;
  if (Object.keys(record).sort().join(",") !== statusKeys) {
    throw new Error("managed_newapi_status_invalid");
  }

  if (
    typeof record.state !== "string" ||
    !(record.state in STATES) ||
    typeof record.reason !== "string" ||
    !reasonPattern.test(record.reason)
  ) {
    throw new Error("managed_newapi_status_invalid");
  }

  const version = record.version;
  if (version !== null && (typeof version !== "string" || !version.trim())) {
    throw new Error("managed_newapi_status_invalid");
  }
  const digest = record.executableSha256;
  if (
    digest !== null &&
    (typeof digest !== "string" || !sha256Pattern.test(digest))
  ) {
    throw new Error("managed_newapi_status_invalid");
  }
  const instanceId = record.instanceId;
  if (
    instanceId !== null &&
    (typeof instanceId !== "string" || !uuidPattern.test(instanceId))
  ) {
    throw new Error("managed_newapi_status_invalid");
  }
  const port = record.port;
  if (
    port !== null &&
    (typeof port !== "number" ||
      !Number.isInteger(port) ||
      port < 1 ||
      port > 65535)
  ) {
    throw new Error("managed_newapi_status_invalid");
  }
  const verified = record.lastVerifiedUnix;
  if (
    verified !== null &&
    (typeof verified !== "number" ||
      !Number.isInteger(verified) ||
      verified < 0)
  ) {
    throw new Error("managed_newapi_status_invalid");
  }

  // `ready` is only produced by a completed launch verification, so it must
  // carry the instance it verified, the port it owns and the verification time.
  if (record.state === "ready") {
    if (instanceId === null || port === null || verified === null) {
      throw new Error("managed_newapi_status_invalid");
    }
  }
  if (record.state === "starting" && instanceId === null) {
    throw new Error("managed_newapi_status_invalid");
  }

  return value as ManagedNewApiStatus;
}

async function invokeStatus(command: string): Promise<ManagedNewApiStatus> {
  const value: unknown = await invoke<unknown>(command);
  return parseManagedNewApiStatus(value);
}

/** Read-only lifecycle view; never starts a process. */
export function readManagedNewApiStatus(): Promise<ManagedNewApiStatus> {
  return invokeStatus("managed_newapi_status");
}

/** Explicit user action: start the managed backend and verify readiness. */
export function startManagedNewApi(): Promise<ManagedNewApiStatus> {
  return invokeStatus("managed_newapi_start");
}

/** Explicit user action: stop only the child this process launched. */
export function stopManagedNewApi(): Promise<ManagedNewApiStatus> {
  return invokeStatus("managed_newapi_stop");
}
