import { useCallback, useEffect, useState } from "react";
import { Database, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  readManagedNewApiStatus,
  type ManagedNewApiState,
  type ManagedNewApiStatus,
} from "@/lib/api/managedNewApi";

const STATE_KEY: Record<ManagedNewApiState, string> = {
  unavailable: "workbench.unavailable",
  stopped: "workbench.managedBackendStopped",
  starting: "workbench.managedBackendStarting",
  ready: "workbench.managedBackendReady",
  stopping: "workbench.managedBackendStopping",
  failed: "workbench.managedBackendFailed",
  conflict: "workbench.managedBackendConflict",
  pending_restore: "workbench.managedBackendPendingRestore",
};

/** Read-only managed backend status. It never starts or probes the service. */
export function ManagedBackendCard({ desktop }: { desktop: boolean }) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<ManagedNewApiStatus | null>(null);
  const [loading, setLoading] = useState(false);
  const [failed, setFailed] = useState(false);

  const refresh = useCallback(async () => {
    if (!desktop) return;
    setLoading(true);
    setFailed(false);
    try {
      setStatus(await readManagedNewApiStatus());
    } catch {
      setFailed(true);
      setStatus(null);
    } finally {
      setLoading(false);
    }
  }, [desktop]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const state = status?.state ?? "unavailable";
  const digest = status?.executableSha256;

  return (
    <section
      className="wb-card wb-backend-card"
      aria-labelledby="wb-backend-title"
    >
      <h2 id="wb-backend-title">
        <Database aria-hidden="true" />{" "}
        {t("workbench.settingsGroups.backends.title")}
      </h2>
      <p role={failed ? "alert" : "status"}>
        {loading
          ? t("common.loading")
          : failed
            ? t("workbench.snapshotReadError")
            : t(STATE_KEY[state])}
      </p>
      {status?.version && <p>{status.version}</p>}
      {digest && <p>SHA-256: {digest.slice(0, 12)}</p>}
      {status?.port !== null && status?.port !== undefined && (
        <p>
          {t("workbench.managedBackendPort")}: {status.port}
        </p>
      )}
      <button
        type="button"
        className="wb-action"
        disabled={!desktop || loading}
        onClick={() => void refresh()}
      >
        <RefreshCw aria-hidden="true" /> {t("common.retry")}
      </button>
    </section>
  );
}
