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

export function applyPiTakeover(
  profileId: string,
  previewId: string,
): Promise<PiTakeoverStatus> {
  return invoke<PiTakeoverStatus>("pi_takeover_apply", {
    profileId,
    previewId,
  });
}

export function restorePiTakeover(
  profileId: string,
): Promise<PiTakeoverStatus> {
  return invoke<PiTakeoverStatus>("pi_takeover_restore", { profileId });
}
