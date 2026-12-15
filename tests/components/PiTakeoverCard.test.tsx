import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { PiTakeoverCard } from "@/components/workbench/PiTakeoverCard";
import type { PiTakeoverPreview, PiTakeoverStatus } from "@/lib/api/piTakeover";
import de from "@/i18n/locales/de.json";
import en from "@/i18n/locales/en.json";
import ja from "@/i18n/locales/ja.json";
import ko from "@/i18n/locales/ko.json";
import ru from "@/i18n/locales/ru.json";
import tr from "@/i18n/locales/tr.json";
import zh from "@/i18n/locales/zh.json";
import zhTW from "@/i18n/locales/zh-TW.json";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const previewFixture = (previewId: string): PiTakeoverPreview => ({
  previewId,
  profileId: "default",
  sourceDir: "/home/pi/.pi",
  sourceDigest: "a".repeat(64),
  defaultsBefore: { provider: "pi", model: "pi-model" },
  defaultsAfter: { provider: "clasho", model: "clasho-chat" },
  providerBefore: null,
  providerAfter: { name: "Convia Chat" },
  warnings: [],
  verified: false,
});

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

const savedStatus: PiTakeoverStatus = {
  profileId: "default",
  state: "active",
  activeGeneration: "generation-01",
  sourceDir: "/home/pi/.pi",
  sourceDigest: "a".repeat(64),
  defaultsBefore: { provider: "pi", model: "pi-model" },
  defaultsAfter: { provider: "clasho", model: "clasho-chat" },
  saved: true,
  verified: false,
  reason: null,
};

function fact(label: string) {
  return screen.getByText(label, { selector: "dt" }).nextElementSibling;
}

beforeEach(() => {
  invoke.mockReset();
  localStorage.clear();
});

describe("Pi profile takeover facts", () => {
  it.each([
    ["pi-model", "restored"],
    ["new-model", "restoreUnconfirmed"],
    [null, "restoreUnconfirmed"],
  ] as const)(
    "checks the native route after deactivation (%s)",
    async (model, notice) => {
      const calls = recordInvocations({
        pi_takeover_status: () => savedStatus,
        pi_takeover_restore: () => ({
          ...savedStatus,
          state: "none",
          activeGeneration: null,
          saved: false,
          defaultsBefore: null,
          defaultsAfter: null,
        }),
        get_pi_current_state: () => {
          if (!model) throw new Error("unreadable");
          return { defaultProviderId: "pi", defaultModelId: model };
        },
      });
      render(<PiTakeoverCard desktop />);
      await screen.findByText("generation-01");
      fireEvent.click(
        screen.getByRole("button", { name: "workbench.piTakeover.restore" }),
      );
      await screen.findByText(`workbench.piTakeover.${notice}`);
      expect(calls.map(({ command }) => command)).toEqual([
        "pi_takeover_status",
        "pi_takeover_restore",
        "get_pi_current_state",
      ]);
      expect(fact("workbench.piTakeover.defaultsAfter")).toHaveTextContent(
        model ? `pi / ${model}` : "workbench.unknown",
      );
      expect(fact("workbench.piTakeover.verification")).toHaveTextContent(
        "workbench.piTakeover.notVerifiedSlice",
      );
    },
  );

  it("shows a saved profile as not verified and reads the active generation", async () => {
    invoke.mockResolvedValue(savedStatus);
    render(<PiTakeoverCard desktop />);

    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("pi_takeover_status", {
        profileId: "default",
      }),
    );
    await waitFor(() =>
      expect(fact("workbench.piTakeover.activeGeneration")).toHaveTextContent(
        "generation-01",
      ),
    );
    expect(fact("workbench.piTakeover.state")).toHaveTextContent(
      "workbench.piTakeover.stateActive",
    );
    expect(fact("workbench.piTakeover.verification")).toHaveTextContent(
      "workbench.piTakeover.notVerifiedSlice",
    );
    expect(
      screen.getByText("workbench.piTakeover.savedNotVerified"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("workbench.piTakeover.verified"),
    ).not.toBeInTheDocument();
  });

  it("keeps the route generation and profile source unknown when absent", async () => {
    invoke.mockResolvedValue({
      ...savedStatus,
      activeGeneration: null,
      sourceDir: null,
    });
    render(<PiTakeoverCard desktop />);

    await waitFor(() =>
      expect(fact("workbench.piTakeover.activeGeneration")).toHaveTextContent(
        "workbench.unknown",
      ),
    );
    expect(fact("workbench.piTakeover.profileSource")).toHaveTextContent(
      "workbench.unknown",
    );
    const accessMethod = fact("workbench.piTakeover.accessMethod");
    expect(accessMethod).toHaveTextContent("workbench.piTakeover.fixedGateway");
    expect(accessMethod).toHaveTextContent("http://127.0.0.1:43921/v1");
    expect(
      screen.getByDisplayValue("http://127.0.0.1:43921/v1"),
    ).toHaveAttribute("readonly");
  });

  it("falls back to unknown for a state label it does not map", async () => {
    invoke.mockResolvedValue({
      ...savedStatus,
      state: "future" as unknown as PiTakeoverStatus["state"],
    });
    render(<PiTakeoverCard desktop />);

    await waitFor(() =>
      expect(fact("workbench.piTakeover.state")).toHaveTextContent(
        "workbench.unknown",
      ),
    );
    expect(screen.queryByText("future")).not.toBeInTheDocument();
  });
});

