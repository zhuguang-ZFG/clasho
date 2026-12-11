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
  it("keeps external configuration unavailable and explains the boundary", async () => {
    invokeMock.mockResolvedValue(status());
    render(<ManagedBackendSettings desktop onNavigateToAgent={vi.fn()} />);

    await screen.findByText("workbench.managedBackendStopped");
    expect(
      screen.getByText("workbench.managedBackendExternalUnavailable"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.settingsGroups.backends.reason"),
    ).toBeInTheDocument();
    expect(
      screen.queryByLabelText(/password|token|api.?key|credential/i),
    ).not.toBeInTheDocument();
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
    invokeMock.mockResolvedValueOnce(status());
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
