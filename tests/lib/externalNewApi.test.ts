import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import {
  connectExternalNewApi,
  disconnectExternalNewApi,
  externalNewApiFailureKey,
  readExternalNewApiStatus,
  refreshExternalNewApi,
} from "@/lib/api/externalNewApi";

const snapshot = {
  management: true,
  model: false,
  models: null,
  observedAt: "2026-12-12T00:00:00Z",
  channels: [
    {
      id: 7,
      name: "Primary",
      status: 1,
      channelType: 2,
      models: ["gpt-4", "gpt-4o"],
      group: "default",
    },
  ],
  totalChannels: 1,
  quota: "123",
  requestsPerMinute: "4",
  tokensPerMinute: "5",
};

describe("external NewAPI commands", () => {
  beforeEach(() => invokeMock.mockReset());

  it("maps stable failure codes and falls back for unknown errors", () => {
    expect(
      externalNewApiFailureKey("external_newapi_authentication_failed"),
    ).toBe("workbench.externalNewApiErrorAuthentication");
    expect(externalNewApiFailureKey("external_newapi_network_failed")).toBe(
      "workbench.externalNewApiErrorNetwork",
    );
    expect(externalNewApiFailureKey("external_newapi_url_invalid")).toBe(
      "workbench.externalNewApiErrorUrl",
    );
    expect(externalNewApiFailureKey(new Error("boom"))).toBe(
      "workbench.externalNewApiFailed",
    );
    expect(externalNewApiFailureKey("toString")).toBe(
      "workbench.externalNewApiFailed",
    );
  });

  it("reads connection state without initiating a connection", async () => {
    const status = { configured: true, baseUrl: "https://newapi.example.test" };
    invokeMock.mockResolvedValue(status);

    await expect(readExternalNewApiStatus()).resolves.toEqual(status);
    expect(invokeMock).toHaveBeenCalledWith("external_newapi_status");
  });

  it("connects explicitly and returns only the typed channel snapshot", async () => {
    invokeMock.mockResolvedValue(snapshot);

    const result = await connectExternalNewApi(
      "https://newapi.example.test",
      "admin-session-token",
      "model-api-key",
    );

    expect(invokeMock).toHaveBeenCalledWith("external_newapi_connect", {
      baseUrl: "https://newapi.example.test",
      accessToken: "admin-session-token",
      modelToken: "model-api-key",
    });
    expect(result.channels[0]).toEqual({
      id: 7,
      name: "Primary",
      status: 1,
      channelType: 2,
      models: ["gpt-4", "gpt-4o"],
      group: "default",
    });
    expect(JSON.stringify(result)).not.toContain("key");
  });

  it("refreshes and disconnects through explicit commands", async () => {
    invokeMock.mockResolvedValue(snapshot);
    await refreshExternalNewApi();
    expect(invokeMock).toHaveBeenLastCalledWith("external_newapi_refresh");

    const status = { configured: false, baseUrl: null };
    invokeMock.mockResolvedValue(status);
    await expect(disconnectExternalNewApi()).resolves.toEqual(status);
    expect(invokeMock).toHaveBeenLastCalledWith("external_newapi_disconnect");
  });

  it("rejects malformed status and snapshots", async () => {
    invokeMock.mockResolvedValue({ configured: true, baseUrl: 9 });
    await expect(readExternalNewApiStatus()).rejects.toThrow(
      "external_newapi_status_invalid",
    );

    invokeMock.mockResolvedValue({
      configured: false,
      baseUrl: null,
      token: "secret",
    });
    await expect(readExternalNewApiStatus()).rejects.toThrow(
      "external_newapi_status_invalid",
    );

    invokeMock.mockResolvedValue({ ...snapshot, channels: [{ id: "7" }] });
    await expect(refreshExternalNewApi()).rejects.toThrow(
      "external_newapi_snapshot_invalid",
    );

    invokeMock.mockResolvedValue({
      ...snapshot,
      channels: [{ ...snapshot.channels[0], models: "gpt-4" }],
    });
    await expect(refreshExternalNewApi()).rejects.toThrow(
      "external_newapi_snapshot_invalid",
    );

    invokeMock.mockResolvedValue({
      ...snapshot,
      channels: [{ ...snapshot.channels[0], group: 7 }],
    });
    await expect(refreshExternalNewApi()).rejects.toThrow(
      "external_newapi_snapshot_invalid",
    );

    invokeMock.mockResolvedValue({
      ...snapshot,
      channels: [{ ...snapshot.channels[0], key: "secret" }],
    });
    await expect(refreshExternalNewApi()).rejects.toThrow(
      "external_newapi_snapshot_invalid",
    );

    invokeMock.mockResolvedValue({
      ...snapshot,
      channels: [{ ...snapshot.channels[0], models: null, group: null }],
    });
    await expect(refreshExternalNewApi()).resolves.toMatchObject({
      channels: [{ models: null, group: null }],
    });

    invokeMock.mockResolvedValue({
      ...snapshot,
      extra: "not part of the contract",
    });
    await expect(refreshExternalNewApi()).rejects.toThrow(
      "external_newapi_snapshot_invalid",
    );

    invokeMock.mockResolvedValue({ ...snapshot, management: undefined });
    await expect(refreshExternalNewApi()).rejects.toThrow(
      "external_newapi_snapshot_invalid",
    );

    invokeMock.mockResolvedValue({ ...snapshot, model: true, models: null });
    await expect(refreshExternalNewApi()).rejects.toThrow(
      "external_newapi_snapshot_invalid",
    );

    invokeMock.mockResolvedValue({ ...snapshot, models: ["gpt-4"] });
    await expect(refreshExternalNewApi()).rejects.toThrow(
      "external_newapi_snapshot_invalid",
    );

    invokeMock.mockResolvedValue({ ...snapshot, observedAt: "not-a-date" });
    await expect(refreshExternalNewApi()).rejects.toThrow(
      "external_newapi_snapshot_invalid",
    );

    invokeMock.mockResolvedValue({
      ...snapshot,
      management: false,
      quota: null,
      requestsPerMinute: null,
      tokensPerMinute: null,
      channels: [],
      totalChannels: 0,
    });
    await expect(refreshExternalNewApi()).resolves.toMatchObject({
      management: false,
      model: false,
      channels: [],
      quota: null,
    });
  });
});
