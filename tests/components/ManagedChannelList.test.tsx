import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ManagedChannelList } from "@/components/workbench/ManagedChannelList";
import type { ManagedChannel } from "@/lib/api/managedChannels";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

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

function readyStatus() {
  return status({
    state: "ready",
    reason: "ready",
    instanceId: "11111111-1111-4111-8111-111111111111",
    port: 49152,
    lastVerifiedUnix: 1796912908,
  });
}

const channelsFixture: ManagedChannel[] = [
  { id: 7, name: "alpha", status: 1, type: 1, group: "default" },
  { id: 8, name: "beta", status: 2, type: 1, group: "default" },
];

type Invocation = {
  command: string;
  args: Record<string, unknown>;
};

function recordInvocations(
  handlers: Record<string, (args: Record<string, unknown>) => unknown>,
) {
  const calls: Invocation[] = [];
  invoke.mockImplementation(
    async (command: string, args: Record<string, unknown>) => {
      calls.push({ command, args });
      const handler = handlers[command];
      if (!handler) throw new Error(`unexpected ${command}`);
      return handler(args);
    },
  );
  return calls;
}

beforeEach(() => {
  invoke.mockReset();
  localStorage.clear();
});

describe("managed channel list", () => {
  it("shows the not-running note without listing channels", async () => {
    const calls = recordInvocations({
      managed_newapi_status: () => status(),
      managed_channel_list: () => channelsFixture,
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("workbench.managedChannelsNotRunning");
    expect(
      calls.some(({ command }) => command === "managed_channel_list"),
    ).toBe(false);
  });

  it("lists ready managed channels with status labels", async () => {
    recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    expect(
      screen.getByText("workbench.managedChannelStatusEnabled"),
    ).toBeInTheDocument();
    expect(
      screen.getByText("workbench.managedChannelStatusDisabled"),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "workbench.managedChannelDisable" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "workbench.managedChannelEnable" }),
    ).toBeInTheDocument();
  });

  it("registers one intent and applies the returned operation", async () => {
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_intent: (args) => {
        const stored = JSON.parse(
          localStorage.getItem("convia.managedChannel.pendingIntent.v1") ??
            "null",
        );
        expect(stored).toMatchObject({
          channelId: 7,
          targetStatus: 2,
          intentKey: args.intentKey,
        });
        return { operationId: "operation-channel-1" };
      },
      managed_channel_apply_operation: () => ({ channelId: 7, status: 2 }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.managedChannelDisable" }),
    );
    await screen.findByText("workbench.managedChannelUpdated");

    const registration = calls.find(
      ({ command }) => command === "managed_channel_register_intent",
    );
    expect(registration?.args).toMatchObject({ channelId: 7, targetStatus: 2 });
    expect(typeof registration?.args.intentKey).toBe("string");
    expect(
      calls.find(({ command }) => command === "managed_channel_apply_operation")
        ?.args,
    ).toEqual({
      operationId: "operation-channel-1",
      channelId: 7,
      targetStatus: 2,
    });
    expect(
      localStorage.getItem("convia.managedChannel.pendingIntent.v1"),
    ).toBeNull();
    expect(
      calls.filter(({ command }) => command === "managed_channel_list"),
    ).toHaveLength(2);
  });

  it("retries the same operation after an unconfirmed apply", async () => {
    let applyAttempts = 0;
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_intent: () => ({
        operationId: "operation-channel-2",
      }),
      managed_channel_apply_operation: () => {
        applyAttempts += 1;
        if (applyAttempts === 1) {
          throw new Error("operation_outcome_unknown");
        }
        return { channelId: 7, status: 2 };
      },
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.managedChannelDisable" }),
    );
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "workbench.managedChannelApplyUnknown",
      ),
    );
    // The pending channel stays retryable; other channels stay locked.
    expect(
      screen.getByRole("button", { name: "workbench.managedChannelDisable" }),
    ).toBeEnabled();
    expect(
      screen.getByRole("button", { name: "workbench.managedChannelEnable" }),
    ).toBeDisabled();

    fireEvent.click(
      screen.getByRole("button", { name: "workbench.managedChannelDisable" }),
    );
    await screen.findByText("workbench.managedChannelUpdated");
    const operations = calls.filter(
      ({ command }) => command === "managed_channel_apply_operation",
    );
    expect(operations).toHaveLength(2);
    expect(operations[0].args).toEqual(operations[1].args);
    expect(
      calls.filter(
        ({ command }) => command === "managed_channel_register_intent",
      ),
    ).toHaveLength(1);
  });

  it("unlocks after a definite rejection of a retried unknown operation", async () => {
    let applyAttempts = 0;
    recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_intent: () => ({
        operationId: "operation-channel-3",
      }),
      managed_channel_apply_operation: () => {
        applyAttempts += 1;
        if (applyAttempts === 1) {
          throw new Error("operation_outcome_unknown");
        }
        // Tauri rejects with the bare error code returned by Rust.
        throw "managed_channel_not_found";
      },
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.managedChannelDisable" }),
    );
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "workbench.managedChannelApplyUnknown",
      ),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.managedChannelDisable" }),
    );
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "workbench.managedChannelApplyError",
      ),
    );
    expect(
      localStorage.getItem("convia.managedChannel.pendingIntent.v1"),
    ).toBeNull();
    expect(
      screen.getByRole("button", { name: "workbench.managedChannelEnable" }),
    ).toBeEnabled();
  });

  it("resumes a stored intent once the backend is ready", async () => {
    localStorage.setItem(
      "convia.managedChannel.pendingIntent.v1",
      JSON.stringify({
        channelId: 7,
        targetStatus: 2,
        intentKey: "intent-channel-restart-01",
      }),
    );
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_intent: () => ({
        operationId: "operation-channel-restart",
      }),
      managed_channel_apply_operation: () => ({ channelId: 7, status: 2 }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("workbench.managedChannelUpdated");

    const registration = calls.find(
      ({ command }) => command === "managed_channel_register_intent",
    );
    expect(registration?.args).toEqual({
      channelId: 7,
      targetStatus: 2,
      intentKey: "intent-channel-restart-01",
    });
    expect(
      localStorage.getItem("convia.managedChannel.pendingIntent.v1"),
    ).toBeNull();
  });

  it("deletes a channel after an explicit two-step confirmation", async () => {
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_delete_intent: (args) => {
        const stored = JSON.parse(
          localStorage.getItem("convia.managedChannel.pendingIntent.v1") ??
            "null",
        );
        expect(stored).toMatchObject({
          channelId: 7,
          action: "delete",
          intentKey: args.intentKey,
        });
        return { operationId: "operation-channel-delete-1" };
      },
      managed_channel_apply_delete_operation: () => ({
        channelId: 7,
        deleted: true,
      }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelDelete",
      })[0],
    );
    expect(
      calls.some(
        ({ command }) => command === "managed_channel_register_delete_intent",
      ),
    ).toBe(false);
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedChannelDeleteConfirm",
      }),
    );
    await screen.findByText("workbench.managedChannelDeleted");

    expect(
      calls.find(
        ({ command }) => command === "managed_channel_register_delete_intent",
      )?.args,
    ).toMatchObject({ channelId: 7 });
    expect(
      calls.find(
        ({ command }) => command === "managed_channel_apply_delete_operation",
      )?.args,
    ).toEqual({ operationId: "operation-channel-delete-1", channelId: 7 });
    expect(
      localStorage.getItem("convia.managedChannel.pendingIntent.v1"),
    ).toBeNull();
  });

  it("cancels an armed delete without registering", async () => {
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelDelete",
      })[0],
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedChannelDeleteCancel",
      }),
    );
    expect(
      screen.getAllByRole("button", { name: "workbench.managedChannelDelete" }),
    ).toHaveLength(2);
    expect(
      calls.some(
        ({ command }) => command === "managed_channel_register_delete_intent",
      ),
    ).toBe(false);
  });

  it("resumes a stored delete intent once the backend is ready", async () => {
    localStorage.setItem(
      "convia.managedChannel.pendingIntent.v1",
      JSON.stringify({
        channelId: 7,
        action: "delete",
        targetStatus: null,
        intentKey: "intent-channel-delete-01",
      }),
    );
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_delete_intent: () => ({
        operationId: "operation-channel-delete-restart",
      }),
      managed_channel_apply_delete_operation: () => ({
        channelId: 7,
        deleted: true,
      }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("workbench.managedChannelDeleted");

    expect(
      calls.find(
        ({ command }) => command === "managed_channel_register_delete_intent",
      )?.args,
    ).toEqual({ channelId: 7, intentKey: "intent-channel-delete-01" });
    expect(
      localStorage.getItem("convia.managedChannel.pendingIntent.v1"),
    ).toBeNull();
  });
});
