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
}

export interface ExternalNewApiSnapshot {
  channels: ExternalNewApiChannel[];
  totalChannels: number;
  quota: string;
  requestsPerMinute: string;
  tokensPerMinute: string;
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
      "channels",
      "totalChannels",
      "quota",
      "requestsPerMinute",
      "tokensPerMinute",
    ]) ||
    !Array.isArray(value.channels) ||
    !Number.isSafeInteger(value.totalChannels) ||
    (value.totalChannels as number) < 0 ||
    typeof value.quota !== "string" ||
    typeof value.requestsPerMinute !== "string" ||
    typeof value.tokensPerMinute !== "string"
  ) {
    throw new Error("external_newapi_snapshot_invalid");
  }
  const channels = value.channels.map((channel) => {
    if (
      !isRecord(channel) ||
      !hasExactKeys(channel, ["id", "name", "status", "channelType"]) ||
      !Number.isSafeInteger(channel.id) ||
      (channel.id as number) <= 0 ||
      typeof channel.name !== "string" ||
      typeof channel.status !== "number" ||
      ![1, 2, 3].includes(channel.status) ||
      !Number.isSafeInteger(channel.channelType)
    ) {
      throw new Error("external_newapi_snapshot_invalid");
    }
    return {
      id: channel.id as number,
      name: channel.name,
      status: channel.status as 1 | 2 | 3,
      channelType: channel.channelType as number,
    };
  });
  return {
    channels,
    totalChannels: value.totalChannels as number,
    quota: value.quota,
    requestsPerMinute: value.requestsPerMinute,
    tokensPerMinute: value.tokensPerMinute,
  };
}

export async function readExternalNewApiStatus(): Promise<ExternalNewApiStatus> {
  return parseStatus(await invoke("external_newapi_status"));
}

export async function connectExternalNewApi(
  baseUrl: string,
  accessToken: string,
): Promise<ExternalNewApiSnapshot> {
  return parseSnapshot(
    await invoke("external_newapi_connect", { baseUrl, accessToken }),
  );
}

export async function refreshExternalNewApi(): Promise<ExternalNewApiSnapshot> {
  return parseSnapshot(await invoke("external_newapi_refresh"));
}

export async function setExternalNewApiChannelEnabled(
  channelId: number,
  enabled: boolean,
): Promise<ExternalNewApiSnapshot> {
  return parseSnapshot(
    await invoke("external_newapi_set_channel_enabled", { channelId, enabled }),
  );
}

export async function disconnectExternalNewApi(): Promise<ExternalNewApiStatus> {
  return parseStatus(await invoke("external_newapi_disconnect"));
}
