import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ManagedChannelTrial } from "@/components/workbench/ManagedChannelTrial";

const invoke = vi.hoisted(() => vi.fn());
const channels = vi.hoisted(() => [] as Array<{ onmessage: unknown }>);
vi.mock("@tauri-apps/api/core", () => ({
  invoke,
  Channel: class {
    onmessage: unknown = null;
    constructor() {
      channels.push(this);
    }
  },
}));

const backendInstanceId = "11111111-2222-4333-8444-555555555555";
const credentialRef = "22222222-3333-4444-8555-666666666666";
const trialId = "33333333-4444-4555-8666-777777777777";
const requestId = "req-managed-trial-1";

const channel = {
  id: 7,
  name: "alpha",
  status: 1,
  type: 1,
  group: "default",
  models: "gpt-4o-mini",
  baseUrl: "https://upstream.invalid",
  keyConfigured: true,
  usageAvailable: false,
  usage: { requests: 0, quota: 0, tokens: 0, lastUsedAt: 0 },
  testedAt: 0,
  responseTimeMs: 0,
};

const preview = {
  channelId: 7,
  backendInstanceId,
  modelOptions: ["gpt-4o-mini"],
  configRevision: "a".repeat(64),
  credentialRef,
  credentialVerified: true,
  canSend: true,
  reason: null,
};

const record = {
  backendInstanceId,
  requestId,
  createdAt: 1797000000,
  channelId: 7,
  channelName: "alpha",
  modelName: "gpt-4o-mini",
  quota: 12,
  promptTokens: 3,
  completionTokens: 5,
  useTime: 40,
  isStream: true,
  upstreamRequestId: "up-managed-trial-1",
};

beforeEach(() => {
  invoke.mockReset();
  channels.length = 0;
});

describe("managed channel trial", () => {
  it("sends once with the resolved credential and confirms attribution", async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === "managed_channel_trial_preview") return preview;
      if (command === "managed_channel_start_trial") return { trialId };
      if (command === "managed_request_lookup") return record;
      throw new Error(command);
    });
    render(<ManagedChannelTrial channel={channel} onClose={vi.fn()} />);
    fireEvent.change(
      await screen.findByLabelText("workbench.managedTrialPrompt"),
      {
        target: { value: "hello trial" },
      },
    );
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.managedTrialSend" }),
    );
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "managed_channel_start_trial",
        expect.objectContaining({
          channelId: 7,
          model: "gpt-4o-mini",
          credentialRef,
          prompt: "hello trial",
          stream: true,
          configRevision: preview.configRevision,
        }),
      ),
    );
    const startArgs = invoke.mock.calls.find(
      ([command]) => command === "managed_channel_start_trial",
    )?.[1] as { onEvent: { onmessage: ((event: unknown) => void) | null } };
    act(() => {
      startArgs.onEvent.onmessage?.({ kind: "started", requestId });
      startArgs.onEvent.onmessage?.({ kind: "first_text", elapsedMs: 25 });
      startArgs.onEvent.onmessage?.({ kind: "delta", text: "pong" });
      startArgs.onEvent.onmessage?.({
        kind: "completed",
        requestId,
        upstreamModel: "gpt-4o-mini",
        firstTextMs: 25,
      });
    });
    expect(await screen.findByText("pong")).toBeInTheDocument();
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("managed_request_lookup", {
        requestId,
      }),
    );
    expect(
      invoke.mock.calls.filter(
        ([command]) => command === "managed_channel_start_trial",
      ),
    ).toHaveLength(1);
  });

  it("enforces the prompt byte cap instead of the character count", async () => {
    invoke.mockResolvedValue(preview);
    render(<ManagedChannelTrial channel={channel} onClose={vi.fn()} />);
    const promptField = await screen.findByLabelText(
      "workbench.managedTrialPrompt",
    );
    const send = screen.getByRole("button", {
      name: "workbench.managedTrialSend",
    });
    fireEvent.change(promptField, { target: { value: "汉".repeat(1365) } });
    expect(new TextEncoder().encode("汉".repeat(1365)).length).toBe(4095);
    expect(send).toBeEnabled();
    fireEvent.change(promptField, { target: { value: "汉".repeat(1366) } });
    expect(new TextEncoder().encode("汉".repeat(1366)).length).toBe(4098);
    expect(send).toBeDisabled();
  });

  it("keeps close available when the preview fails", async () => {
    invoke.mockRejectedValue(new Error("managed_backend_not_running"));
    const onClose = vi.fn();
    render(<ManagedChannelTrial channel={channel} onClose={onClose} />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.managedTrialPreviewFailed",
    );
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.managedTrialClose" }),
    );
    expect(onClose).toHaveBeenCalled();
  });

  it("keeps sending disabled when the credential is not resolved", async () => {
    invoke.mockResolvedValue({
      ...preview,
      credentialRef: null,
      canSend: false,
      reason: "credential_not_verified",
    });
    render(<ManagedChannelTrial channel={channel} onClose={vi.fn()} />);
    await screen.findByLabelText("workbench.managedTrialPrompt");
    expect(
      screen.getByRole("button", { name: "workbench.managedTrialSend" }),
    ).toBeDisabled();
  });

  it("reports the failure code and re-enables sending", async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === "managed_channel_trial_preview") return preview;
      if (command === "managed_channel_start_trial") return { trialId };
      throw new Error(command);
    });
    render(<ManagedChannelTrial channel={channel} onClose={vi.fn()} />);
    fireEvent.change(
      await screen.findByLabelText("workbench.managedTrialPrompt"),
      {
        target: { value: "hello trial" },
      },
    );
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.managedTrialSend" }),
    );
    const startArgs = await waitFor(() => {
      const call = invoke.mock.calls.find(
        ([command]) => command === "managed_channel_start_trial",
      );
      expect(call).toBeDefined();
      return call![1] as {
        onEvent: { onmessage: ((event: unknown) => void) | null };
      };
    });
    act(() => {
      startArgs.onEvent.onmessage?.({
        kind: "failed",
        code: "upstream_timeout",
      });
    });
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "workbench.managedTrialFailed",
    );
    expect(
      screen.getByRole("button", { name: "workbench.managedTrialSend" }),
    ).toBeEnabled();
  });

  it("cancels the running trial by id", async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === "managed_channel_trial_preview") return preview;
      if (command === "managed_channel_start_trial") return { trialId };
      if (command === "managed_channel_cancel_trial") return true;
      throw new Error(command);
    });
    render(<ManagedChannelTrial channel={channel} onClose={vi.fn()} />);
    fireEvent.change(
      await screen.findByLabelText("workbench.managedTrialPrompt"),
      {
        target: { value: "hello trial" },
      },
    );
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.managedTrialSend" }),
    );
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "managed_channel_start_trial",
        expect.anything(),
      ),
    );
    await act(async () => {});
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.managedTrialStop" }),
    );
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("managed_channel_cancel_trial", {
        trialId,
      }),
    );
  });
});
