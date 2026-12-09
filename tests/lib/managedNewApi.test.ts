import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import { readManagedNewApiStatus } from "@/lib/api/managedNewApi";

describe("readManagedNewApiStatus", () => {
  beforeEach(() => invokeMock.mockReset());

  it("accepts an unavailable, unaccepted candidate without inventing a version", async () => {
    invokeMock.mockResolvedValue({
      state: "unavailable",
      reason: "managed_backend_candidate_unaccepted",
      version: null,
      executableSha256: null,
    });

    await expect(readManagedNewApiStatus()).resolves.toEqual({
      state: "unavailable",
      reason: "managed_backend_candidate_unaccepted",
      version: null,
      executableSha256: null,
    });
    expect(invokeMock).toHaveBeenCalledWith("managed_newapi_status");
  });

  it("accepts stopped only with a version and lowercase SHA-256", async () => {
    const status = {
      state: "stopped",
      reason: "verified_bundle_not_started",
      version: "v1.0.0-rc.52",
      executableSha256: "a".repeat(64),
    };
    invokeMock.mockResolvedValue(status);

    await expect(readManagedNewApiStatus()).resolves.toEqual(status);
  });

  it("reports a verified binary unavailable until a real process supervisor exists", async () => {
    const status = {
      state: "unavailable",
      reason: "runtime_supervisor_not_implemented",
      version: "v1.0.0-rc.52",
      executableSha256: "a".repeat(64),
    };
    invokeMock.mockResolvedValue(status);

    await expect(readManagedNewApiStatus()).resolves.toEqual(status);
  });

  it.each([
    {
      state: "ready",
      reason: "verified_bundle_not_started",
      version: "1",
      executableSha256: "a".repeat(64),
    },
    {
      state: "running",
      reason: "verified_bundle_not_started",
      version: "1",
      executableSha256: "a".repeat(64),
    },
    {
      state: "stopped",
      reason: "managed_backend_not_packaged",
      version: "1",
      executableSha256: "a".repeat(64),
    },
    {
      state: "stopped",
      reason: "verified_bundle_not_started",
      version: null,
      executableSha256: "a".repeat(64),
    },
    {
      state: "stopped",
      reason: "verified_bundle_not_started",
      version: "1",
      executableSha256: "A".repeat(64),
    },
    {
      state: "unavailable",
      reason: "unknown",
      version: null,
      executableSha256: null,
    },
    {
      state: "unavailable",
      reason: "managed_backend_not_packaged",
      version: "1",
      executableSha256: null,
    },
    {
      state: "unavailable",
      reason: "runtime_supervisor_not_implemented",
      version: null,
      executableSha256: null,
    },
    {
      state: "unavailable",
      reason: "managed_backend_not_packaged",
      version: null,
      executableSha256: null,
      pid: 42,
    },
    null,
  ])("rejects malformed or unsupported status %#", async (response) => {
    invokeMock.mockResolvedValue(response);

    await expect(readManagedNewApiStatus()).rejects.toThrow(
      "managed_newapi_status_invalid",
    );
  });
});
