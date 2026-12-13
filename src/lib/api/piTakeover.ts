import { invoke } from "@tauri-apps/api/core";

export const PI_TAKEOVER_PROFILE_ID = "default";
export const PI_GATEWAY_BASE_URL = "http://127.0.0.1:43921/v1";

export interface PiDefaults {
  provider: string | null;
  model: string | null;
}

export type PiTakeoverState = "none" | "active" | "conflict";

export interface PiTakeoverStatus {
  profileId: string;
  state: PiTakeoverState;
  activeGeneration: string | null;
  sourceDir: string | null;
  sourceDigest: string | null;
  defaultsBefore: PiDefaults | null;
  defaultsAfter: PiDefaults | null;
  saved: boolean;
  verified: boolean;
  reason: string | null;
}

export interface PiTakeoverPreview {
  previewId: string;
  profileId: string;
  sourceDir: string;
  sourceDigest: string;
  defaultsBefore: PiDefaults | null;
  defaultsAfter: PiDefaults | null;
  providerBefore: unknown | null;
  providerAfter: unknown;
  warnings: string[];
  verified: false;
}

export function readPiTakeoverStatus(
  profileId = PI_TAKEOVER_PROFILE_ID,
): Promise<PiTakeoverStatus> {
  return invoke<PiTakeoverStatus>("pi_takeover_status", { profileId });
}

export function previewPiTakeover(
  profileId: string,
  baseUrl: string,
  modelId: string,
): Promise<PiTakeoverPreview> {
  return invoke<PiTakeoverPreview>("pi_takeover_preview", {
    request: { profileId, sourceDir: null, baseUrl, modelId },
  });
}

export interface PiTakeoverIntent {
  operationId: string;
}

export interface StoredPiTakeoverIntent {
  profileId: string;
  previewId: string;
  intentKey: string;
}

const PENDING_INTENT_KEY = "convia.piTakeover.pendingIntent.v1";

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isStoredIntent(value: unknown): value is StoredPiTakeoverIntent {
  return (
    isRecord(value) &&
    typeof value.profileId === "string" &&
    Boolean(value.profileId) &&
    typeof value.previewId === "string" &&
    Boolean(value.previewId) &&
    typeof value.intentKey === "string" &&
    Boolean(value.intentKey)
  );
}

export function savePiTakeoverPendingIntent(
  intent: StoredPiTakeoverIntent,
): void {
  try {
    localStorage.setItem(PENDING_INTENT_KEY, JSON.stringify(intent));
  } catch {
    // The in-memory intent still prevents duplicates during this session.
  }
}

export function loadPiTakeoverPendingIntent(
  profileId: string,
): StoredPiTakeoverIntent | null {
  try {
    const raw = localStorage.getItem(PENDING_INTENT_KEY);
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    return isStoredIntent(parsed) && parsed.profileId === profileId
      ? parsed
      : null;
  } catch {
    return null;
  }
}

export function clearPiTakeoverPendingIntent(): void {
  try {
    localStorage.removeItem(PENDING_INTENT_KEY);
  } catch {
    // Nothing else to clear when the WebView storage is unavailable.
  }
}

export function createPiTakeoverIntentKey(): string {
  if (typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, (byte) =>
    byte.toString(16).padStart(2, "0"),
  ).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

export async function registerPiTakeoverIntent(
  profileId: string,
  previewId: string,
  intentKey: string,
): Promise<PiTakeoverIntent> {
  const result = await invoke<unknown>("pi_takeover_register_intent", {
    profileId,
    previewId,
    intentKey,
  });
  if (
    !isRecord(result) ||
    typeof result.operationId !== "string" ||
    !result.operationId.trim()
  ) {
    throw new Error("pi_takeover_intent_invalid");
  }
  return { operationId: result.operationId };
}

export function applyPiTakeoverOperation(
  operationId: string,
): Promise<PiTakeoverStatus> {
  return invoke<PiTakeoverStatus>("pi_takeover_apply_operation", {
    operationId,
  });
}

export function restorePiTakeover(
  profileId: string,
): Promise<PiTakeoverStatus> {
  return invoke<PiTakeoverStatus>("pi_takeover_restore", { profileId });
}