const locales = { de, en, ja, ko, ru, tr, zh, "zh-TW": zhTW };
const takeoverFactKeys = [
  "accessMethod",
  "fixedGateway",
  "activeGeneration",
  "profileSource",
] as const;

describe("piTakeover intent lifecycle", () => {
  it("registers one intent and applies the returned operation", async () => {
    const calls = recordInvocations({
      pi_takeover_status: () => savedStatus,
      pi_takeover_preview: () => previewFixture("preview-1"),
      pi_takeover_register_intent: (args) => {
        const stored = JSON.parse(
          localStorage.getItem("convia.piTakeover.pendingIntent.v1") ?? "null",
        );
        expect(stored).toMatchObject({
          profileId: "default",
          previewId: "preview-1",
          intentKey: args.intentKey,
        });
        return { operationId: "operation-1" };
      },
      pi_takeover_apply_operation: () => savedStatus,
    });
    render(<PiTakeoverCard desktop />);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("pi_takeover_status", {
        profileId: "default",
      }),
    );

    fireEvent.change(
      screen.getByPlaceholderText("workbench.piTakeover.modelIdPlaceholder"),
      { target: { value: "model-1" } },
    );
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.preview" }),
    );
    await screen.findByText("workbench.piTakeover.previewReady");
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.apply" }),
    );
    await screen.findByText("workbench.piTakeover.applied");

    const registration = calls.find(
      ({ command }) => command === "pi_takeover_register_intent",
    );
    expect(registration?.args).toMatchObject({
      profileId: "default",
      previewId: "preview-1",
    });
    expect(typeof registration?.args.intentKey).toBe("string");
    expect(
      calls.find(({ command }) => command === "pi_takeover_apply_operation")
        ?.args,
    ).toEqual({ operationId: "operation-1" });
  });

  it("retries the same operation after an unconfirmed apply", async () => {
    let applyAttempts = 0;
    const calls = recordInvocations({
      pi_takeover_status: () => savedStatus,
      pi_takeover_preview: () => previewFixture("preview-1"),
      pi_takeover_register_intent: () => ({ operationId: "operation-1" }),
      pi_takeover_apply_operation: () => {
        applyAttempts += 1;
        if (applyAttempts === 1) {
          throw new Error("operation_outcome_unknown");
        }
        return savedStatus;
      },
    });
    render(<PiTakeoverCard desktop />);
    fireEvent.change(
      screen.getByPlaceholderText("workbench.piTakeover.modelIdPlaceholder"),
      { target: { value: "model-1" } },
    );
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.preview" }),
    );
    await screen.findByText("workbench.piTakeover.previewReady");
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.apply" }),
    );
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "workbench.piTakeover.applyUnknown",
      ),
    );
    expect(
      screen.getByPlaceholderText("workbench.piTakeover.modelIdPlaceholder"),
    ).toBeDisabled();

    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.apply" }),
    );
    await screen.findByText("workbench.piTakeover.applied");

    const operations = calls.filter(
      ({ command }) => command === "pi_takeover_apply_operation",
    );
    expect(operations).toHaveLength(2);
    expect(operations[0].args).toEqual(operations[1].args);
    expect(
      calls.filter(({ command }) => command === "pi_takeover_register_intent"),
    ).toHaveLength(1);
  });

  it("unlocks after a definite rejection of a retried unknown operation", async () => {
    let applyAttempts = 0;
    recordInvocations({
      pi_takeover_status: () => savedStatus,
      pi_takeover_preview: () => previewFixture("preview-1"),
      pi_takeover_register_intent: () => ({ operationId: "operation-1" }),
      pi_takeover_apply_operation: () => {
        applyAttempts += 1;
        if (applyAttempts === 1) {
          throw new Error("operation_outcome_unknown");
        }
        // Tauri rejects with the bare error code returned by Rust.
        throw "operation_conflict";
      },
    });
    render(<PiTakeoverCard desktop />);
    const modelInput = screen.getByPlaceholderText(
      "workbench.piTakeover.modelIdPlaceholder",
    );
    fireEvent.change(modelInput, { target: { value: "model-1" } });
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.preview" }),
    );
    await screen.findByText("workbench.piTakeover.previewReady");
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.apply" }),
    );
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "workbench.piTakeover.applyUnknown",
      ),
    );
    expect(modelInput).toBeDisabled();

    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.apply" }),
    );
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "workbench.piTakeover.applyError",
      ),
    );
    expect(
      localStorage.getItem("convia.piTakeover.pendingIntent.v1"),
    ).toBeNull();
    expect(modelInput).not.toBeDisabled();
    expect(
      screen.getByRole("button", { name: "workbench.piTakeover.preview" }),
    ).not.toBeDisabled();

    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.preview" }),
    );
    await screen.findByText("workbench.piTakeover.previewReady");
  });

  it("resumes a stored intent after restart and retries without a preview", async () => {
    localStorage.setItem(
      "convia.piTakeover.pendingIntent.v1",
      JSON.stringify({
        profileId: "default",
        previewId: "preview-restart",
        intentKey: "intent-restart-0001",
      }),
    );
    let applyAttempts = 0;
    const calls = recordInvocations({
      pi_takeover_status: () => savedStatus,
      pi_takeover_register_intent: () => ({
        operationId: "operation-restart",
      }),
      pi_takeover_apply_operation: () => {
        applyAttempts += 1;
        if (applyAttempts === 1) {
          throw new Error("operation_outcome_unknown");
        }
        return savedStatus;
      },
    });
    render(<PiTakeoverCard desktop />);

    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "workbench.piTakeover.applyUnknown",
      ),
    );
    const registration = calls.find(
      ({ command }) => command === "pi_takeover_register_intent",
    );
    expect(registration?.args).toEqual({
      profileId: "default",
      previewId: "preview-restart",
      intentKey: "intent-restart-0001",
    });

    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.apply" }),
    );
    await screen.findByText("workbench.piTakeover.applied");
    expect(
      calls.filter(({ command }) => command === "pi_takeover_apply_operation"),
    ).toHaveLength(2);
    expect(
      localStorage.getItem("convia.piTakeover.pendingIntent.v1"),
    ).toBeNull();
  });

  it("ignores a status read that resolves after the resumed apply", async () => {
    localStorage.setItem(
      "convia.piTakeover.pendingIntent.v1",
      JSON.stringify({
        profileId: "default",
        previewId: "preview-race",
        intentKey: "intent-race-0001",
      }),
    );
    let resolveStatus: ((status: PiTakeoverStatus) => void) | null = null;
    invoke.mockImplementation(async (command: string) => {
      if (command === "pi_takeover_status") {
        return new Promise<PiTakeoverStatus>((resolve) => {
          resolveStatus = resolve;
        });
      }
      if (command === "pi_takeover_register_intent") {
        return { operationId: "operation-race" };
      }
      if (command === "pi_takeover_apply_operation") return savedStatus;
      throw new Error(`unexpected ${command}`);
    });
    render(<PiTakeoverCard desktop />);
    await screen.findByText("workbench.piTakeover.applied");
    expect(resolveStatus).not.toBeNull();

    await act(async () => {
      resolveStatus?.({
        ...savedStatus,
        state: "none",
        activeGeneration: null,
        sourceDir: null,
        sourceDigest: null,
        defaultsBefore: null,
        defaultsAfter: null,
        saved: false,
      });
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    expect(fact("workbench.piTakeover.state")).toHaveTextContent(
      "workbench.piTakeover.stateActive",
    );
  });

  it("does not apply when registration is rejected", async () => {
    const calls = recordInvocations({
      pi_takeover_status: () => savedStatus,
      pi_takeover_preview: () => previewFixture("preview-1"),
      pi_takeover_register_intent: () => {
        throw new Error("intent_conflict");
      },
      pi_takeover_apply_operation: () => savedStatus,
    });
    render(<PiTakeoverCard desktop />);
    fireEvent.change(
      screen.getByPlaceholderText("workbench.piTakeover.modelIdPlaceholder"),
      { target: { value: "model-1" } },
    );
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.preview" }),
    );
    await screen.findByText("workbench.piTakeover.previewReady");
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.apply" }),
    );
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent(
        "workbench.piTakeover.applyError",
      ),
    );
    expect(
      calls.some(({ command }) => command === "pi_takeover_apply_operation"),
    ).toBe(false);
  });

  it("mints a new intent only after the user previews changed input", async () => {
    let previewAttempts = 0;
    const calls = recordInvocations({
      pi_takeover_status: () => savedStatus,
      pi_takeover_preview: () => {
        previewAttempts += 1;
        return previewFixture(`preview-${previewAttempts}`);
      },
      pi_takeover_register_intent: () => ({
        operationId: `operation-${previewAttempts}`,
      }),
      pi_takeover_apply_operation: () => savedStatus,
    });
    render(<PiTakeoverCard desktop />);
    const modelInput = screen.getByPlaceholderText(
      "workbench.piTakeover.modelIdPlaceholder",
    );
    fireEvent.change(modelInput, { target: { value: "model-1" } });
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.preview" }),
    );
    await screen.findByText("workbench.piTakeover.previewReady");
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.apply" }),
    );
    await screen.findByText("workbench.piTakeover.applied");

    fireEvent.change(modelInput, { target: { value: "model-2" } });
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.preview" }),
    );
    await screen.findByText("workbench.piTakeover.previewReady");
    fireEvent.click(
      screen.getByRole("button", { name: "workbench.piTakeover.apply" }),
    );
    await screen.findByText("workbench.piTakeover.applied");

    const registrations = calls.filter(
      ({ command }) => command === "pi_takeover_register_intent",
    );
    expect(registrations).toHaveLength(2);
    expect(registrations[0].args.previewId).toBe("preview-1");
    expect(registrations[1].args.previewId).toBe("preview-2");
    expect(registrations[0].args.intentKey).not.toBe(
      registrations[1].args.intentKey,
    );
  });
});

describe("piTakeover locale keys", () => {
  it.each(Object.entries(locales))(
    "defines every takeover fact key in %s",
    (_locale, tree) => {
      const piTakeover = tree.workbench.piTakeover as Record<string, string>;
      for (const key of takeoverFactKeys) {
        expect(piTakeover[key]?.trim()).toBeTruthy();
      }
    },
  );
});
