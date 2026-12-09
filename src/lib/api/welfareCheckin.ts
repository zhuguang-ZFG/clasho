import { invoke } from "@tauri-apps/api/core";

export const siteStates = [
  "disabled",
  "unsupported",
  "needs_auth",
  "needs_user",
  "scheduled",
  "running",
  "succeeded",
  "already_checked_in",
  "rate_limited",
  "failed",
  "pending_cleanup",
] as const;
export type SiteState = (typeof siteStates)[number];

export const failureReasons = [
  "network",
  "tls",
  "invalid_response",
  "rejected",
  "rate_limited",
  "authentication_expired",
  "captcha",
  "mfa",
  "terms_changed",
  "account_action_required",
  "credential_unavailable",
  "internal",
] as const;
export type FailureReason = (typeof failureReasons)[number];

export const bookmarkRejectReasons = [
  "unsupported_scheme",
  "embedded_credentials",
  "local_or_private_address",
  "query_or_fragment",
  "invalid_url",
  "too_long",
] as const;
export type BookmarkRejectReason = (typeof bookmarkRejectReasons)[number];

export interface SiteCandidate {
  title: string;
  origin: string;
  folderPath: string[];
}

export interface RejectedBookmark {
  title: string;
  reason: BookmarkRejectReason;
}

export interface BookmarkPreview {
  previewId: string;
  candidates: SiteCandidate[];
  rejected: RejectedBookmark[];
  duplicateCount: number;
}

export interface SiteView {
  id: string;
  title: string;
  origin: string;
  connectorAvailable: boolean;
  state: SiteState;
  enabled: boolean;
  localTime: string;
  timezone: string;
  nextRun: string | null;
  lastRun: string | null;
  reason: FailureReason | null;
}

export type RemovalState = "removed" | "pending_cleanup";

const stateSet = new Set<string>(siteStates);
const reasonSet = new Set<string>(failureReasons);
const rejectSet = new Set<string>(bookmarkRejectReasons);
const uuidPattern =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[1-5][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;
const timePattern = /^([01]\d|2[0-3]):[0-5]\d$/;

export class WelfareApiError extends Error {
  readonly code: string;

  constructor(code: string) {
    super(code);
    this.name = "WelfareApiError";
    this.code = code;
  }
}

function invalid(): never {
  throw new WelfareApiError("invalid_response");
}

function record(value: unknown, keys: string[]): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    invalid();
  }
  const candidate = value as Record<string, unknown>;
  if (Object.keys(candidate).sort().join(",") !== [...keys].sort().join(",")) {
    invalid();
  }
  return candidate;
}

function stringValue(value: unknown): string {
  if (typeof value !== "string") invalid();
  return value;
}

function uuid(value: unknown): string {
  if (typeof value !== "string" || !uuidPattern.test(value)) invalid();
  return value;
}

function origin(value: unknown): string {
  if (typeof value !== "string") invalid();
  let parsed: URL;
  try {
    parsed = new URL(value);
  } catch {
    invalid();
  }
  if (
    (parsed.protocol !== "http:" && parsed.protocol !== "https:") ||
    parsed.username ||
    parsed.password ||
    parsed.pathname !== "/" ||
    parsed.search ||
    parsed.hash ||
    parsed.origin !== value
  ) {
    invalid();
  }
  return value;
}

function timestamp(value: unknown): string | null {
  if (value === null) return null;
  if (typeof value !== "string" || Number.isNaN(Date.parse(value))) invalid();
  return value;
}

function parseCandidate(value: unknown): SiteCandidate {
  const item = record(value, ["title", "origin", "folderPath"]);
  if (
    !Array.isArray(item.folderPath) ||
    item.folderPath.some((part) => typeof part !== "string")
  ) {
    invalid();
  }
  return {
    title: stringValue(item.title),
    origin: origin(item.origin),
    folderPath: item.folderPath as string[],
  };
}

function parseRejected(value: unknown): RejectedBookmark {
  const item = record(value, ["title", "reason"]);
  if (typeof item.reason !== "string" || !rejectSet.has(item.reason)) invalid();
  return {
    title: stringValue(item.title),
    reason: item.reason as BookmarkRejectReason,
  };
}

