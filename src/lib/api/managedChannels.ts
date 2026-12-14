import { Channel, invoke } from "@tauri-apps/api/core";

export const CHANNEL_STATUS_ENABLED = 1;
export const CHANNEL_STATUS_MANUALLY_DISABLED = 2;

export interface ManagedChannelUsage {
  requests: number;
  quota: number;
  tokens: number;
  lastUsedAt: number;
}

export interface ManagedChannel {
  id: number;
  name: string;
  status: number;
  type: number;
  group: string;
  models: string;
  baseUrl: string;
  keyConfigured: boolean;
  usageAvailable: boolean;
  usage: ManagedChannelUsage;
  testedAt: number;
  responseTimeMs: number;
}

export interface ManagedChannelTestResult {
  success: boolean;
  timeMs: number;
  errorCode: string | null;
  statusCode: number | null;
}

export interface ChannelTrialPreview {
  channelId: number;
  backendInstanceId: string;
  modelOptions: string[];
  configRevision: string;
  credentialRef: string | null;
  credentialVerified: boolean;
  canSend: boolean;
  reason: string | null;
}

export interface ChannelTrialStarted {
  trialId: string;
}

export type ChannelTrialEvent =
  | { kind: "started"; requestId: string | null }
  | { kind: "first_text"; elapsedMs: number }
  | { kind: "delta"; text: string }
  | {
      kind: "completed";
      requestId: string | null;
      upstreamModel: string | null;
      firstTextMs: number | null;
    }
  | { kind: "failed"; code: string }
  | { kind: "cancelled" };

export interface ManagedRequestRecord {
  backendInstanceId: string;
  requestId: string;
  createdAt: number;
  channelId: number;
  channelName: string;
  modelName: string;
  quota: number;
  promptTokens: number;
  completionTokens: number;
  useTime: number;
  isStream: boolean;
  upstreamRequestId: string;
}

export interface ManagedChannelIntent {
  operationId: string;
}

export interface ManagedChannelStatusResult {
  channelId: number;
  status: number;
}

export interface ManagedChannelCreateFields {
  name: string;
  type: number;
  group: string;
  models: string[];
  baseUrl: string;
  status: number;
}

export interface ManagedChannelUpdateFields {
  channelId: number;
  name: string;
  type: number;
  group: string;
  models: string[];
  baseUrl: string;
}

export interface StoredManagedChannelIntent {
  channelId: number | null;
  action: "status" | "delete" | "create" | "update";
  targetStatus: number | null;
  fields?: ManagedChannelCreateFields | ManagedChannelUpdateFields;
  intentKey: string;
}

export interface ManagedChannelDeleteResult {
  channelId: number;
  deleted: boolean;
}

export type ManagedCredentialState =
  | "unverified"
  | "verified"
  | "rejected"
  | "missing"
  | "vault_unavailable"
  | "vault_locked"
  | "pending_cleanup";

export interface ManagedCredentialBinding {
  credentialRef: string;
  backendInstanceId: string;
  channelId: number;
  purpose: "channel_trial";
  state: ManagedCredentialState;
  createdAt: string;
  lastVerifiedAt: string;
}

export interface ManagedChannelCredential {
  binding: ManagedCredentialBinding | null;
  pendingCleanup: boolean;
}

const CREDENTIAL_STATES: Record<ManagedCredentialState, true> = {
  unverified: true,
  verified: true,
  rejected: true,
  missing: true,
  vault_unavailable: true,
  vault_locked: true,
  pending_cleanup: true,
};
const CREDENTIAL_STATE_KEYS = [
  "backendInstanceId",
  "channelId",
  "createdAt",
  "credentialRef",
  "lastVerifiedAt",
  "purpose",
  "state",
].join(",");
const UUID_PATTERN =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

const PENDING_INTENT_KEY = "convia.managedChannel.pendingIntent.v1";

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isManagedChannelUsage(value: unknown): value is ManagedChannelUsage {
  return (
    isRecord(value) &&
    typeof value.requests === "number" &&
    Number.isInteger(value.requests) &&
    value.requests >= 0 &&
    typeof value.quota === "number" &&
    Number.isInteger(value.quota) &&
    value.quota >= 0 &&
    typeof value.tokens === "number" &&
    Number.isInteger(value.tokens) &&
    value.tokens >= 0 &&
    typeof value.lastUsedAt === "number" &&
    Number.isInteger(value.lastUsedAt) &&
    value.lastUsedAt >= 0
  );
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
    typeof value.group === "string" &&
    typeof value.keyConfigured === "boolean" &&
    typeof value.usageAvailable === "boolean" &&
    isManagedChannelUsage(value.usage) &&
    typeof value.testedAt === "number" &&
    Number.isInteger(value.testedAt) &&
    value.testedAt >= 0 &&
    typeof value.responseTimeMs === "number" &&
    Number.isInteger(value.responseTimeMs) &&
    value.responseTimeMs >= 0
  );
}

