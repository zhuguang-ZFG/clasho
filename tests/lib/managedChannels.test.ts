import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import {
  readManagedChannelCredential,
  rebindManagedChannelCredential,
  registerManagedChannelCredential,
  revokeManagedChannelCredential,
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
