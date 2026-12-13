import { invoke } from "@tauri-apps/api/core";

/** Counts for one recognized table in an exported SQL dump. */
export interface LegacyImportTable {
  name: string;
  rows: number;
}

/** Read-only summary returned after the user chooses a backup file. */
export interface LegacyImportPreview {
  sourceName: string;
  tables: LegacyImportTable[];
  totalRows: number;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function parsePreview(value: unknown): LegacyImportPreview {
  if (!isRecord(value)) throw new Error("legacy_import_preview_invalid");
  const sourceName = value.sourceName;
  const tables = value.tables;
  const totalRows = value.totalRows;
  if (
    typeof sourceName !== "string" ||
    !sourceName ||
    !Array.isArray(tables) ||
    !Number.isSafeInteger(totalRows) ||
    (totalRows as number) < 0
  ) {
    throw new Error("legacy_import_preview_invalid");
  }
  const parsed = tables.map((table) => {
    if (
      !isRecord(table) ||
      typeof table.name !== "string" ||
      !table.name ||
      !Number.isSafeInteger(table.rows) ||
      (table.rows as number) < 0
    ) {
      throw new Error("legacy_import_preview_invalid");
    }
    return { name: table.name, rows: table.rows as number };
  });
  if (parsed.reduce((sum, table) => sum + table.rows, 0) !== totalRows) {
    throw new Error("legacy_import_preview_invalid");
  }
  return { sourceName, tables: parsed, totalRows: totalRows as number };
}

const previewErrorKeys: Record<string, string> = {
  legacy_import_unreadable: "workbench.onboarding.previewUnreadable",
  legacy_import_unsupported: "workbench.onboarding.previewUnsupported",
  legacy_import_too_large: "workbench.onboarding.previewTooLarge",
  legacy_import_timeout: "workbench.onboarding.previewTimeout",
};

export function legacyImportErrorKey(error: unknown): string {
  return typeof error === "string" &&
    Object.prototype.hasOwnProperty.call(previewErrorKeys, error)
    ? previewErrorKeys[error]
    : "workbench.onboarding.previewFailed";
}

export async function previewLegacyImport(): Promise<LegacyImportPreview | null> {
  const result = await invoke<unknown>("legacy_import_preview");
  return result === null ? null : parsePreview(result);
}

export async function markClashoOnboardingSeen(): Promise<void> {
  await invoke("mark_clasho_onboarding_seen");
}