function isManagedChannelTestResult(
  value: unknown,
): value is ManagedChannelTestResult {
  return (
    isRecord(value) &&
    Object.keys(value).sort().join(",") ===
      "errorCode,statusCode,success,timeMs" &&
    typeof value.success === "boolean" &&
    typeof value.timeMs === "number" &&
    Number.isInteger(value.timeMs) &&
    value.timeMs >= 0 &&
    (value.errorCode === null || typeof value.errorCode === "string") &&
    (value.statusCode === null ||
      (typeof value.statusCode === "number" &&
        Number.isInteger(value.statusCode) &&
        value.statusCode >= 0))
  );
}

function isManagedRequestRecord(value: unknown): value is ManagedRequestRecord {
  const keys =
    "backendInstanceId,channelId,channelName,completionTokens,createdAt,isStream," +
    "modelName,promptTokens,quota,requestId,upstreamRequestId,useTime";
  return (
    isRecord(value) &&
    Object.keys(value).sort().join(",") === keys &&
    typeof value.backendInstanceId === "string" &&
    UUID_PATTERN.test(value.backendInstanceId) &&
    typeof value.requestId === "string" &&
    value.requestId.length > 0 &&
    typeof value.createdAt === "number" &&
    Number.isInteger(value.createdAt) &&
    value.createdAt >= 0 &&
    typeof value.channelId === "number" &&
    Number.isInteger(value.channelId) &&
    value.channelId >= 0 &&
    typeof value.channelName === "string" &&
    typeof value.modelName === "string" &&
    typeof value.quota === "number" &&
    Number.isInteger(value.quota) &&
    value.quota >= 0 &&
    typeof value.promptTokens === "number" &&
    Number.isInteger(value.promptTokens) &&
    value.promptTokens >= 0 &&
    typeof value.completionTokens === "number" &&
    Number.isInteger(value.completionTokens) &&
    value.completionTokens >= 0 &&
    typeof value.useTime === "number" &&
    Number.isInteger(value.useTime) &&
    value.useTime >= 0 &&
    typeof value.isStream === "boolean" &&
    typeof value.upstreamRequestId === "string"
  );
}

function isCreateFields(value: unknown): value is ManagedChannelCreateFields {
  return (
    isRecord(value) &&
    typeof value.name === "string" &&
    value.name.trim().length > 0 &&
    typeof value.type === "number" &&
    Number.isInteger(value.type) &&
    value.type > 0 &&
    typeof value.group === "string" &&
    Array.isArray(value.models) &&
    value.models.length > 0 &&
    value.models.every(
      (model) => typeof model === "string" && model.trim().length > 0,
    ) &&
    typeof value.baseUrl === "string" &&
    (value.status === CHANNEL_STATUS_ENABLED ||
      value.status === CHANNEL_STATUS_MANUALLY_DISABLED)
  );
}

function isCredentialBinding(
  value: unknown,
): value is ManagedCredentialBinding {
  if (!isRecord(value)) return false;
  if (Object.keys(value).sort().join(",") !== CREDENTIAL_STATE_KEYS) {
    return false;
  }
  return (
    typeof value.credentialRef === "string" &&
    UUID_PATTERN.test(value.credentialRef) &&
    typeof value.backendInstanceId === "string" &&
    UUID_PATTERN.test(value.backendInstanceId) &&
    typeof value.channelId === "number" &&
    Number.isInteger(value.channelId) &&
    value.channelId > 0 &&
    value.purpose === "channel_trial" &&
    typeof value.state === "string" &&
    value.state in CREDENTIAL_STATES &&
    typeof value.createdAt === "string" &&
    !Number.isNaN(Date.parse(value.createdAt)) &&
    typeof value.lastVerifiedAt === "string" &&
    !Number.isNaN(Date.parse(value.lastVerifiedAt))
  );
}

