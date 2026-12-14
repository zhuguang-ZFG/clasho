import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import {
  lookupManagedRequest,
  readManagedChannelCredential,
  rebindManagedChannelCredential,
  registerManagedChannelCredential,
  revokeManagedChannelCredential,
  testManagedChannel,
} from "@/lib/api/managedChannels";

const instance = "11111111-2222-4333-8444-555555555555";
const reference = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";

function credential() {
  return {
    binding: {
      credentialRef: reference,
      backendInstanceId: instance,
      channelId: 7,
      purpose: "channel_trial",
      state: "verified",
      createdAt: "2026-12-14T00:00:00Z",
      lastVerifiedAt: "2026-12-14T00:10:00Z",
    },
    pendingCleanup: false,
  };
}

describe("managed channel credential status", () => {
  beforeEach(() => invokeMock.mockReset());

  it("reads the binding through the read-only command", async () => {
    invokeMock.mockResolvedValue(credential());

    await expect(readManagedChannelCredential(7)).resolves.toEqual(
      credential(),
    );
    expect(invokeMock).toHaveBeenCalledWith(
      "managed_newapi_channel_credential",
      { channelId: 7 },
    );
  });

  it("accepts a channel without a binding and a pending cleanup", async () => {
    invokeMock.mockResolvedValue({ binding: null, pendingCleanup: false });
    await expect(readManagedChannelCredential(7)).resolves.toEqual({
      binding: null,
      pendingCleanup: false,
    });

    invokeMock.mockResolvedValue({
      binding: credential().binding,
      pendingCleanup: true,
    });
    await expect(readManagedChannelCredential(7)).resolves.toMatchObject({
      pendingCleanup: true,
    });
  });

  it("rejects malformed bindings and unknown fields", async () => {
    const cases = [
      { ...credential(), extra: true },
      {
        binding: { ...credential().binding, state: "trusted" },
        pendingCleanup: false,
      },
      {
        binding: {
          ...credential().binding,
          credentialRef: reference.toUpperCase(),
        },
        pendingCleanup: false,
      },
      {
        binding: { ...credential().binding, lastVerifiedAt: "yesterday" },
        pendingCleanup: false,
      },
      {
        binding: { ...credential().binding, purpose: "agent_trial" },
        pendingCleanup: false,
      },
      { binding: credential().binding, pendingCleanup: "yes" },
      { binding: null },
    ];
    for (const value of cases) {
      invokeMock.mockResolvedValue(value);
      await expect(readManagedChannelCredential(7)).rejects.toThrow(
        "managed_channel_credential_invalid",
      );
    }
  });

  it("refuses invalid channel ids without invoking the backend", async () => {
    for (const channelId of [0, -1, 1.5]) {
      await expect(readManagedChannelCredential(channelId)).rejects.toThrow(
        "managed_credential_invalid_channel",
      );
    }
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("registers and rebinds through the mutation commands", async () => {
    invokeMock.mockResolvedValue(credential());

    await expect(
      registerManagedChannelCredential(7, "sk-synthetic"),
    ).resolves.toEqual(credential());
    expect(invokeMock).toHaveBeenLastCalledWith(
      "managed_newapi_register_credential",
      { channelId: 7, token: "sk-synthetic" },
    );

    await expect(
      rebindManagedChannelCredential(7, "sk-replacement"),
    ).resolves.toEqual(credential());
    expect(invokeMock).toHaveBeenLastCalledWith(
      "managed_newapi_rebind_credential",
      { channelId: 7, token: "sk-replacement" },
    );
  });

  it("revokes the reference and reloads the empty status", async () => {
    invokeMock.mockResolvedValue({ binding: null, pendingCleanup: false });
    await expect(revokeManagedChannelCredential(7)).resolves.toEqual({
      binding: null,
      pendingCleanup: false,
    });
    expect(invokeMock).toHaveBeenCalledWith(
      "managed_newapi_revoke_credential",
      { channelId: 7 },
    );
  });

  it("rejects non-ASCII or whitespace tokens before invoking", async () => {
    for (const token of ["", "sk-token with space", "sk-令牌", "sk\nline"]) {
      await expect(registerManagedChannelCredential(7, token)).rejects.toThrow(
        "managed_credential_invalid_token",
      );
      await expect(rebindManagedChannelCredential(7, token)).rejects.toThrow(
        "managed_credential_invalid_token",
      );
    }
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe("managed diagnostics", () => {
  beforeEach(() => invokeMock.mockReset());

  it("validates probe results and channel ids", async () => {
    invokeMock.mockResolvedValue({
      success: true,
      timeMs: 42,
      errorCode: null,
      statusCode: null,
    });
    await expect(testManagedChannel(7)).resolves.toEqual({
      success: true,
      timeMs: 42,
      errorCode: null,
      statusCode: null,
    });
    expect(invokeMock).toHaveBeenCalledWith("managed_channel_test", {
      channelId: 7,
      model: null,
    });

    for (const value of [
      null,
      { success: true, timeMs: -1, errorCode: null, statusCode: null },
      {
        success: true,
        timeMs: 1,
        errorCode: null,
        statusCode: null,
        extra: true,
      },
    ]) {
      invokeMock.mockResolvedValue(value);
      await expect(testManagedChannel(7)).rejects.toThrow(
        "managed_channel_test_invalid",
      );
    }
    invokeMock.mockClear();
    await expect(testManagedChannel(0)).rejects.toThrow("invalid_channel_id");
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("validates request records and request ids", async () => {
    const record = {
      backendInstanceId: "11111111-2222-4333-8444-555555555555",
      requestId: "req-1",
      createdAt: 1797000000,
      channelId: 7,
      channelName: "alpha",
      modelName: "gpt-4o-mini",
      quota: 12,
      promptTokens: 3,
      completionTokens: 5,
      useTime: 40,
      isStream: true,
      upstreamRequestId: "up-1",
    };
    invokeMock.mockResolvedValue(record);
    await expect(lookupManagedRequest(" req-1 ")).resolves.toEqual(record);
    expect(invokeMock).toHaveBeenCalledWith("managed_request_lookup", {
      requestId: "req-1",
    });

    for (const value of [
      { ...record, extra: true },
      { ...record, channelId: -1 },
      { ...record, isStream: "yes" },
    ]) {
      invokeMock.mockResolvedValue(value);
      await expect(lookupManagedRequest("req-1")).rejects.toThrow(
        "managed_request_invalid",
      );
    }
    invokeMock.mockClear();
    for (const requestId of ["", "has space", "x".repeat(129)]) {
      await expect(lookupManagedRequest(requestId)).rejects.toThrow(
        "invalid_request_id",
      );
    }
    expect(invokeMock).not.toHaveBeenCalled();
  });
});
