import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ManagedBackendCard } from "@/components/workbench/ManagedBackendCard";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke, isTauri: () => true }));

describe("managed NewAPI resource status", () => {
  beforeEach(() => {
    invoke.mockReset();
  });

  it("only reads resource status and never starts the backend on page entry", async () => {
    invoke.mockResolvedValue({
      state: "stopped",
      reason: "verified_bundle_not_started",
      version: "v1.0.0-rc.52",
      executableSha256: "a".repeat(64),
      instanceId: null,
      port: null,
      lastVerifiedUnix: null,
    });

    render(<ManagedBackendCard desktop />);

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("managed_newapi_status"),
    );
    expect(invoke).toHaveBeenCalledTimes(1);
    await screen.findByText("v1.0.0-rc.52");
    expect(screen.getByText("SHA-256: aaaaaaaaaaaa")).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("managed_newapi_start");
  });

  it("rechecks only the resource status when the operator requests refresh", async () => {
    invoke.mockResolvedValue({
      state: "unavailable",
      reason: "managed_backend_not_packaged",
      version: null,
      executableSha256: null,
      instanceId: null,
      port: null,
      lastVerifiedUnix: null,
    });

    render(<ManagedBackendCard desktop />);
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(1));
    const retry = screen.getByRole("button", { name: "common.retry" });
    await waitFor(() => expect(retry).toBeEnabled());
    fireEvent.click(retry);
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
    expect(invoke).toHaveBeenNthCalledWith(1, "managed_newapi_status");
    expect(invoke).toHaveBeenNthCalledWith(2, "managed_newapi_status");
  });
});