function isChannelCredential(
  value: unknown,
): value is ManagedChannelCredential {
  return (
    isRecord(value) &&
    Object.keys(value).sort().join(",") === "binding,pendingCleanup" &&
    (value.binding === null || isCredentialBinding(value.binding)) &&
    typeof value.pendingCleanup === "boolean"
  );
}

function isUpdateFields(value: unknown): value is ManagedChannelUpdateFields {
  return (
    isRecord(value) &&
    typeof value.channelId === "number" &&
    Number.isInteger(value.channelId) &&
    value.channelId > 0 &&
    typeof value.name === "string" &&
    value.name.trim().length > 0 &&
    typeof value.type === "number" &&
    Number.isInteger(value.type) &&
    value.type > 0 &&
    typeof value.group === "string" &&
    value.group.trim().length > 0 &&
    Array.isArray(value.models) &&
    value.models.length > 0 &&
    value.models.every(
      (model) => typeof model === "string" && model.trim().length > 0,
    ) &&
    typeof value.baseUrl === "string"
  );
}

function isStoredIntent(value: unknown): value is StoredManagedChannelIntent {
  if (
    !isRecord(value) ||
    typeof value.intentKey !== "string" ||
    !value.intentKey
  ) {
    return false;
  }
  // Intents stored before delete existed carry no action and are status flips.
  const action = value.action === undefined ? "status" : value.action;
  if (action === "create") {
    return value.channelId === null && isCreateFields(value.fields);
  }
  if (
    typeof value.channelId !== "number" ||
    !Number.isInteger(value.channelId) ||
    value.channelId <= 0
  ) {
    return false;
  }
  if (action === "update") {
    return (
      isUpdateFields(value.fields) && value.fields.channelId === value.channelId
    );
  }
  if (action === "delete") {
    return value.targetStatus === null || value.targetStatus === undefined;
  }
  return (
    action === "status" &&
    (value.targetStatus === CHANNEL_STATUS_ENABLED ||
      value.targetStatus === CHANNEL_STATUS_MANUALLY_DISABLED)
  );
}

function normalizeStoredIntent(
  value: StoredManagedChannelIntent,
): StoredManagedChannelIntent {
  if (value.action === "create") {
    return {
      channelId: null,
      action: "create",
      targetStatus: null,
      fields: value.fields,
      intentKey: value.intentKey,
    };
  }
  if (value.action === "update") {
    return {
      channelId: value.channelId,
      action: "update",
      targetStatus: null,
      fields: value.fields,
      intentKey: value.intentKey,
    };
  }
  return {
    channelId: value.channelId,
    action: value.action === "delete" ? "delete" : "status",
    targetStatus:
      value.action === "delete" ? null : (value.targetStatus ?? null),
    intentKey: value.intentKey,
  };
}

export async function listManagedChannels(): Promise<ManagedChannel[]> {
  const result = await invoke<unknown>("managed_channel_list");
  if (!Array.isArray(result) || !result.every(isManagedChannel)) {
    throw new Error("managed_channel_list_invalid");
  }
  return result;
}

/** Run one explicit administrator health probe for one managed channel. */
export async function testManagedChannel(
  channelId: number,
  model?: string,
): Promise<ManagedChannelTestResult> {
  if (!Number.isInteger(channelId) || channelId <= 0) {
    throw new Error("invalid_channel_id");
  }
  const trimmed = model?.trim() ?? "";
  if (trimmed.length > 128 || /[\u0000-\u001f\u007f]/.test(trimmed)) {
    throw new Error("invalid_channel_test_model");
  }
  const result = await invoke<unknown>("managed_channel_test", {
    channelId,
    model: trimmed || null,
  });
  if (!isManagedChannelTestResult(result)) {
    throw new Error("managed_channel_test_invalid");
  }
  return result;
}

/** Look up one consumed request by its backend request id. */
export async function lookupManagedRequest(
  requestId: string,
): Promise<ManagedRequestRecord> {
  const trimmed = requestId.trim();
  if (!/^[\x21-\x7e]{1,128}$/.test(trimmed)) {
    throw new Error("invalid_request_id");
  }
  const result = await invoke<unknown>("managed_request_lookup", {
    requestId: trimmed,
  });
  if (!isManagedRequestRecord(result)) {
    throw new Error("managed_request_invalid");
  }
  return result;
}

