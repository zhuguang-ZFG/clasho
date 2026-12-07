import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface ReaderArea {
  x: number;
  y: number;
  width: number;
  height: number;
  layoutRevision: number;
  geometryEpoch: number;
}

export interface ReaderMount {
  mountId: string;
  generation: number;
}

type ReaderState =
  | { state: "idle" }
  | { state: "mounting" | "unmounting"; mountId: string }
  | ({
      state: "mounted";
      origin: "https://clasho-reader.localhost";
    } & ReaderMount)
  | { state: "released"; mountId: string; releasedAt: string }
  | { state: "failed"; mountId: string | null; reason: string };

export interface ReaderNotice {
  sequence: number;
  geometryEpoch: number;
  state: ReaderState;
}

export const readerHost = {
  mount: (area: ReaderArea) => invoke<ReaderMount>("reader_mount", { area }),
  updateArea: (mountId: string, area: ReaderArea) =>
    invoke<void>("reader_layout", { mountId, area }),
  unmount: (mountId: string, reason: "navigate" | "reload") =>
    invoke<{ released: boolean }>("reader_unmount", { mountId, reason }),
  listen: (receive: (notice: ReaderNotice) => void) =>
    listen<ReaderNotice>(
      "reader-mount-state",
      ({ payload }) => receive(payload),
      {
        target: { kind: "Webview", label: "main" },
      },
    ),
};