export function parseBookmarkPreview(value: unknown): BookmarkPreview {
  const item = record(value, [
    "previewId",
    "candidates",
    "rejected",
    "duplicateCount",
  ]);
  if (
    !Array.isArray(item.candidates) ||
    !Array.isArray(item.rejected) ||
    typeof item.duplicateCount !== "number" ||
    !Number.isInteger(item.duplicateCount) ||
    item.duplicateCount < 0
  ) {
    invalid();
  }
  return {
    previewId: uuid(item.previewId),
    candidates: item.candidates.map(parseCandidate),
    rejected: item.rejected.map(parseRejected),
    duplicateCount: item.duplicateCount,
  };
}

export function parseSiteView(value: unknown): SiteView {
  const item = record(value, [
    "id",
    "title",
    "origin",
    "connectorAvailable",
    "state",
    "enabled",
    "localTime",
    "timezone",
    "nextRun",
    "lastRun",
    "reason",
  ]);
  if (
    typeof item.connectorAvailable !== "boolean" ||
    typeof item.enabled !== "boolean" ||
    typeof item.state !== "string" ||
    !stateSet.has(item.state) ||
    typeof item.localTime !== "string" ||
    !timePattern.test(item.localTime) ||
    typeof item.timezone !== "string" ||
    !item.timezone.trim() ||
    (item.reason !== null &&
      (typeof item.reason !== "string" || !reasonSet.has(item.reason)))
  ) {
    invalid();
  }
  return {
    id: uuid(item.id),
    title: stringValue(item.title),
    origin: origin(item.origin),
    connectorAvailable: item.connectorAvailable,
    state: item.state as SiteState,
    enabled: item.enabled,
    localTime: item.localTime,
    timezone: item.timezone,
    nextRun: timestamp(item.nextRun),
    lastRun: timestamp(item.lastRun),
    reason: item.reason as FailureReason | null,
  };
}

function errorCode(value: unknown): string {
  if (typeof value === "string" && /^[a-z0-9_]+$/.test(value)) return value;
  return "unknown";
}

async function call<T>(
  command: string,
  args: Record<string, unknown> | undefined,
  parse: (value: unknown) => T,
): Promise<T> {
  let value: unknown;
  try {
    value =
      args === undefined
        ? await invoke<unknown>(command)
        : await invoke<unknown>(command, args);
  } catch (error) {
    throw new WelfareApiError(errorCode(error));
  }
  try {
    return parse(value);
  } catch (error) {
    if (error instanceof WelfareApiError) throw error;
    throw new WelfareApiError("invalid_response");
  }
}

export async function previewBookmarks(): Promise<BookmarkPreview | null> {
  return call("welfare_checkin_preview_bookmarks", undefined, (value) =>
    value === null ? null : parseBookmarkPreview(value),
  );
}

export async function confirmCandidates(
  previewId: string,
  selectedIndices: number[],
): Promise<SiteView[]> {
  const id = uuid(previewId);
  if (
    !Array.isArray(selectedIndices) ||
    selectedIndices.length === 0 ||
    selectedIndices.some((index) => !Number.isInteger(index) || index < 0) ||
    new Set(selectedIndices).size !== selectedIndices.length
  ) {
    throw new WelfareApiError("invalid_selection");
  }
  return call(
    "welfare_checkin_confirm_candidates",
    { previewId: id, selectedIndices },
    (value) => {
      if (!Array.isArray(value)) invalid();
      return value.map(parseSiteView);
    },
  );
}

export async function listSites(): Promise<SiteView[]> {
  return call("welfare_checkin_list_sites", undefined, (value) => {
    if (!Array.isArray(value)) invalid();
    return value.map(parseSiteView);
  });
}

export async function setSchedule(
  id: string,
  enabled: boolean,
  localTime: string,
  timezone: string,
): Promise<SiteView> {
  if (!timePattern.test(localTime) || !timezone.trim()) {
    throw new WelfareApiError("invalid_input");
  }
  return call(
    "welfare_checkin_set_schedule",
    { id: uuid(id), enabled, localTime, timezone },
    parseSiteView,
  );
}

export async function removeSite(id: string): Promise<RemovalState> {
  return call("welfare_checkin_remove_site", { id: uuid(id) }, (value) => {
    if (value !== "removed" && value !== "pending_cleanup") invalid();
    return value;
  });
}
