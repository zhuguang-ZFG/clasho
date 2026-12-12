import { invoke } from "@tauri-apps/api/core";

export interface ExternalNewApiStatus {
  configured: boolean;
  baseUrl: string | null;
}

export interface ExternalNewApiChannel {
  id: number;
  name: string;
  status: 1 | 2 | 3;
  channelType: number;
  models: string[] | null;
  group: string | null;
}

export interface ExternalNewApiSnapshot {
  management: boolean;
  model: boolean;
  models: string[] | null;
  observedAt: string;
  channels: ExternalNewApiChannel[];
  totalChannels: number;
  quota: string | null;
  requestsPerMinute: string | null;
  tokensPerMinute: string | null;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function hasExactKeys(value: Record<string, unknown>, keys: string[]): boolean {
  return (
    Object.keys(value).length === keys.length &&
    keys.every((key) => Object.prototype.hasOwnProperty.call(value, key))
  );
}

function parseStatus(value: unknown): ExternalNewApiStatus {
  if (
    !isRecord(value) ||
    !hasExactKeys(value, ["configured", "baseUrl"]) ||
    typeof value.configured !== "boolean" ||
    (value.configured
      ? typeof value.baseUrl !== "string"
      : value.baseUrl !== null)
  ) {
    throw new Error("external_newapi_status_invalid");
  }
  return {
    configured: value.configured as boolean,
    baseUrl: value.baseUrl as string | null,
  };
}

function parseSnapshot(value: unknown): ExternalNewApiSnapshot {
  if (
    !isRecord(value) ||
    !hasExactKeys(value, [
      "management",
      "model",
      "models",
      "observedAt",
      "channels",
      "totalChannels",
      "quota",
      "requestsPerMinute",
      "tokensPerMinute",
    ]) ||
    typeof value.management !== "boolean" ||
    typeof value.model !== "boolean" ||
    !(value.model
      ? Array.isArray(value.models) &&
        value.models.every((model) => typeof model === "string")
      : value.models === null) ||
    typeof value.observedAt !== "string" ||
    Number.isNaN(Date.parse(value.observedAt as string)) ||
    !Array.isArray(value.channels) ||
    !Number.isSafeInteger(value.totalChannels) ||
    (value.totalChannels as number) < 0 ||
    (value.quota !== null && typeof value.quota !== "string") ||
    (value.requestsPerMinute !== null &&
      typeof value.requestsPerMinute !== "string") ||
    (value.tokensPerMinute !== null &&
      typeof value.tokensPerMinute !== "string")
  ) {
    throw new Error("external_newapi_snapshot_invalid");
  }
  const channels = value.channels.map((channel) => {
    if (
      !isRecord(channel) ||
      !hasExactKeys(channel, [
        "id",
        "name",
        "status",
        "channelType",
        "models",
        "group",
      ]) ||
      !Number.isSafeInteger(channel.id) ||
      (channel.id as number) <= 0 ||
      typeof channel.name !== "string" ||
      typeof channel.status !== "number" ||
      ![1, 2, 3].includes(channel.status) ||
      !Number.isSafeInteger(channel.channelType) ||
      !(
        channel.models === null ||
        (Array.isArray(channel.models) &&
          channel.models.every((model) => typeof model === "string"))
      ) ||
      !(channel.group === null || typeof channel.group === "string")
    ) {
      throw new Error("external_newapi_snapshot_invalid");
    }
    return {
      id: channel.id as number,
      name: channel.name,
      status: channel.status as 1 | 2 | 3,
      channelType: channel.channelType as number,
      models: channel.models as string[] | null,
      group: channel.group as string | null,
    };
  });
  return {
    management: value.management as boolean,
    model: value.model as boolean,
    models: value.models as string[] | null,
    observedAt: value.observedAt as string,
    channels,
    totalChannels: value.totalChannels as number,
    quota: value.quota as string | null,
    requestsPerMinute: value.requestsPerMinute as string | null,
    tokensPerMinute: value.tokensPerMinute as string | null,
  };
}

export async function readExternalNewApiStatus(): Promise<ExternalNewApiStatus> {
  return parseStatus(await invoke("external_newapi_status"));
}

export async function connectExternalNewApi(
  baseUrl: string,
  accessToken: string | null,
  modelToken: string | null,
): Promise<ExternalNewApiSnapshot> {
  return parseSnapshot(
    await invoke("external_newapi_connect", {
      baseUrl,
      accessToken,
      modelToken,
    }),
  );
}

export async function refreshExternalNewApi(): Promise<ExternalNewApiSnapshot> {
  return parseSnapshot(await invoke("external_newapi_refresh"));
}

export async function disconnectExternalNewApi(): Promise<ExternalNewApiStatus> {
  return parseStatus(await invoke("external_newapi_disconnect"));
}
