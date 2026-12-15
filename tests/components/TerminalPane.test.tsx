import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createInstance } from "i18next";
import { I18nextProvider } from "react-i18next";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { TerminalPane } from "@/components/workbench/TerminalPane";
import AgentWorkbenchPane from "@/components/workbench/AgentWorkbenchPane";
import zh from "@/i18n/locales/zh.json";
import type { AgentSession } from "@/lib/api/agentWorkbench";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@xterm/xterm", () => {
  const subscribe = () => ({ dispose() {} });
  return {
    Terminal: class {
      parser = { registerOscHandler: subscribe };
      onData = subscribe;
      onBinary = subscribe;
      input = document.createElement("textarea");
      open(node: HTMLElement) {
        node.append(this.input);
      }
      focus() {
        this.input.focus();
      }
      loadAddon() {}
      attachCustomKeyEventHandler() {}
      dispose() {
        this.input.remove();
      }
    },
  };
});

const i18n = createInstance();
beforeAll(async () => {
  await i18n.init({ lng: "zh", resources: { zh: { translation: zh } } });
});

beforeEach(() => {
  vi.stubGlobal("matchMedia", () => new EventTarget());
  invoke.mockReset().mockImplementation(async (command: string) => {
    if (command === "agent_workbench_read") return new ArrayBuffer(16);
    if (command === "agent_workbench_input") return 1;
    throw new Error(command);
  });
});
afterEach(() => {
  vi.unstubAllGlobals();
});

function session(
  tool: string,
  label: string,
  phase: AgentSession["phase"],
): AgentSession {
  return {
    id: "session-1",
    tool,
    label,
    phase,
    source: "project",
    mode: "shared",
    cwd: null,
    baseline: null,
    branch: null,
    error: null,
    exitCode: null,
  };
}

function renderSession(
  tool: string,
  label: string,
  phase: AgentSession["phase"],
) {
  const onStop = vi.fn();
  render(
    <I18nextProvider i18n={i18n}>
      <TerminalPane
        session={session(tool, label, phase)}
        active
        visible
        onFocus={vi.fn()}
        onReady={vi.fn()}
        onRemove={vi.fn()}
        onStop={onStop}
        register={vi.fn()}
        message={(code) => code}
      />
    </I18nextProvider>,
  );
  return onStop;
}

it.each([
  ["pi", "Review", "取消请求（Esc）", 27],
  ["custom", "Pi", "中断（Ctrl+C）", 3],
  ["codex", "Codex", "中断（Ctrl+C）", 3],
] as const)(
  "sends one interrupt byte to %s without ending the session",
  async (tool, label, action, byte) => {
    const onStop = renderSession(tool, label, "running");
    const button = screen.getByRole("button", { name: /中断|取消请求/ });
    await waitFor(() => expect(button).toBeEnabled());
    await userEvent.setup().click(button);
    expect(
      invoke.mock.calls.filter(([cmd]) => cmd === "agent_workbench_input"),
    ).toEqual([
      ["agent_workbench_input", { sessionId: "session-1", bytes: [byte] }],
    ]);
    expect(button).toHaveAccessibleName(action);
    expect(onStop).not.toHaveBeenCalled();
    expect(screen.getByRole("textbox")).toHaveFocus();
  },
);

it("disables cancellation once Pi has exited", () => {
  renderSession("pi", "Review", "exited");
  expect(
    screen.getByRole("button", { name: "取消请求（Esc）" }),
  ).toBeDisabled();
});

it("focuses the new terminal after the launch dialog closes", async () => {
  const user = userEvent.setup();
  let started = false;
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "agent_workbench_snapshot")
      return {
        limit: 16,
        project: { id: "project", path: "project" },
        executable: null,
        sessions: started ? [session("pi", "Review", "running")] : [],
      };
    if (cmd === "agent_workbench_tools")
      return [{ id: "pi", label: "Pi", available: true }];
    if (cmd === "agent_workbench_start") {
      started = true;
      return "session-1";
    }
    if (cmd === "agent_workbench_read") return new ArrayBuffer(16);
    throw new Error(cmd);
  });
  render(
    <I18nextProvider i18n={i18n}>
      <AgentWorkbenchPane />
    </I18nextProvider>,
  );
  const launch = screen.getByRole("button", {
    name: zh.workbench.sessions.new,
  });
  await waitFor(() => expect(launch).toBeEnabled());
  await user.click(launch);
  const start = await screen.findByRole("button", {
    name: zh.workbench.sessions.start,
  });
  await waitFor(() => expect(start).toBeEnabled());
  await user.click(start);
  const terminal = await screen.findByRole("article", { name: "Review" });
  await waitFor(() =>
    expect(within(terminal).getByRole("textbox")).toHaveFocus(),
  );
});

it("returns Escape from search to the terminal without interrupting Pi", async () => {
  const user = userEvent.setup();
  renderSession("pi", "Review", "running");
  const terminal = screen.getByRole("textbox");
  await user.click(
    screen.getByRole("button", { name: zh.workbench.sessions.find }),
  );
  const search = screen.getByRole("textbox", {
    name: zh.workbench.sessions.findInput,
  });
  await waitFor(() => expect(search).toHaveFocus());
  await user.keyboard("example{Escape}");
  expect(search).not.toBeInTheDocument();
  expect(terminal).toHaveFocus();
  expect(
    invoke.mock.calls.some(([cmd]) => cmd === "agent_workbench_input"),
  ).toBe(false);
});

it("restores both live terminals after expanding the second split pane", async () => {
  const user = userEvent.setup();
  invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "agent_workbench_snapshot")
      return {
        limit: 16,
        executable: null,
        project: null,
        sessions: [
          session("pi", "A", "running"),
          { ...session("codex", "B", "running"), id: "session-2" },
        ],
      };
    if (cmd === "agent_workbench_read") return new ArrayBuffer(16);
    throw new Error(cmd);
  });
  render(
    <I18nextProvider i18n={i18n}>
      <AgentWorkbenchPane />
    </I18nextProvider>,
  );
  await user.click(
    await screen.findByRole("button", { name: zh.workbench.sessions.split }),
  );
  const first = screen.getByRole("article", { name: "A" });
  const second = screen.getByRole("article", { name: "B" });
  const terminal = within(second).getByRole("textbox");
  await user.click(within(second).getByRole("button", { name: "放大终端" }));
  expect(first).toHaveAttribute("aria-hidden", "true");
  expect(terminal).toHaveFocus();
  await user.click(within(second).getByRole("button", { name: "还原终端" }));
  expect(screen.getByRole("article", { name: "A" })).toBe(first);
  expect(within(second).getByRole("textbox")).toBe(terminal);
  expect(terminal).toHaveFocus();
});
