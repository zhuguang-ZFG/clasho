import { invoke } from "@tauri-apps/api/core";

export type DirectoryMode = "isolated" | "shared";
export type SessionPhase =
  | "preparing"
  | "running"
  | "stopping"
  | "exited"
  | "failed"
  | "unconfirmed";

export interface WorkbenchSelection {
  id: string;
  path: string;
}

export interface AgentTool {
  id: string;
  label: string;
  available: boolean;
}

export interface AgentSession {
  id: string;
  tool: string;
  label: string;
  source: string;
  mode: DirectoryMode;
  cwd: string | null;
  branch: string | null;
  baseline: string | null;
  phase: SessionPhase;
  exitCode: number | null;
  error: string | null;
}

interface AgentSnapshot {
  limit: number;
  project: WorkbenchSelection | null;
  executable: WorkbenchSelection | null;
  sessions: AgentSession[];
}

interface StartRequest {
  projectId: string;
  tool: string;
  executableId: string | null;
  label: string | null;
  args: string[];
  mode: DirectoryMode;
}

const OUTPUT_HEADER = 16;
export const TERMINAL_INPUT_LIMIT = 16 * 1024;

export const agentWorkbenchApi = {
  snapshot: () => invoke<AgentSnapshot>("agent_workbench_snapshot"),
  tools: () => invoke<AgentTool[]>("agent_workbench_tools"),
  pickProject: () =>
    invoke<WorkbenchSelection | null>("agent_workbench_pick_project"),
  pickExecutable: () =>
    invoke<WorkbenchSelection | null>("agent_workbench_pick_executable"),
  start: (request: StartRequest) =>
    invoke<string>("agent_workbench_start", { request }),
  async readOutput(sessionId: string, cursor: number) {
    const buffer = await invoke<ArrayBuffer>("agent_workbench_read", {
      sessionId,
      cursor,
    });
    if (buffer.byteLength < OUTPUT_HEADER) throw "invalid_output";
    const view = new DataView(buffer);
    const from = Number(view.getBigUint64(0, true));
    const end = Number(view.getBigUint64(8, true));
    if (
      from < cursor ||
      !Number.isSafeInteger(end) ||
      end !== from + buffer.byteLength - OUTPUT_HEADER
    ) {
      throw "invalid_output";
    }
    return { from, end, bytes: new Uint8Array(buffer, OUTPUT_HEADER) };
  },
  sendInput: (sessionId: string, bytes: Uint8Array) =>
    invoke<number>("agent_workbench_input", {
      sessionId,
      bytes: Array.from(bytes),
    }),
  resize: (sessionId: string, cols: number, rows: number) =>
    invoke<void>("agent_workbench_resize", { sessionId, cols, rows }),
  stop: (sessionId: string) =>
    invoke<void>("agent_workbench_stop", { sessionId }),
  remove: (sessionId: string) =>
    invoke<void>("agent_workbench_remove", { sessionId }),
};

export function sessionFinished(phase: SessionPhase) {
  return phase === "exited" || phase === "failed";
}
