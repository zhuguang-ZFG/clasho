import { useCallback, useEffect, useState } from "react";
import { ArrowRight, CircleMinus, Database, Play, Square } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  readManagedNewApiStatus,
  startManagedNewApi,
  stopManagedNewApi,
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

const STARTABLE: Record<ManagedNewApiState, true | undefined> = {
  unavailable: undefined,
  stopped: true,
  starting: undefined,
  ready: undefined,
  stopping: undefined,
  failed: true,
  conflict: true,
  pending_restore: true,
};

/** Explicit managed backend controls. Reading the panel never starts it. */
export function ManagedBackendSettings({
  desktop,
  onNavigateToAgent,
}: {
  desktop: boolean;
  onNavigateToAgent: () => void;
}) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<ManagedNewApiStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);

  const refresh = useCallback(async () => {
    if (!desktop) return;
    setFailed(false);
    try {
      setStatus(await readManagedNewApiStatus());
    } catch {
      setFailed(true);
    }
  }, [desktop]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const transient =
    status?.state === "starting" || status?.state === "stopping";
  useEffect(() => {
    if (!desktop || !transient) return;
    const timer = setInterval(() => void refresh(), 1000);
    return () => clearInterval(timer);
  }, [desktop, transient, refresh]);

  const run = useCallback(
    async (action: () => Promise<ManagedNewApiStatus>) => {
      if (!desktop) return;
      setBusy(true);
      setFailed(false);
      try {
        setStatus(await action());
      } catch {
        setFailed(true);
      } finally {
        setBusy(false);
      }
    },
    [desktop],
  );

  const state = status?.state ?? "unavailable";
  const canStart = desktop && !busy && STARTABLE[state] === true;
  const canStop =
    desktop && !busy && (state === "ready" || state === "starting");

  return (
    <section
      className="wb-card wb-settings-card"
      aria-labelledby="managed-backend-settings-title"
      data-settings-section="backends"
    >
      <h2 id="managed-backend-settings-title">
        <Database aria-hidden="true" />{" "}
        {t("workbench.settingsGroups.backends.title")}
      </h2>
      <div className="wb-facts">
        <div aria-labelledby="managed-newapi-title">
          <h3 id="managed-newapi-title">{t("workbench.gateway")}</h3>
          <p role={failed ? "alert" : "status"}>
            {failed
              ? t("workbench.snapshotReadError")
              : busy
                ? t("common.loading")
                : t(STATE_KEY[state])}
          </p>
          {status?.reason && <p>{status.reason}</p>}
          {status?.version && <p>{status.version}</p>}
          <div className="wb-actions">
            <button
              type="button"
              className="wb-action"
              disabled={!canStart}
              onClick={() => void run(startManagedNewApi)}
            >
              <Play aria-hidden="true" /> {t("workbench.managedBackendStart")}
            </button>
            <button
              type="button"
              className="wb-action"
              disabled={!canStop}
              onClick={() => void run(stopManagedNewApi)}
            >
              <Square aria-hidden="true" /> {t("workbench.managedBackendStop")}
            </button>
          </div>
        </div>
        <div aria-labelledby="external-newapi-title">
          <h3 id="external-newapi-title">
            {t("workbench.settingsGroups.external.title")}
          </h3>
          <p className="wb-settings-unavailable">
            <CircleMinus aria-hidden="true" /> {t("workbench.unavailable")}
          </p>
          <p>{t("workbench.managedBackendExternalUnavailable")}</p>
          <p>{t("workbench.settingsGroups.backends.reason")}</p>
        </div>
      </div>
      <button type="button" className="wb-action" onClick={onNavigateToAgent}>
        {t("workbench.agent")} <ArrowRight aria-hidden="true" />
      </button>
    </section>
  );
}
