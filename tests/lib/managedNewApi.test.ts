import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import {
  readManagedNewApiStatus,
  startManagedNewApi,
  stopManagedNewApi,
} from "@/lib/api/managedNewApi";

const digest = "a".repeat(64);
const instance = "11111111-2222-3333-4444-555555555555";

function stopped() {
  return {
    state: "stopped",
    reason: "not_started",
    version: "v1.0.0-rc.52",
    executableSha256: digest,
    instanceId: null,
    port: null,
    lastVerifiedUnix: null,
  };
}

describe("managed NewAPI status", () => {
  beforeEach(() => invokeMock.mockReset());

  it("reads the lifecycle without starting anything", async () => {
    invokeMock.mockResolvedValue(stopped());

    await expect(readManagedNewApiStatus()).resolves.toEqual(stopped());
    expect(invokeMock).toHaveBeenCalledWith("managed_newapi_status");
  });

  it("accepts ready only with the verified instance, port and timestamp", async () => {
    const ready = {
      state: "ready",
      reason: "ready",
      version: "v1.0.0-rc.52",
      executableSha256: digest,
      instanceId: instance,
      port: 49152,
      lastVerifiedUnix: 1796912908,
    };
    invokeMock.mockResolvedValue(ready);

    await expect(readManagedNewApiStatus()).resolves.toEqual(ready);

    invokeMock.mockResolvedValue({ ...ready, port: null });
    await expect(readManagedNewApiStatus()).rejects.toThrow(
      "managed_newapi_status_invalid",
    );
  });

  it("starts and stops through explicit commands", async () => {
    invokeMock.mockResolvedValue(stopped());

    await startManagedNewApi();
    expect(invokeMock).toHaveBeenLastCalledWith("managed_newapi_start");

    await stopManagedNewApi();
    expect(invokeMock).toHaveBeenLastCalledWith("managed_newapi_stop");
  });

  it.each([
    { ...stopped(), state: "running" },
    { ...stopped(), reason: "" },
    { ...stopped(), reason: "Has Spaces" },
    { ...stopped(), executableSha256: "A".repeat(64) },
    { ...stopped(), instanceId: "not-a-uuid" },
    { ...stopped(), port: 0 },
    { ...stopped(), port: 70000 },
    { ...stopped(), port: 12.5 },
    { ...stopped(), lastVerifiedUnix: -1 },
    { ...stopped(), lastVerifiedUnix: 1.5 },
    { ...stopped(), version: "  " },
    { ...stopped(), extra: true },
    {
      state: "starting",
      reason: "starting",
      version: null,
      executableSha256: null,
      instanceId: null,
      port: null,
      lastVerifiedUnix: null,
    },
    null,
  ])("rejects malformed status %#", async (response) => {
    invokeMock.mockResolvedValue(response);

    await expect(readManagedNewApiStatus()).rejects.toThrow(
      "managed_newapi_status_invalid",
    );
  });
});