function isTrialPreview(value: unknown): value is ChannelTrialPreview {
  return (
    isRecord(value) &&
    Object.keys(value).sort().join(",") ===
      "backendInstanceId,canSend,channelId,configRevision,credentialRef,credentialVerified,modelOptions,reason" &&
    typeof value.channelId === "number" &&
    Number.isInteger(value.channelId) &&
    value.channelId > 0 &&
    typeof value.backendInstanceId === "string" &&
    UUID_PATTERN.test(value.backendInstanceId) &&
    Array.isArray(value.modelOptions) &&
    value.modelOptions.every((model) => typeof model === "string") &&
    typeof value.configRevision === "string" &&
    /^[0-9a-f]{64}$/.test(value.configRevision) &&
    (value.credentialRef === null ||
      (typeof value.credentialRef === "string" &&
        UUID_PATTERN.test(value.credentialRef))) &&
    typeof value.credentialVerified === "boolean" &&
    typeof value.canSend === "boolean" &&
    (value.reason === null || typeof value.reason === "string")
  );
}

export async function previewManagedChannelTrial(
  channelId: number,
): Promise<ChannelTrialPreview> {
  if (!Number.isInteger(channelId) || channelId <= 0) {
    throw new Error("invalid_channel_id");
  }
  const result = await invoke<unknown>("managed_channel_trial_preview", {
    channelId,
  });
  if (!isTrialPreview(result)) {
    throw new Error("managed_channel_trial_preview_invalid");
  }
  return result;
}

export interface ManagedChannelTrialStart {
  channelId: number;
  model: string;
  credentialRef: string;
  prompt: string;
  stream: boolean;
  configRevision: string;
}

export async function startManagedChannelTrial(
  input: ManagedChannelTrialStart,
  onEvent: Channel<ChannelTrialEvent>,
): Promise<ChannelTrialStarted> {
  if (!Number.isInteger(input.channelId) || input.channelId <= 0) {
    throw new Error("invalid_channel_id");
  }
  if (
    !input.model.trim() ||
    input.model.length > 128 ||
    /[\u0000-\u001f\u007f]/.test(input.model)
  ) {
    throw new Error("invalid_channel_test_model");
  }
  if (!UUID_PATTERN.test(input.credentialRef)) {
    throw new Error("invalid_credential_reference");
  }
  const promptBytes = new TextEncoder().encode(input.prompt).length;
  if (promptBytes === 0 || promptBytes > 4096) {
    throw new Error("invalid_trial_prompt");
  }
  if (!/^[0-9a-f]{64}$/.test(input.configRevision)) {
    throw new Error("invalid_config_revision");
  }
  const result = await invoke<unknown>("managed_channel_start_trial", {
    channelId: input.channelId,
    model: input.model,
    credentialRef: input.credentialRef,
    prompt: input.prompt,
    stream: input.stream,
    configRevision: input.configRevision,
    onEvent,
  });
  if (
    !isRecord(result) ||
    Object.keys(result).sort().join(",") !== "trialId" ||
    typeof result.trialId !== "string" ||
    !UUID_PATTERN.test(result.trialId)
  ) {
    throw new Error("managed_channel_trial_start_invalid");
  }
  return { trialId: result.trialId };
}

export async function cancelManagedChannelTrial(
  trialId: string,
): Promise<boolean> {
  if (!UUID_PATTERN.test(trialId)) {
    throw new Error("invalid_trial_id");
  }
  const result = await invoke<unknown>("managed_channel_cancel_trial", {
    trialId,
  });
  if (typeof result !== "boolean") {
    throw new Error("managed_channel_trial_cancel_invalid");
  }
  return result;
}

/** Read-only local credential binding for one managed channel. */
export async function readManagedChannelCredential(
  channelId: number,
): Promise<ManagedChannelCredential> {
  if (!Number.isInteger(channelId) || channelId <= 0) {
    throw new Error("managed_credential_invalid_channel");
  }
  const result = await invoke<unknown>("managed_newapi_channel_credential", {
    channelId,
  });
  if (!isChannelCredential(result)) {
    throw new Error("managed_channel_credential_invalid");
  }
  return result;
}

// NewAPI call tokens are printable ASCII; rejecting anything else here keeps
// whitespace and control bytes out of the request the backend builds.
function isCallToken(token: string): boolean {
  return (
    token.length > 0 && token.length <= 512 && /^[\x21-\x7e]+$/.test(token)
  );
}

