import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ManagedChannelList } from "@/components/workbench/ManagedChannelList";
import {
  saveManagedChannelPendingIntent,
  type ManagedChannel,
} from "@/lib/api/managedChannels";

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
  {
    id: 7,
    name: "alpha",
    status: 1,
    type: 1,
    group: "default",
    models: "gpt-4",
    baseUrl: "",
    keyConfigured: true,
    usageAvailable: true,
    usage: { requests: 0, quota: 0, tokens: 0, lastUsedAt: 0 },
    testedAt: 0,
    responseTimeMs: 0,
  },
  {
    id: 8,
    name: "beta",
    status: 2,
    type: 1,
    group: "default",
    models: "gpt-4",
    baseUrl: "",
    keyConfigured: false,
    usageAvailable: true,
    usage: { requests: 0, quota: 0, tokens: 0, lastUsedAt: 0 },
    testedAt: 0,
    responseTimeMs: 0,
  },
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
    // Row labels and the create-form status options share the same keys.
    expect(
      screen.getAllByText("workbench.managedChannelStatusEnabled").length,
    ).toBeGreaterThan(0);
    expect(
      screen.getAllByText("workbench.managedChannelStatusDisabled").length,
    ).toBeGreaterThan(0);
    expect(
      screen.getByRole("button", { name: "workbench.managedChannelDisable" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "workbench.managedChannelEnable" }),
    ).toBeInTheDocument();
    expect(
      screen.getAllByText("workbench.managedChannelUsage").length,
    ).toBeGreaterThan(0);
  });

  it("keeps unavailable channel usage explicit instead of reporting zero", async () => {
    recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () =>
        channelsFixture.map((channel) => ({
          ...channel,
          usageAvailable: false,
        })),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    expect(
      screen.getAllByText("workbench.managedChannelUsageUnknown").length,
    ).toBeGreaterThan(0);
    expect(
      screen.queryByText("workbench.managedChannelUsage"),
    ).not.toBeInTheDocument();
  });

  it("runs one explicit health probe and shows its result", async () => {
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_test: () => ({
        success: true,
        timeMs: 42,
        errorCode: null,
        statusCode: null,
      }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelProbe",
      })[0],
    );
    await screen.findByText("workbench.managedChannelProbePassed");
    expect(
      calls.filter(({ command }) => command === "managed_channel_test"),
    ).toHaveLength(1);
    expect(
      calls.find(({ command }) => command === "managed_channel_test")?.args,
    ).toEqual({ channelId: 7, model: null });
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
    const commandTrace = calls
      .map(({ command, args }) =>
        command === "managed_channel_register_intent"
          ? `${command}:${String(args.intentKey)}`
          : command,
      )
      .join(" -> ");
    expect(
      calls.filter(({ command }) => command === "managed_channel_list"),
      `commands: ${commandTrace}`,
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

  it("edits channel fields through one registered update intent", async () => {
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_update_intent: (args) => {
        expect(args.input).toMatchObject({
          channelId: 7,
          name: "alpha-2",
          type: 2,
          group: "team-a",
          models: ["gpt-4", "gpt-4o"],
          baseUrl: "https://new.test",
        });
        return { operationId: "operation-channel-update-1" };
      },
      managed_channel_apply_update_operation: () => ({
        id: 7,
        name: "alpha-2",
        status: 1,
        type: 2,
        group: "team-a",
        models: "gpt-4,gpt-4o",
        baseUrl: "https://new.test",
        keyConfigured: true,
        usageAvailable: true,
        usage: { requests: 0, quota: 0, tokens: 0, lastUsedAt: 0 },
        testedAt: 0,
        responseTimeMs: 0,
      }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelEdit",
      })[0],
    );
    const editForm = screen
      .getByText("workbench.managedChannelEditTitle")
      .closest("form");
    expect(editForm).not.toBeNull();
    expect(
      within(editForm as HTMLElement).getByText(
        "workbench.managedChannelEditKeepsKey",
      ),
    ).toBeInTheDocument();
    fireEvent.change(
      within(editForm as HTMLElement).getByLabelText(
        "workbench.managedChannelFieldName",
      ),
      { target: { value: "alpha-2" } },
    );
    fireEvent.change(
      within(editForm as HTMLElement).getByLabelText(
        "workbench.managedChannelFieldType",
      ),
      { target: { value: "2" } },
    );
    fireEvent.change(
      within(editForm as HTMLElement).getByLabelText(
        "workbench.managedChannelFieldGroup",
      ),
      { target: { value: "team-a" } },
    );
    fireEvent.change(
      within(editForm as HTMLElement).getByLabelText(
        "workbench.managedChannelFieldModels",
      ),
      { target: { value: "gpt-4, gpt-4o" } },
    );
    fireEvent.change(
      within(editForm as HTMLElement).getByLabelText(
        "workbench.managedChannelFieldBaseUrl",
      ),
      { target: { value: "https://new.test" } },
    );
    fireEvent.click(
      within(editForm as HTMLElement).getByRole("button", {
        name: "workbench.managedChannelEditSave",
      }),
    );
    await screen.findByText("workbench.managedChannelUpdated");

    expect(
      calls.find(
        ({ command }) => command === "managed_channel_register_update_intent",
      )?.args.input,
    ).toMatchObject({ channelId: 7, name: "alpha-2" });
    expect(
      calls.find(
        ({ command }) => command === "managed_channel_apply_update_operation",
      )?.args,
    ).toMatchObject({
      operationId: "operation-channel-update-1",
      input: { channelId: 7, name: "alpha-2" },
    });
    expect(
      screen.queryByText("workbench.managedChannelEditTitle"),
    ).not.toBeInTheDocument();
    expect(
      localStorage.getItem("convia.managedChannel.pendingIntent.v1"),
    ).toBeNull();
    expect(
      calls.filter(({ command }) => command === "managed_channel_list"),
    ).toHaveLength(2);
  });

  it("resumes a stored update intent by the original operation", async () => {
    localStorage.setItem(
      "convia.managedChannel.pendingIntent.v1",
      JSON.stringify({
        channelId: 7,
        action: "update",
        targetStatus: null,
        fields: {
          channelId: 7,
          name: "alpha-2",
          type: 2,
          group: "team-a",
          models: ["gpt-4"],
          baseUrl: "https://new.test",
        },
        intentKey: "intent-update-restart",
      }),
    );
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_update_intent: () => ({
        operationId: "operation-channel-update-restart",
      }),
      managed_channel_apply_update_operation: () => ({
        id: 7,
        name: "alpha-2",
        status: 1,
        type: 2,
        group: "team-a",
        models: "gpt-4",
        baseUrl: "https://new.test",
        keyConfigured: true,
        usageAvailable: true,
        usage: { requests: 0, quota: 0, tokens: 0, lastUsedAt: 0 },
        testedAt: 0,
        responseTimeMs: 0,
      }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("workbench.managedChannelUpdated");

    const registration = calls.find(
      ({ command }) => command === "managed_channel_register_update_intent",
    );
    expect(registration?.args.intentKey).toBe("intent-update-restart");
    expect(registration?.args.input).toMatchObject({
      channelId: 7,
      group: "team-a",
    });
    expect(
      calls.filter(
        ({ command }) => command === "managed_channel_apply_update_operation",
      ),
    ).toHaveLength(1);
    expect(
      localStorage.getItem("convia.managedChannel.pendingIntent.v1"),
    ).toBeNull();
    expect(
      screen.queryByText("workbench.managedChannelEditTitle"),
    ).not.toBeInTheDocument();
  });

  it("retries an unconfirmed update with the same operation and fields", async () => {
    let attempts = 0;
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_update_intent: () => ({
        operationId: "operation-channel-update-unknown",
      }),
      managed_channel_apply_update_operation: () => {
        attempts += 1;
        if (attempts === 1) {
          throw new Error("operation_outcome_unknown");
        }
        return {
          id: 7,
          name: "alpha-2",
          status: 1,
          type: 1,
          group: "default",
          models: "gpt-4",
          baseUrl: "",
          keyConfigured: true,
          usageAvailable: true,
          usage: { requests: 0, quota: 0, tokens: 0, lastUsedAt: 0 },
          testedAt: 0,
          responseTimeMs: 0,
        };
      },
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelEdit",
      })[0],
    );
    const editForm = screen
      .getByText("workbench.managedChannelEditTitle")
      .closest("form") as HTMLElement;
    fireEvent.change(
      within(editForm).getByLabelText("workbench.managedChannelFieldName"),
      { target: { value: "alpha-2" } },
    );
    fireEvent.click(
      within(editForm).getByRole("button", {
        name: "workbench.managedChannelEditSave",
      }),
    );
    await waitFor(() =>
      expect(
        screen.getByText("workbench.managedChannelApplyUnknown"),
      ).toBeInTheDocument(),
    );
    // The edit form stays open and the same operation can be retried.
    expect(
      screen.getByText("workbench.managedChannelEditTitle"),
    ).toBeInTheDocument();
    fireEvent.click(
      within(editForm).getByRole("button", {
        name: "workbench.managedChannelEditSave",
      }),
    );
    await screen.findByText("workbench.managedChannelUpdated");

    const registrations = calls.filter(
      ({ command }) => command === "managed_channel_register_update_intent",
    );
    expect(registrations).toHaveLength(1);
    const applies = calls.filter(
      ({ command }) => command === "managed_channel_apply_update_operation",
    );
    expect(applies).toHaveLength(2);
    expect(applies[1].args.operationId).toBe(
      "operation-channel-update-unknown",
    );
  });

  it("does not resume an intent saved after mount", async () => {
    let releaseStatus: () => void = () => {};
    const statusGate = new Promise<void>((resolve) => {
      releaseStatus = resolve;
    });
    const calls = recordInvocations({
      managed_newapi_status: async () => {
        await statusGate;
        return readyStatus();
      },
      managed_channel_list: () => channelsFixture,
      managed_channel_register_intent: () => ({
        operationId: "operation-late-intent",
      }),
      managed_channel_apply_operation: () => ({ channelId: 7, status: 2 }),
    });
    render(<ManagedChannelList desktop />);
    // A user action persists its intent after this pane mounted; the resume
    // path must not pick that write up and execute the same operation again.
    saveManagedChannelPendingIntent({
      channelId: 7,
      action: "status",
      targetStatus: 2,
      intentKey: "intent-after-mount",
    });
    releaseStatus();
    await screen.findByText("alpha");
    await waitFor(() =>
      expect(
        calls.filter(({ command }) => command === "managed_channel_list"),
      ).toHaveLength(1),
    );
    expect(
      calls.some(
        ({ command }) => command === "managed_channel_register_intent",
      ),
    ).toBe(false);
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

  it("creates a channel through register and apply without persisting the key", async () => {
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_create_intent: (args) => {
        const storedRaw =
          localStorage.getItem("convia.managedChannel.pendingIntent.v1") ?? "";
        expect(storedRaw).not.toContain("sk-secret");
        expect(JSON.parse(storedRaw)).toMatchObject({
          action: "create",
          intentKey: args.intentKey,
        });
        return { operationId: "operation-channel-create-1" };
      },
      managed_channel_apply_create_operation: () => ({
        id: 42,
        name: "gamma",
        status: 1,
        type: 1,
        group: "default",
        models: "gpt-4",
        baseUrl: "",
        keyConfigured: true,
        usageAvailable: true,
        usage: { requests: 0, quota: 0, tokens: 0, lastUsedAt: 0 },
        testedAt: 0,
        responseTimeMs: 0,
      }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.change(
      screen.getByLabelText("workbench.managedChannelFieldName"),
      { target: { value: "gamma" } },
    );
    fireEvent.change(
      screen.getByLabelText("workbench.managedChannelFieldModels"),
      { target: { value: "gpt-4" } },
    );
    fireEvent.change(
      screen.getByLabelText("workbench.managedChannelFieldKey"),
      {
        target: { value: "sk-secret" },
      },
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedChannelCreateSubmit",
      }),
    );
    await screen.findByText("workbench.managedChannelCreated");

    expect(
      calls.find(
        ({ command }) => command === "managed_channel_register_create_intent",
      )?.args,
    ).toMatchObject({
      input: {
        name: "gamma",
        type: 1,
        group: "default",
        models: ["gpt-4"],
        baseUrl: "",
        status: 1,
      },
    });
    expect(
      calls.find(
        ({ command }) => command === "managed_channel_apply_create_operation",
      )?.args,
    ).toMatchObject({
      operationId: "operation-channel-create-1",
      key: "sk-secret",
    });
    expect(
      localStorage.getItem("convia.managedChannel.pendingIntent.v1"),
    ).toBeNull();
    expect(
      (
        screen.getByLabelText(
          "workbench.managedChannelFieldKey",
        ) as HTMLInputElement
      ).value,
    ).toBe("");
  });

  it("resumes a stored create intent by token reconciliation without a key", async () => {
    localStorage.setItem(
      "convia.managedChannel.pendingIntent.v1",
      JSON.stringify({
        channelId: null,
        action: "create",
        targetStatus: null,
        fields: {
          name: "gamma",
          type: 1,
          group: "default",
          models: ["gpt-4"],
          baseUrl: "",
          status: 1,
        },
        intentKey: "intent-channel-create-01",
      }),
    );
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_create_intent: () => ({
        operationId: "operation-channel-create-restart",
      }),
      managed_channel_apply_create_operation: (args) => {
        expect(args.key).toBe("");
        return {
          id: 42,
          name: "gamma",
          status: 1,
          type: 1,
          group: "default",
          models: "gpt-4",
          baseUrl: "",
          keyConfigured: true,
          usageAvailable: true,
          usage: { requests: 0, quota: 0, tokens: 0, lastUsedAt: 0 },
          testedAt: 0,
          responseTimeMs: 0,
        };
      },
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("workbench.managedChannelCreated");
    await waitFor(() =>
      expect(
        screen.getByLabelText("workbench.managedChannelFieldName"),
      ).toHaveValue("gamma"),
    );
    expect(
      calls.find(
        ({ command }) => command === "managed_channel_apply_create_operation",
      )?.args,
    ).toMatchObject({ operationId: "operation-channel-create-restart" });
    expect(
      localStorage.getItem("convia.managedChannel.pendingIntent.v1"),
    ).toBeNull();
  });

  it("retries an unconfirmed create with the same operation and key", async () => {
    let applyAttempts = 0;
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_register_create_intent: () => ({
        operationId: "operation-channel-create-retry",
      }),
      managed_channel_apply_create_operation: () => {
        applyAttempts += 1;
        if (applyAttempts === 1) {
          throw new Error("operation_outcome_unknown");
        }
        return {
          id: 42,
          name: "gamma",
          status: 1,
          type: 1,
          group: "default",
          models: "gpt-4",
          baseUrl: "",
          keyConfigured: true,
          usageAvailable: true,
          usage: { requests: 0, quota: 0, tokens: 0, lastUsedAt: 0 },
          testedAt: 0,
          responseTimeMs: 0,
        };
      },
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.change(
      screen.getByLabelText("workbench.managedChannelFieldName"),
      { target: { value: "gamma" } },
    );
    fireEvent.change(
      screen.getByLabelText("workbench.managedChannelFieldModels"),
      { target: { value: "gpt-4" } },
    );
    fireEvent.change(
      screen.getByLabelText("workbench.managedChannelFieldKey"),
      {
        target: { value: "sk-secret" },
      },
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedChannelCreateSubmit",
      }),
    );
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "workbench.managedChannelApplyUnknown",
      ),
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedChannelCreateSubmit",
      }),
    );
    await screen.findByText("workbench.managedChannelCreated");

    expect(
      calls.filter(
        ({ command }) => command === "managed_channel_register_create_intent",
      ),
    ).toHaveLength(1);
    const operations = calls.filter(
      ({ command }) => command === "managed_channel_apply_create_operation",
    );
    expect(operations).toHaveLength(2);
    expect(operations[0].args).toEqual(operations[1].args);
    expect(operations[0].args).toMatchObject({ key: "sk-secret" });
  });

  it("shows the local credential reference for the edited channel", async () => {
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_newapi_channel_credential: (args) => ({
        binding: {
          credentialRef: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
          backendInstanceId: "11111111-1111-4111-8111-111111111111",
          channelId: args.channelId,
          purpose: "channel_trial",
          state: "verified",
          createdAt: "2026-12-14T00:00:00Z",
          lastVerifiedAt: "2026-12-14T00:10:00Z",
        },
        pendingCleanup: false,
      }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelEdit",
      })[0],
    );

    await screen.findByText("workbench.managedCredentialBound");
    expect(
      calls.find(
        ({ command }) => command === "managed_newapi_channel_credential",
      )?.args,
    ).toEqual({ channelId: 7 });
    expect(
      screen.queryByText("workbench.managedCredentialPendingCleanup"),
    ).toBeNull();
  });

  it("registers a token and shows the returned binding", async () => {
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_newapi_channel_credential: () => ({
        binding: null,
        pendingCleanup: false,
      }),
      managed_newapi_register_credential: (args) => ({
        binding: {
          credentialRef: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
          backendInstanceId: "11111111-1111-4111-8111-111111111111",
          channelId: args.channelId,
          purpose: "channel_trial",
          state: "verified",
          createdAt: "2026-12-14T00:00:00Z",
          lastVerifiedAt: "2026-12-14T00:10:00Z",
        },
        pendingCleanup: false,
      }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelEdit",
      })[0],
    );
    await screen.findByText("workbench.managedCredentialUnbound");
    fireEvent.change(
      screen.getByLabelText("workbench.managedCredentialTokenLabel"),
      { target: { value: "sk-synthetic" } },
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedCredentialRegister",
      }),
    );
    await screen.findByText("workbench.managedCredentialBound");
    expect(
      calls.find(
        ({ command }) => command === "managed_newapi_register_credential",
      )?.args,
    ).toEqual({ channelId: 7, token: "sk-synthetic" });
    expect(
      screen.getByLabelText("workbench.managedCredentialTokenLabel"),
    ).toHaveValue("");
  });

  it("shows the rejected reason when verification fails", async () => {
    recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_newapi_channel_credential: () => ({
        binding: null,
        pendingCleanup: false,
      }),
      managed_newapi_register_credential: () => {
        throw new Error("managed_credential_rejected");
      },
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelEdit",
      })[0],
    );
    await screen.findByText("workbench.managedCredentialUnbound");
    fireEvent.change(
      screen.getByLabelText("workbench.managedCredentialTokenLabel"),
      { target: { value: "sk-synthetic" } },
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedCredentialRegister",
      }),
    );
    await screen.findByText("workbench.managedCredentialRejected");
    expect(
      screen.getByLabelText("workbench.managedCredentialTokenLabel"),
    ).toHaveValue("sk-synthetic");
  });

  it("requires confirmation before revoking a reference", async () => {
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_newapi_channel_credential: () => ({
        binding: {
          credentialRef: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
          backendInstanceId: "11111111-1111-4111-8111-111111111111",
          channelId: 7,
          purpose: "channel_trial",
          state: "verified",
          createdAt: "2026-12-14T00:00:00Z",
          lastVerifiedAt: "2026-12-14T00:10:00Z",
        },
        pendingCleanup: false,
      }),
      managed_newapi_revoke_credential: () => ({
        binding: null,
        pendingCleanup: false,
      }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelEdit",
      })[0],
    );
    await screen.findByText("workbench.managedCredentialBound");
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedCredentialRevoke",
      }),
    );
    expect(
      calls.some(
        ({ command }) => command === "managed_newapi_revoke_credential",
      ),
    ).toBe(false);
    fireEvent.click(
      screen.getByRole("button", {
        name: "workbench.managedCredentialRevokeConfirm",
      }),
    );
    await screen.findByText("workbench.managedCredentialUnbound");
    expect(
      calls.find(
        ({ command }) => command === "managed_newapi_revoke_credential",
      )?.args,
    ).toEqual({ channelId: 7 });
  });

  it("shows pending cleanup and read failures without blocking the edit form", async () => {
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_newapi_channel_credential: () => ({
        binding: {
          credentialRef: "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee",
          backendInstanceId: "11111111-1111-4111-8111-111111111111",
          channelId: 7,
          purpose: "channel_trial",
          state: "verified",
          createdAt: "2026-12-14T00:00:00Z",
          lastVerifiedAt: "2026-12-14T00:10:00Z",
        },
        pendingCleanup: true,
      }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelEdit",
      })[0],
    );
    await screen.findByText("workbench.managedCredentialPendingCleanup");

    invoke.mockImplementation(async (command: string) => {
      if (command === "managed_newapi_channel_credential") {
        throw new Error("managed_credential_unavailable");
      }
      throw new Error(`unexpected ${command}`);
    });
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelEditCancel",
      })[0],
    );
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelEdit",
      })[0],
    );
    await screen.findByText("workbench.managedCredentialLoadError");
    const editForm = screen
      .getByText("workbench.managedChannelEditTitle")
      .closest("form");
    expect(
      within(editForm as HTMLElement).getByLabelText(
        "workbench.managedChannelFieldName",
      ),
    ).toBeInTheDocument();
    expect(
      calls.some(
        ({ command }) => command === "managed_newapi_channel_credential",
      ),
    ).toBe(true);
  });

  it("opens the trial preview without starting a request", async () => {
    const instanceId = "11111111-1111-4111-8111-111111111111";
    const calls = recordInvocations({
      managed_newapi_status: () => readyStatus(),
      managed_channel_list: () => channelsFixture,
      managed_channel_trial_preview: () => ({
        channelId: 7,
        backendInstanceId: instanceId,
        modelOptions: ["gpt-4"],
        configRevision: digest,
        credentialRef: "22222222-2222-4222-8222-222222222222",
        credentialVerified: true,
        canSend: true,
        reason: null,
      }),
    });
    render(<ManagedChannelList desktop />);
    await screen.findByText("alpha");
    fireEvent.click(
      screen.getAllByRole("button", {
        name: "workbench.managedChannelTrial",
      })[0],
    );
    await screen.findByText("workbench.managedTrialReady");
    expect(
      calls.find(({ command }) => command === "managed_channel_trial_preview")
        ?.args,
    ).toEqual({ channelId: 7 });
    expect(
      calls.some(({ command }) => command === "managed_channel_start_trial"),
    ).toBe(false);
  });
});
