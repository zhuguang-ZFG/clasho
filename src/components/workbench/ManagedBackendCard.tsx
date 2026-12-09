import { useCallback, useEffect, useState } from "react";
import { Database, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  readManagedNewApiStatus,
  type ManagedNewApiStatus,
} from "@/lib/api/managedNewApi";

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

  const verified = status?.reason === "runtime_supervisor_not_implemented";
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
            : verified
              ? t("workbench.managedBackendSupervisorMissing")
              : t("workbench.settingsGroups.backends.reason")}
      </p>
      {status?.version && <p>{status.version}</p>}
      {digest && <p>SHA-256: {digest.slice(0, 12)}</p>}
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