async function mutateManagedChannelCredential(
  command: string,
  channelId: number,
  args: Record<string, unknown>,
): Promise<ManagedChannelCredential> {
  if (!Number.isInteger(channelId) || channelId <= 0) {
    throw new Error("managed_credential_invalid_channel");
  }
  const result = await invoke<unknown>(command, { channelId, ...args });
  if (!isChannelCredential(result)) {
    throw new Error("managed_channel_credential_invalid");
  }
  return result;
}

/** Verify and store a first token; the token is never returned. */
export function registerManagedChannelCredential(
  channelId: number,
  token: string,
): Promise<ManagedChannelCredential> {
  if (!isCallToken(token)) {
    return Promise.reject(new Error("managed_credential_invalid_token"));
  }
  return mutateManagedChannelCredential(
    "managed_newapi_register_credential",
    channelId,
    { token },
  );
}

/** Verify a replacement token and atomically replace the reference. */
export function rebindManagedChannelCredential(
  channelId: number,
  token: string,
): Promise<ManagedChannelCredential> {
  if (!isCallToken(token)) {
    return Promise.reject(new Error("managed_credential_invalid_token"));
  }
  return mutateManagedChannelCredential(
    "managed_newapi_rebind_credential",
    channelId,
    { token },
  );
}

/** Remove the binding and then the vault entry. */
export function revokeManagedChannelCredential(
  channelId: number,
): Promise<ManagedChannelCredential> {
  return mutateManagedChannelCredential(
    "managed_newapi_revoke_credential",
    channelId,
    {},
  );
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

export async function registerManagedChannelDeleteIntent(
  channelId: number,
  intentKey: string,
): Promise<ManagedChannelIntent> {
  const result = await invoke<unknown>(
    "managed_channel_register_delete_intent",
    {
      channelId,
      intentKey,
    },
  );
  if (
    !isRecord(result) ||
    typeof result.operationId !== "string" ||
    !result.operationId.trim()
  ) {
    throw new Error("managed_channel_intent_invalid");
  }
  return { operationId: result.operationId };
}

export async function applyManagedChannelDeleteOperation(
  operationId: string,
  channelId: number,
): Promise<ManagedChannelDeleteResult> {
  const result = await invoke<unknown>(
    "managed_channel_apply_delete_operation",
    {
      operationId,
      channelId,
    },
  );
  if (
    !isRecord(result) ||
    typeof result.channelId !== "number" ||
    result.deleted !== true
  ) {
    throw new Error("managed_channel_delete_invalid");
  }
  return {
    channelId: result.channelId,
    deleted: true,
  };
}

export async function registerManagedChannelCreateIntent(
  fields: ManagedChannelCreateFields,
  intentKey: string,
): Promise<ManagedChannelIntent> {
  const result = await invoke<unknown>(
    "managed_channel_register_create_intent",
    {
      input: fields,
      intentKey,
    },
  );
  if (
    !isRecord(result) ||
    typeof result.operationId !== "string" ||
    !result.operationId.trim()
  ) {
    throw new Error("managed_channel_intent_invalid");
  }
  return { operationId: result.operationId };
}

export async function applyManagedChannelCreateOperation(
  operationId: string,
  fields: ManagedChannelCreateFields,
  key: string,
): Promise<ManagedChannel> {
  const result = await invoke<unknown>(
    "managed_channel_apply_create_operation",
    {
      operationId,
      input: fields,
      key,
    },
  );
  if (!isManagedChannel(result)) {
    throw new Error("managed_channel_create_invalid");
  }
  return result;
}

export async function registerManagedChannelUpdateIntent(
  fields: ManagedChannelUpdateFields,
  intentKey: string,
): Promise<ManagedChannelIntent> {
  const result = await invoke<unknown>(
    "managed_channel_register_update_intent",
    {
      input: fields,
      intentKey,
    },
  );
  if (
    !isRecord(result) ||
    typeof result.operationId !== "string" ||
    !result.operationId.trim()
  ) {
    throw new Error("managed_channel_intent_invalid");
  }
  return { operationId: result.operationId };
}

export async function applyManagedChannelUpdateOperation(
  operationId: string,
  fields: ManagedChannelUpdateFields,
): Promise<ManagedChannel> {
  const result = await invoke<unknown>(
    "managed_channel_apply_update_operation",
    {
      operationId,
      input: fields,
    },
  );
  if (!isManagedChannel(result)) {
    throw new Error("managed_channel_update_invalid");
  }
  return result;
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
    return isStoredIntent(parsed) ? normalizeStoredIntent(parsed) : null;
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
