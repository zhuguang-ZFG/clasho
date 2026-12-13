import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import { ChannelsPane } from "@/components/workbench/ChannelsPane";

const managedStopped = {
  state: "stopped",
  reason: "not_started",
  version: "v1.0.0-rc.52",
  executableSha256: "a".repeat(64),
  instanceId: null,
  port: null,
  lastVerifiedUnix: null,
};

const managementSnapshot = {
  management: true,
  model: true,
  models: ["authorized-a", "authorized-b"],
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

beforeEach(() => invokeMock.mockReset());

describe("read-only channels page", () => {
  it("points to settings when no external instance is configured", async () => {
    invokeMock.mockImplementation((command: string) =>
      command === "external_newapi_status"
        ? Promise.resolve({ configured: false, baseUrl: null })
        : Promise.resolve(),
    );
    const navigateSettings = vi.fn();
    render(<ChannelsPane desktop onNavigateSettings={navigateSettings} />);

    expect(
      await screen.findByText("workbench.channelsConnectHint"),
    ).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", {
        name: /workbench.channelsOpenSettings/,
      }),
    );
    expect(navigateSettings).toHaveBeenCalledTimes(1);
    expect(invokeMock).not.toHaveBeenCalledWith("external_newapi_refresh");
  });

  it("shows management channels and usage without edit or trial actions", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "external_newapi_status")
        return Promise.resolve({
          configured: true,
          baseUrl: "https://newapi.example.test",
        });
      if (command === "external_newapi_refresh")
        return Promise.resolve(managementSnapshot);
      if (command === "managed_newapi_status")
        return Promise.resolve(managedStopped);
      return Promise.resolve();
    });
    render(<ChannelsPane desktop onNavigateSettings={vi.fn()} />);

    expect(await screen.findByText("Primary")).toBeInTheDocument();
    expect(screen.getByText("https://newapi.example.test")).toBeInTheDocument();
    expect(
      screen.getByText("workbench.externalNewApiUsage"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.externalNewApiChannelCount"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.externalNewApiObservedAt"),
    ).toBeInTheDocument();
    expect(screen.getByText("gpt-4, gpt-4o")).toBeInTheDocument();
    expect(screen.getByText("default")).toBeInTheDocument();
    expect(
      screen.getByText("workbench.externalNewApiManagementCapability"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.externalNewApiModelCapability"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /trial|disable|edit/i }),
    ).not.toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalledWith(
      "external_newapi_set_channel_enabled",
      expect.anything(),
    );
  });

  it("reports auto-disabled and disabled channels with unconfirmed metadata", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "external_newapi_status")
        return Promise.resolve({
          configured: true,
          baseUrl: "https://newapi.example.test",
        });
      if (command === "external_newapi_refresh")
        return Promise.resolve({
          ...managementSnapshot,
          totalChannels: 3,
          channels: [
            {
              id: 8,
              name: "Backup",
              status: 3,
              channelType: 2,
              models: null,
              group: null,
            },
            {
              id: 9,
              name: "Paused",
              status: 2,
              channelType: 2,
              models: [],
              group: " ",
            },
          ],
        });
      if (command === "managed_newapi_status")
        return Promise.resolve(managedStopped);
      return Promise.resolve();
    });
    render(<ChannelsPane desktop onNavigateSettings={vi.fn()} />);

    expect(await screen.findByText("Backup")).toBeInTheDocument();
    expect(
      screen.getByText("workbench.externalNewApiChannelAutoDisabled"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.externalNewApiChannelDisabled"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.externalNewApiChannelShown"),
    ).toBeInTheDocument();
    expect(screen.getAllByText("workbench.externalNewApiUnknown")).toHaveLength(
      4,
    );
  });

  it("keeps the model capability visible when management is unavailable", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "external_newapi_status")
        return Promise.resolve({
          configured: true,
          baseUrl: "https://newapi.example.test",
        });
      if (command === "external_newapi_refresh")
        return Promise.resolve({
          management: false,
          model: true,
          models: ["model-only-model"],
          observedAt: "2026-12-12T00:00:00Z",
          channels: [],
          totalChannels: 0,
          quota: null,
          requestsPerMinute: null,
          tokensPerMinute: null,
        });
      if (command === "managed_newapi_status")
        return Promise.resolve(managedStopped);
      return Promise.resolve();
    });
    render(<ChannelsPane desktop onNavigateSettings={vi.fn()} />);

    expect(
      await screen.findByText("workbench.channelsManagementUnavailable"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.externalNewApiModelCapability"),
    ).toBeInTheDocument();
    expect(screen.getByText("model-only-model")).toBeInTheDocument();
    expect(screen.queryByText("Primary")).not.toBeInTheDocument();
    expect(
      screen.queryByText("workbench.externalNewApiChannelCount"),
    ).not.toBeInTheDocument();
  });

  it("does not offer settings when the status command itself fails", async () => {
    let attempts = 0;
    invokeMock.mockImplementation((command: string) => {
      if (command === "managed_newapi_status")
        return Promise.resolve(managedStopped);
      if (command !== "external_newapi_status") return Promise.resolve();
      attempts += 1;
      return attempts === 1
        ? Promise.reject("external_newapi_network_failed")
        : Promise.resolve({ configured: false, baseUrl: null });
    });
    render(<ChannelsPane desktop onNavigateSettings={vi.fn()} />);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.externalNewApiErrorNetwork",
    );
    expect(
      screen.queryByText("https://newapi.example.test"),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", {
        name: /workbench.channelsOpenSettings/,
      }),
    ).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "common.retry" }));
    expect(
      await screen.findByText("workbench.channelsConnectHint"),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", {
        name: /workbench.channelsOpenSettings/,
      }),
    ).toBeInTheDocument();
  });

  it("clears previously loaded channels when a later refresh fails", async () => {
    let refreshes = 0;
    invokeMock.mockImplementation((command: string) => {
      if (command === "external_newapi_status")
        return Promise.resolve({
          configured: true,
          baseUrl: "https://newapi.example.test",
        });
      if (command === "external_newapi_refresh") {
        refreshes += 1;
        return refreshes === 1
          ? Promise.resolve(managementSnapshot)
          : Promise.reject(new Error("network"));
      }
      if (command === "managed_newapi_status")
        return Promise.resolve(managedStopped);
      return Promise.resolve();
    });
    render(<ChannelsPane desktop onNavigateSettings={vi.fn()} />);

    expect(await screen.findByText("Primary")).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", {
        name: /workbench.externalNewApiRefresh/,
      }),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.externalNewApiFailed",
    );
    expect(screen.queryByText("Primary")).not.toBeInTheDocument();
    expect(screen.getByText("https://newapi.example.test")).toBeInTheDocument();
  });

  it("reports a failed refresh without inventing channel data", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "external_newapi_status")
        return Promise.resolve({
          configured: true,
          baseUrl: "https://newapi.example.test",
        });
      if (command === "external_newapi_refresh")
        return Promise.reject(new Error("network"));
      if (command === "managed_newapi_status")
        return Promise.resolve(managedStopped);
      return Promise.resolve();
    });
    render(<ChannelsPane desktop onNavigateSettings={vi.fn()} />);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.externalNewApiFailed",
    );
    expect(screen.queryByText("Primary")).not.toBeInTheDocument();
  });
});
