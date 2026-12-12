import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import { ManagedBackendSettings } from "@/components/workbench/ManagedBackendSettings";

const digest = "a".repeat(64);

function status(overrides: Record<string, unknown> = {}) {
  return {
    state: "stopped",
    reason: "not_started",
    version: "v1.0.0-rc.52",
    executableSha256: digest,
    instanceId: null,
    port: null,
    lastVerifiedUnix: null,
    ...overrides,
  };
}

beforeEach(() => invokeMock.mockReset());

describe("managed NewAPI settings", () => {
  it("disables managed actions while a status retry is pending", async () => {
    let statusCalls = 0;
    let resolveRetry: ((value: unknown) => void) | undefined;
    const retryRead = new Promise<unknown>((resolve) => {
      resolveRetry = resolve;
    });
    invokeMock.mockImplementation((command: string) => {
      if (command === "managed_newapi_status") {
        statusCalls += 1;
        if (statusCalls === 1) return Promise.resolve(status());
        return retryRead;
      }
      if (command === "managed_newapi_start")
        return Promise.reject(new Error("start failed"));
      if (command === "external_newapi_status")
        return Promise.resolve({ configured: false, baseUrl: null });
      return Promise.resolve();
    });
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    const start = await screen.findByRole("button", {
      name: /workbench.managedBackendStart/,
    });
    await waitFor(() => expect(start).toBeEnabled());
    fireEvent.click(start);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.snapshotReadError",
    );

    fireEvent.click(screen.getByRole("button", { name: "common.retry" }));
    await waitFor(() => expect(start).toBeDisabled());

    await act(async () => {
      resolveRetry?.(status());
    });
    expect(
      await screen.findByText("workbench.managedBackendStopped"),
    ).toBeInTheDocument();
  });

  it("retries a failed managed status read", async () => {
    let attempts = 0;
    invokeMock.mockImplementation((command: string) => {
      if (command === "managed_newapi_status") {
        attempts += 1;
        return attempts === 1
          ? Promise.reject(new Error("status unavailable"))
          : Promise.resolve(status());
      }
      if (command === "external_newapi_status")
        return Promise.resolve({ configured: false, baseUrl: null });
      return Promise.resolve();
    });
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.snapshotReadError",
    );
    fireEvent.click(screen.getByRole("button", { name: "common.retry" }));

    expect(
      await screen.findByText("workbench.managedBackendStopped"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "common.retry" }),
    ).not.toBeInTheDocument();
  });

  it("retries a failed external status read", async () => {
    let attempts = 0;
    invokeMock.mockImplementation((command: string) => {
      if (command === "managed_newapi_status") return Promise.resolve(status());
      if (command === "external_newapi_status") {
        attempts += 1;
        return attempts === 1
          ? Promise.reject(new Error("status unavailable"))
          : Promise.resolve({ configured: false, baseUrl: null });
      }
      return Promise.resolve();
    });
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.externalNewApiFailed",
    );
    fireEvent.click(screen.getByRole("button", { name: "common.retry" }));

    expect(
      await screen.findByText("workbench.externalNewApiNotConnected"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "common.retry" }),
    ).not.toBeInTheDocument();
  });

  it("shows the latest status retry failure", async () => {
    let attempts = 0;
    invokeMock.mockImplementation((command: string) => {
      if (command === "managed_newapi_status") return Promise.resolve(status());
      if (command === "external_newapi_status") {
        attempts += 1;
        return attempts === 1
          ? Promise.reject("external_newapi_network_failed")
          : Promise.reject("external_newapi_secure_storage_unavailable");
      }
      return Promise.resolve();
    });
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.externalNewApiErrorNetwork",
    );
    fireEvent.click(screen.getByRole("button", { name: "common.retry" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.externalNewApiErrorStorage",
    );
    expect(
      screen.queryByText("workbench.externalNewApiErrorNetwork"),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "common.retry" }),
    ).toBeInTheDocument();
  });

  it("replaces a status failure with a newer operation failure", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "managed_newapi_status") return Promise.resolve(status());
      if (command === "external_newapi_status")
        return Promise.reject("external_newapi_network_failed");
      if (command === "external_newapi_connect")
        return Promise.reject("external_newapi_authentication_failed");
      return Promise.resolve();
    });
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.externalNewApiErrorNetwork",
    );
    fireEvent.change(
      await screen.findByLabelText("workbench.externalNewApiUrl"),
      {
        target: { value: "https://newapi.example.test" },
      },
    );
    fireEvent.change(
      screen.getByLabelText("workbench.externalNewApiAccessToken"),
      { target: { value: "admin-token" } },
    );
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.externalNewApiConnect" }),
    );

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.externalNewApiErrorAuthentication",
    );
    expect(
      screen.queryByText("workbench.externalNewApiErrorNetwork"),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "common.retry" }),
    ).not.toBeInTheDocument();
  });

  it("clears a failed status read after a successful connect", async () => {
    let statusAttempts = 0;
    invokeMock.mockImplementation((command: string) => {
      if (command === "managed_newapi_status") return Promise.resolve(status());
      if (command === "external_newapi_status") {
        statusAttempts += 1;
        return statusAttempts === 1
          ? Promise.reject(new Error("status unavailable"))
          : Promise.resolve({
              configured: true,
              baseUrl: "https://newapi.example.test",
            });
      }
      if (command === "external_newapi_connect")
        return Promise.resolve({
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
              models: ["gpt-4"],
              group: "default",
            },
          ],
          totalChannels: 1,
          quota: "1",
          requestsPerMinute: "2",
          tokensPerMinute: "3",
        });
      return Promise.resolve();
    });
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    expect(await screen.findByRole("alert")).toBeInTheDocument();
    fireEvent.change(
      await screen.findByLabelText("workbench.externalNewApiUrl"),
      {
        target: { value: "https://newapi.example.test" },
      },
    );
    fireEvent.change(
      screen.getByLabelText("workbench.externalNewApiAccessToken"),
      { target: { value: "admin-token" } },
    );
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.externalNewApiConnect" }),
    );

    expect(
      await screen.findByText("workbench.externalNewApiConnected"),
    ).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "common.retry" }),
    ).not.toBeInTheDocument();
    expect(screen.getByText("Primary")).toBeInTheDocument();
  });

  it("keeps external credentials separate from the managed instance controls", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "managed_newapi_status") return Promise.resolve(status());
      if (command === "external_newapi_status")
        return Promise.resolve({ configured: false, baseUrl: null });
      return Promise.resolve();
    });
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    await screen.findByText("workbench.managedBackendStopped");
    expect(
      await screen.findByText("workbench.externalNewApiNotConnected"),
    ).toBeInTheDocument();
    expect(
      screen.getByLabelText("workbench.externalNewApiAccessToken"),
    ).toHaveAttribute("type", "password");
    expect(
      screen.getByLabelText("workbench.externalNewApiModelToken"),
    ).toHaveAttribute("type", "password");
    expect(invokeMock).not.toHaveBeenCalledWith(
      "external_newapi_connect",
      expect.anything(),
    );
  });

  it("connects only after explicit input and clears the token field on success", async () => {
    const snapshot = {
      management: true,
      model: true,
      models: ["gpt-4"],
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
    invokeMock.mockImplementation((command: string) => {
      if (command === "managed_newapi_status") return Promise.resolve(status());
      if (command === "external_newapi_status")
        return Promise.resolve({
          configured: true,
          baseUrl: "https://newapi.example.test",
        });
      if (command === "external_newapi_connect")
        return Promise.resolve(snapshot);
      return Promise.resolve();
    });
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    const url = await screen.findByLabelText("workbench.externalNewApiUrl");
    const token = screen.getByLabelText("workbench.externalNewApiAccessToken");
    const modelToken = screen.getByLabelText(
      "workbench.externalNewApiModelToken",
    );
    fireEvent.change(url, { target: { value: "https://newapi.example.test" } });
    fireEvent.change(token, { target: { value: "admin-access-token" } });
    fireEvent.change(modelToken, { target: { value: "model-api-key" } });
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.externalNewApiConnect" }),
    );

    await screen.findByText("workbench.externalNewApiConnected");
    expect(invokeMock).toHaveBeenCalledWith("external_newapi_connect", {
      baseUrl: "https://newapi.example.test",
      accessToken: "admin-access-token",
      modelToken: "model-api-key",
    });
    expect(token).toHaveValue("");
    expect(modelToken).toHaveValue("");
    expect(await screen.findByText("Primary")).toBeInTheDocument();
    expect(
      screen.getByText("workbench.externalNewApiChannelEnabled"),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", {
        name: "workbench.externalNewApiDisableChannel",
      }),
    ).not.toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalledWith(
      "external_newapi_set_channel_enabled",
      expect.anything(),
    );
  });

  it("clears a loaded external snapshot when refresh fails", async () => {
    let refreshes = 0;
    invokeMock.mockImplementation((command: string) => {
      if (command === "managed_newapi_status") return Promise.resolve(status());
      if (command === "external_newapi_status")
        return Promise.resolve({
          configured: true,
          baseUrl: "https://newapi.example.test",
        });
      if (command === "external_newapi_refresh") {
        refreshes += 1;
        return refreshes === 1
          ? Promise.resolve({
              management: true,
              model: true,
              models: ["gpt-4"],
              observedAt: "2026-12-12T00:00:00Z",
              channels: [
                {
                  id: 7,
                  name: "Primary",
                  status: 1,
                  channelType: 2,
                  models: ["gpt-4"],
                  group: "default",
                },
              ],
              totalChannels: 1,
              quota: "1",
              requestsPerMinute: "2",
              tokensPerMinute: "3",
            })
          : Promise.reject(new Error("network"));
      }
      return Promise.resolve();
    });
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    fireEvent.click(
      await screen.findByRole("button", {
        name: "workbench.externalNewApiRefresh",
      }),
    );
    expect(await screen.findByText("Primary")).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.externalNewApiRefresh",
      }),
    );
    expect(await screen.findByRole("alert")).toBeInTheDocument();
    expect(screen.queryByText("Primary")).not.toBeInTheDocument();
  });

  it("shows only the model capability when management is unavailable", async () => {
    const snapshot = {
      management: false,
      model: true,
      models: ["model-a"],
      observedAt: "2026-12-12T00:00:00Z",
      channels: [],
      totalChannels: 0,
      quota: null,
      requestsPerMinute: null,
      tokensPerMinute: null,
    };
    invokeMock.mockImplementation((command: string) => {
      if (command === "managed_newapi_status") return Promise.resolve(status());
      if (command === "external_newapi_status")
        return Promise.resolve({ configured: false, baseUrl: null });
      if (command === "external_newapi_connect")
        return Promise.resolve(snapshot);
      return Promise.resolve();
    });
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    const url = await screen.findByLabelText("workbench.externalNewApiUrl");
    const modelToken = screen.getByLabelText(
      "workbench.externalNewApiModelToken",
    );
    fireEvent.change(url, { target: { value: "https://newapi.example.test" } });
    fireEvent.change(modelToken, { target: { value: "model-api-key" } });
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.externalNewApiConnect" }),
    );

    expect(
      await screen.findByText("workbench.externalNewApiManagementCapability"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.externalNewApiModelCapability"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("workbench.externalNewApiChannelCount"),
    ).not.toBeInTheDocument();
    expect(screen.queryByText("Primary")).not.toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith("external_newapi_connect", {
      baseUrl: "https://newapi.example.test",
      accessToken: null,
      modelToken: "model-api-key",
    });
  });

  it.each([
    ["conflict", "workbench.managedBackendConflict"],
    ["pending_restore", "workbench.managedBackendPendingRestore"],
  ] as const)("keeps start disabled in %s", async (state, label) => {
    invokeMock.mockResolvedValue(status({ state }));
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    await screen.findByText(label);
    expect(
      screen.getByRole("button", { name: /workbench.managedBackendStart/ }),
    ).toBeDisabled();
  });

  it("does not print a raw supervisor code for an ordinary stopped state", async () => {
    invokeMock.mockResolvedValue(status());
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    await screen.findByText("workbench.managedBackendStopped");
    expect(screen.queryByText("not_started")).not.toBeInTheDocument();
  });

  it("turns an unaccepted candidate into one human reason", async () => {
    invokeMock.mockResolvedValue(
      status({
        state: "unavailable",
        reason: "managed_backend_candidate_unaccepted",
        version: null,
        executableSha256: null,
      }),
    );
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    expect(
      await screen.findByText("workbench.backendReason.notAvailable"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("managed_backend_candidate_unaccepted"),
    ).not.toBeInTheDocument();
  });

  it.each([
    ["managed_backend_instance_busy", "workbench.backendReason.instanceBusy"],
    [
      "managed_backend_generation_invalid",
      "workbench.backendReason.generationInvalid",
    ],
  ] as const)("localizes recovery reason %s", async (reason, label) => {
    invokeMock.mockResolvedValue(status({ state: "failed", reason }));
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    expect(await screen.findByText(label)).toBeInTheDocument();
    expect(screen.queryByText(reason)).not.toBeInTheDocument();
  });

  it("starts the managed backend only after an explicit click", async () => {
    invokeMock
      .mockResolvedValueOnce(status())
      .mockResolvedValueOnce({ configured: false, baseUrl: null });
    invokeMock.mockResolvedValueOnce(
      status({
        state: "starting",
        reason: "starting",
        instanceId: "11111111-2222-3333-4444-555555555555",
      }),
    );
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("managed_newapi_status"),
    );
    fireEvent.click(
      screen.getByRole("button", { name: /workbench.managedBackendStart/ }),
    );

    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("managed_newapi_start"),
    );
    expect(
      invokeMock.mock.calls.filter(
        ([command]) => command === "managed_newapi_start",
      ),
    ).toHaveLength(1);
  });

  it("offers stop only while the managed process is starting or ready", async () => {
    invokeMock.mockResolvedValue(
      status({
        state: "ready",
        reason: "ready",
        instanceId: "11111111-2222-3333-4444-555555555555",
        port: 49152,
        lastVerifiedUnix: 1796912908,
      }),
    );
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    const stop = screen.getByRole("button", {
      name: /workbench.managedBackendStop/,
    });
    await waitFor(() => expect(stop).toBeEnabled());
    expect(
      screen.getByText(
        /workbench\.managedBackendInstance: 11111111-2222-3333-4444-555555555555/,
      ),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/workbench\.managedBackendPort: 49152/),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/workbench\.managedBackendLastVerified: /),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /workbench.managedBackendStart/ }),
    ).toBeDisabled();
  });

  it("offers stop while startup is in progress", async () => {
    invokeMock.mockResolvedValue(
      status({
        state: "starting",
        reason: "starting",
        instanceId: "11111111-2222-3333-4444-555555555555",
      }),
    );
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    expect(
      await screen.findByRole("button", {
        name: /workbench.managedBackendStop/,
      }),
    ).toBeEnabled();
    expect(
      screen.getByRole("button", { name: /workbench.managedBackendStart/ }),
    ).toBeDisabled();
  });

  it("allows an explicit retry after a managed startup failure", async () => {
    invokeMock
      .mockResolvedValueOnce(
        status({
          state: "failed",
          reason: "managed_backend_readiness_failed",
        }),
      )
      .mockResolvedValueOnce({ configured: false, baseUrl: null })
      .mockResolvedValueOnce(
        status({
          state: "starting",
          reason: "starting",
          instanceId: "11111111-2222-3333-4444-555555555555",
        }),
      );
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    const start = await screen.findByRole("button", {
      name: /workbench.managedBackendStart/,
    });
    await waitFor(() => expect(start).toBeEnabled());
    fireEvent.click(start);
    await screen.findByText("workbench.managedBackendStarting");
    expect(invokeMock).toHaveBeenCalledWith("managed_newapi_start");
  });

  it("re-reads status until a starting process becomes ready", async () => {
    vi.useFakeTimers();
    try {
      invokeMock
        .mockResolvedValueOnce(status())
        .mockResolvedValueOnce({ configured: false, baseUrl: null })
        .mockResolvedValueOnce(
          status({
            state: "starting",
            reason: "starting",
            instanceId: "11111111-2222-3333-4444-555555555555",
          }),
        )
        .mockResolvedValue(
          status({
            state: "ready",
            reason: "ready",
            instanceId: "11111111-2222-3333-4444-555555555555",
            port: 49152,
            lastVerifiedUnix: 1796912908,
          }),
        );
      render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

      const start = screen.getByRole("button", {
        name: /workbench.managedBackendStart/,
      });
      await vi.waitFor(() => expect(start).toBeEnabled());
      fireEvent.click(start);
      await vi.waitFor(() =>
        expect(
          screen.getByText("workbench.managedBackendStarting"),
        ).toBeInTheDocument(),
      );

      await act(async () => {
        await vi.advanceTimersByTimeAsync(1000);
        await Promise.resolve();
        await Promise.resolve();
      });
      await vi.waitFor(() =>
        expect(
          screen.getByText("workbench.managedBackendReady"),
        ).toBeInTheDocument(),
      );
    } finally {
      vi.useRealTimers();
    }
  });

  it("cannot start without a packaged, accepted bundle", async () => {
    invokeMock.mockResolvedValue(
      status({
        state: "unavailable",
        reason: "managed_backend_not_packaged",
        version: null,
        executableSha256: null,
      }),
    );
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    await waitFor(() =>
      expect(
        screen.getByRole("button", { name: /workbench.managedBackendStart/ }),
      ).toBeDisabled(),
    );
    expect(invokeMock).not.toHaveBeenCalledWith("managed_newapi_start");
  });
});
