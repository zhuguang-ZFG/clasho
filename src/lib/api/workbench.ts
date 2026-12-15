import { invoke } from "@tauri-apps/api/core";

export const workbenchSections = ["agent", "documents", "settings"] as const;
export type WorkbenchSection = (typeof workbenchSections)[number];
type GatewayReason = "workbench.gatewayReason";
export type AreaReason = "workbench.documentsReason";

export interface WorkbenchSnapshot {
  schemaVersion: 1;
  snapshotId: string;
  dataGeneration: string;
  app: {
    version: string;
    buildId: string | null;
    channel: "dev" | "preview" | "stable";
    license: string;
  };
  geometryEpoch?: number | null;
  commands?: Record<string, { state: "available" | "unavailable" }>;
  gateway:
    | {
        state: "unavailable";
        reason: "not_in_build";
        explanation: GatewayReason;
      }
    | {
        state: "unknown";
        reason: "not_observed";
        explanation: "workbench.gatewayUnobserved";
      };
  navigation: {
    activeSection: "agent";
    sections: {
      id: WorkbenchSection;
      label: `workbench.${WorkbenchSection}`;
      availability: "available" | "unavailable";
      reason: AreaReason | null;
    }[];
  };
}

const areaReasons: Readonly<Partial<Record<WorkbenchSection, AreaReason>>> = {
  documents: "workbench.documentsReason",
};

const SNAPSHOT_WAIT_MS = 1500;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export async function exportWorkbenchDiagnostics(): Promise<boolean> {
  const result = await invoke<unknown>("export_workbench_diagnostics");
  if (typeof result !== "boolean") {
    throw new Error("workbench_diagnostics_invalid");
  }
  return result;
}

export function readerGeometryEpoch(snapshot: WorkbenchSnapshot | null) {
  const epoch = snapshot?.geometryEpoch;
  return snapshot?.commands?.["reader.mount"]?.state === "available" &&
    typeof epoch === "number" &&
    Number.isSafeInteger(epoch) &&
    epoch > 0
    ? epoch
    : null;
}

export async function readWorkbenchSnapshot(): Promise<WorkbenchSnapshot> {
  let timeout: number | undefined;
  try {
    const snapshot = await Promise.race([
      invoke<WorkbenchSnapshot>("get_workbench_snapshot"),
      // The renderer targets ES2020, including WebViews without Promise.withResolvers.
      new Promise<never>((_, reject) => {
        timeout = window.setTimeout(
          () => reject(new Error("workbench_snapshot_timeout")),
          SNAPSHOT_WAIT_MS,
        );
      }),
    ]);
    // This build knows only the capability-only schema. Never display a ready
    // state from a different contract or use an unrecognized translation key.
    if (
      snapshot?.schemaVersion !== 1 ||
      typeof snapshot.snapshotId !== "string" ||
      !snapshot.snapshotId ||
      typeof snapshot.dataGeneration !== "string" ||
      !snapshot.dataGeneration ||
      !isRecord(snapshot.app) ||
      typeof snapshot.app.version !== "string" ||
      !snapshot.app.version.trim() ||
      !(
        snapshot.app.buildId === null ||
        typeof snapshot.app.buildId === "string"
      ) ||
      !["dev", "preview", "stable"].includes(snapshot.app.channel) ||
      typeof snapshot.app.license !== "string" ||
      !snapshot.app.license.trim() ||
      !(
        (snapshot.gateway?.state === "unavailable" &&
          snapshot.gateway.reason === "not_in_build" &&
          snapshot.gateway.explanation === "workbench.gatewayReason") ||
        (snapshot.gateway?.state === "unknown" &&
          snapshot.gateway.reason === "not_observed" &&
          snapshot.gateway.explanation === "workbench.gatewayUnobserved")
      ) ||
      snapshot.navigation?.activeSection !== "agent" ||
      !Array.isArray(snapshot.navigation.sections) ||
      snapshot.navigation.sections.length !== workbenchSections.length ||
      !workbenchSections.every((id, index) => {
        const section = snapshot.navigation.sections[index];
        const reason =
          id === "documents" && readerGeometryEpoch(snapshot) !== null
            ? null
            : (areaReasons[id] ?? null);
        return (
          section?.id === id &&
          section.label === `workbench.${id}` &&
          section.reason === reason &&
          section.availability === (reason ? "unavailable" : "available")
        );
      })
    ) {
      throw new Error("workbench_snapshot_unsupported");
    }
    return snapshot;
  } finally {
    window.clearTimeout(timeout);
  }
}
