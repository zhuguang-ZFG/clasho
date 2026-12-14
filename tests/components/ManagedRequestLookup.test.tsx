import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ManagedRequestLookup } from "@/components/workbench/ManagedRequestLookup";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const record = {
  backendInstanceId: "11111111-2222-4333-8444-555555555555",
  requestId: "req-managed-1",
  createdAt: 1797000000,
  channelId: 7,
  channelName: "alpha",
  modelName: "gpt-4o-mini",
  quota: 12,
  promptTokens: 3,
  completionTokens: 5,
  useTime: 40,
  isStream: true,
  upstreamRequestId: "up-managed-1",
};

beforeEach(() => {
  invoke.mockReset();
});

describe("managed request lookup", () => {
  it("looks up one request and renders only attribution fields", async () => {
    invoke.mockResolvedValue(record);
    render(<ManagedRequestLookup desktop />);
    fireEvent.change(
      screen.getByLabelText("workbench.managedRequestLookupRequestId"),
      { target: { value: " req-managed-1 " } },
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedRequestLookupSubmit",
      }),
    );
    await screen.findByText("req-managed-1");
    expect(invoke).toHaveBeenCalledWith("managed_request_lookup", {
      requestId: "req-managed-1",
    });
    expect(screen.getByText("alpha (#7)")).toBeInTheDocument();
    expect(screen.getByText("gpt-4o-mini")).toBeInTheDocument();
    expect(screen.getByText("up-managed-1")).toBeInTheDocument();
  });

  it("keeps a missing consume record explicit", async () => {
    invoke.mockRejectedValue("managed_request_not_found");
    render(<ManagedRequestLookup desktop />);
    fireEvent.change(
      screen.getByLabelText("workbench.managedRequestLookupRequestId"),
      { target: { value: "req-missing" } },
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedRequestLookupSubmit",
      }),
    );
    await screen.findByText("workbench.managedRequestLookupNotFound");
  });

  it("rejects a malformed request id before invoking the backend", async () => {
    render(<ManagedRequestLookup desktop />);
    fireEvent.change(
      screen.getByLabelText("workbench.managedRequestLookupRequestId"),
      { target: { value: "bad id" } },
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedRequestLookupSubmit",
      }),
    );
    await screen.findByText("workbench.managedRequestLookupInvalid");
    expect(invoke).not.toHaveBeenCalled();
  });
});
