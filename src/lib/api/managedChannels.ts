import { invoke } from "@tauri-apps/api/core";

export const CHANNEL_STATUS_ENABLED = 1;
export const CHANNEL_STATUS_MANUALLY_DISABLED = 2;

export interface ManagedChannel {
  id: number;
  name: string;
  status: number;
  type: number;
  group: string;
}

export interface ManagedChannelIntent {
  operationId: string;
}

export interface ManagedChannelStatusResult {
  channelId: number;
  status: number;
}

export interface StoredManagedChannelIntent {
  channelId: number;
  targetStatus: number;
  intentKey: string;
}

const PENDING_INTENT_KEY = "convia.managedChannel.pendingIntent.v1";

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isManagedChannel(value: unknown): value is ManagedChannel {
  return (
    isRecord(value) &&
    typeof value.id === "number" &&
    Number.isInteger(value.id) &&
    typeof value.name === "string" &&
    typeof value.status === "number" &&
    Number.isInteger(value.status) &&
    typeof value.type === "number" &&
    Number.isInteger(value.type) &&
    typeof value.group === "string"
  );
}

function isStoredIntent(value: unknown): value is StoredManagedChannelIntent {
  return (
    isRecord(value) &&
    typeof value.channelId === "number" &&
    Number.isInteger(value.channelId) &&
    value.channelId > 0 &&
    (value.targetStatus === CHANNEL_STATUS_ENABLED ||
      value.targetStatus === CHANNEL_STATUS_MANUALLY_DISABLED) &&
    typeof value.intentKey === "string" &&
    Boolean(value.intentKey)
  );
}

export async function listManagedChannels(): Promise<ManagedChannel[]> {
  const result = await invoke<unknown>("managed_channel_list");
  if (!Array.isArray(result) || !result.every(isManagedChannel)) {
    throw new Error("managed_channel_list_invalid");
  }
  return result;
}

export async function registerManagedChannelIntent(
  channelId: number,
  targetStatus: number,
  intentKey: string,
): Promise<ManagedChannelIntent> {
  const result = await invoke<unknown>("managed_channel_register_intent", {
    channelId,
    targetStatus,
    intentKey,
  });
  if (
    !isRecord(result) ||
    typeof result.operationId !== "string" ||
    !result.operationId.trim()
  ) {
    throw new Error("managed_channel_intent_invalid");
  }
  return { operationId: result.operationId };
}

export async function applyManagedChannelOperation(
  operationId: string,
  channelId: number,
  targetStatus: number,
): Promise<ManagedChannelStatusResult> {
  const result = await invoke<unknown>("managed_channel_apply_operation", {
    operationId,
    channelId,
    targetStatus,
  });
  if (
    !isRecord(result) ||
    typeof result.channelId !== "number" ||
    typeof result.status !== "number"
  ) {
    throw new Error("managed_channel_apply_invalid");
  }
  return {
    channelId: result.channelId,
    status: result.status,
  };
}

export function saveManagedChannelPendingIntent(
  intent: StoredManagedChannelIntent,
): void {
  try {
    localStorage.setItem(PENDING_INTENT_KEY, JSON.stringify(intent));
  } catch {
    // The in-memory intent still prevents duplicates during this session.
  }
}

export function loadManagedChannelPendingIntent(): StoredManagedChannelIntent | null {
  try {
    const raw = localStorage.getItem(PENDING_INTENT_KEY);
    if (!raw) return null;
    const parsed: unknown = JSON.parse(raw);
    return isStoredIntent(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

export function clearManagedChannelPendingIntent(): void {
  try {
    localStorage.removeItem(PENDING_INTENT_KEY);
  } catch {
    // Nothing else to clear when the WebView storage is unavailable.
  }
}

export function createManagedChannelIntentKey(): string {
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
