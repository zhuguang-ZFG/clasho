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
import {
  connectExternalNewApi,
  disconnectExternalNewApi,
  externalNewApiFailureKey,
  readExternalNewApiStatus,
  refreshExternalNewApi,
  type ExternalNewApiSnapshot,
  type ExternalNewApiStatus,
} from "@/lib/api/externalNewApi";
import { ExternalChannelList } from "@/components/workbench/ExternalChannelList";
import { ExternalModelList } from "@/components/workbench/ExternalModelList";

type ExternalFailure = { key: string; source: "operation" | "status" };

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
  conflict: undefined,
  pending_restore: undefined,
};

const REASON_STATES: Record<ManagedNewApiState, true | undefined> = {
  unavailable: true,
  stopped: undefined,
  starting: undefined,
  ready: undefined,
  stopping: undefined,
  failed: true,
  conflict: true,
  pending_restore: true,
};

/** Supervisor codes stay in the snapshot; users see one sentence. */
const REASON_KEY: Record<string, string> = {
  managed_backend_not_packaged: "workbench.backendReason.notAvailable",
  managed_backend_candidate_unaccepted: "workbench.backendReason.notAvailable",
  managed_backend_bundle_invalid: "workbench.backendReason.notAvailable",
  resource_dir_unavailable: "workbench.backendReason.notAvailable",
  managed_backend_digest_mismatch: "workbench.backendReason.integrityFailed",
  managed_backend_unsupported_platform:
    "workbench.backendReason.unsupportedPlatform",
  managed_backend_private_data_unavailable:
    "workbench.backendReason.privateDataUnavailable",
  managed_backend_instance_busy: "workbench.backendReason.instanceBusy",
  managed_backend_generation_invalid:
    "workbench.backendReason.generationInvalid",
  managed_backend_state_invalid: "workbench.backendReason.stateInvalid",
  managed_backend_preflight_failed: "workbench.backendReason.startupFailed",
  managed_backend_tls_material_failed: "workbench.backendReason.startupFailed",
  managed_backend_credential_failed: "workbench.backendReason.startupFailed",
  managed_backend_launch_failed: "workbench.backendReason.startupFailed",
  managed_backend_port_unavailable: "workbench.backendReason.portUnavailable",
  managed_backend_readiness_failed: "workbench.backendReason.readinessFailed",
  managed_backend_child_exited: "workbench.backendReason.childExited",
  managed_backend_child_lost: "workbench.backendReason.childLost",
  managed_backend_watchdog_unavailable:
    "workbench.backendReason.monitorUnavailable",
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
  const [retrying, setRetrying] = useState(false);
  const [external, setExternal] = useState<ExternalNewApiStatus | null>(null);
  const [externalSnapshot, setExternalSnapshot] =
    useState<ExternalNewApiSnapshot | null>(null);
  const [externalUrl, setExternalUrl] = useState("");
  const [externalToken, setExternalToken] = useState("");
  const [externalModelToken, setExternalModelToken] = useState("");
  const [externalBusy, setExternalBusy] = useState(false);
  const [externalFailure, setExternalFailure] =
    useState<ExternalFailure | null>(null);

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

  const retryStatus = useCallback(async () => {
    setRetrying(true);
    try {
      await refresh();
    } finally {
      setRetrying(false);
    }
  }, [refresh]);

  const loadExternalStatus = useCallback(async () => {
    if (!desktop) return;
    setExternalBusy(true);
    setExternalFailure((current) =>
      current?.source === "status" ? null : current,
    );
    try {
      const next = await readExternalNewApiStatus();
      setExternal(next);
      if (next.baseUrl) setExternalUrl(next.baseUrl);
    } catch (error) {
      setExternalFailure({
        key: externalNewApiFailureKey(error),
        source: "status",
      });
    } finally {
      setExternalBusy(false);
    }
  }, [desktop]);

  useEffect(() => {
    void loadExternalStatus();
  }, [loadExternalStatus]);

  const connectExternal = useCallback(async () => {
    if (!desktop || externalBusy) return;
    setExternalBusy(true);
    setExternalFailure(null);
    try {
      setExternalSnapshot(
        await connectExternalNewApi(
          externalUrl,
          externalToken.trim() || null,
          externalModelToken.trim() || null,
        ),
      );
      setExternalToken("");
      setExternalModelToken("");
      setExternal(await readExternalNewApiStatus());
      setExternalFailure(null);
    } catch (error) {
      setExternalFailure({
        key: externalNewApiFailureKey(error),
        source: "operation",
      });
      setExternalSnapshot(null);
    } finally {
      setExternalBusy(false);
    }
  }, [desktop, externalBusy, externalToken, externalModelToken, externalUrl]);

  const refreshExternal = useCallback(async () => {
    setExternalBusy(true);
    setExternalFailure(null);
    try {
      setExternalSnapshot(await refreshExternalNewApi());
    } catch (error) {
      setExternalFailure({
        key: externalNewApiFailureKey(error),
        source: "operation",
      });
      setExternalSnapshot(null);
    } finally {
      setExternalBusy(false);
    }
  }, []);

  const disconnectExternal = useCallback(async () => {
    setExternalBusy(true);
    setExternalFailure(null);
    try {
      setExternal(await disconnectExternalNewApi());
      setExternalSnapshot(null);
      setExternalToken("");
      setExternalModelToken("");
    } catch (error) {
      setExternalFailure({
        key: externalNewApiFailureKey(error),
        source: "operation",
      });
    } finally {
      setExternalBusy(false);
    }
  }, []);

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
  const reasonKey =
    status && REASON_STATES[status.state]
      ? REASON_KEY[status.reason]
      : undefined;
  const canStart = desktop && !busy && !retrying && STARTABLE[state] === true;
  const canStop =
    desktop &&
    !busy &&
    !retrying &&
    (state === "ready" || state === "starting");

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
              : busy || retrying
                ? t("common.loading")
                : t(STATE_KEY[state])}
          </p>
          {reasonKey && <p>{t(reasonKey)}</p>}
          {status?.version && <p>{status.version}</p>}
          {status?.instanceId && (
            <p>
              {t("workbench.managedBackendInstance")}: {status.instanceId}
            </p>
          )}
          {status?.port != null && (
            <p>
              {t("workbench.managedBackendPort")}: {status.port}
            </p>
          )}
          {status?.lastVerifiedUnix != null && (
            <p>
              {t("workbench.managedBackendLastVerified")}:{" "}
              {new Date(status.lastVerifiedUnix * 1000).toLocaleString()}
            </p>
          )}
          <div className="wb-actions">
            {failed && (
              <button
                type="button"
                className="wb-action"
                disabled={busy || retrying}
                onClick={() => void retryStatus()}
              >
                {t("common.retry")}
              </button>
            )}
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
          {!desktop ? (
            <p className="wb-settings-unavailable">
              <CircleMinus aria-hidden="true" /> {t("workbench.unavailable")}
            </p>
          ) : (
            <>
              <p role={externalFailure ? "alert" : "status"}>
                {externalFailure
                  ? t(externalFailure.key)
                  : externalBusy
                    ? t("common.loading")
                    : external?.configured
                      ? t("workbench.externalNewApiConnected")
                      : t("workbench.externalNewApiNotConnected")}
              </p>
              {externalFailure?.source === "status" && (
                <button
                  type="button"
                  className="wb-action"
                  disabled={externalBusy}
                  onClick={() => void loadExternalStatus()}
                >
                  {t("common.retry")}
                </button>
              )}
              {external?.baseUrl && <p>{external.baseUrl}</p>}
              <label>
                {t("workbench.externalNewApiUrl")}
                <input
                  type="url"
                  autoComplete="url"
                  value={externalUrl}
                  onChange={(event) => setExternalUrl(event.target.value)}
                  disabled={externalBusy}
                />
              </label>
              <label>
                {t("workbench.externalNewApiAccessToken")}
                <input
                  type="password"
                  autoComplete="new-password"
                  value={externalToken}
                  onChange={(event) => setExternalToken(event.target.value)}
                  disabled={externalBusy}
                />
              </label>
              <label>
                {t("workbench.externalNewApiModelToken")}
                <input
                  type="password"
                  autoComplete="new-password"
                  value={externalModelToken}
                  onChange={(event) =>
                    setExternalModelToken(event.target.value)
                  }
                  disabled={externalBusy}
                />
              </label>
              <div className="wb-actions">
                <button
                  type="button"
                  className="wb-action"
                  disabled={
                    externalBusy ||
                    !externalUrl.trim() ||
                    (!externalToken.trim() && !externalModelToken.trim())
                  }
                  onClick={() => void connectExternal()}
                >
                  {t("workbench.externalNewApiConnect")}
                </button>
                {external?.configured && (
                  <>
                    <button
                      type="button"
                      className="wb-action"
                      disabled={externalBusy}
                      onClick={() => void refreshExternal()}
                    >
                      {t("workbench.externalNewApiRefresh")}
                    </button>
                    <button
                      type="button"
                      className="wb-action"
                      disabled={externalBusy}
                      onClick={() => void disconnectExternal()}
                    >
                      {t("workbench.externalNewApiDisconnect")}
                    </button>
                  </>
                )}
              </div>
              <p>{t("workbench.externalNewApiCredentialNote")}</p>
              {externalSnapshot && (
                <div aria-live="polite">
                  <p>
                    {t("workbench.externalNewApiManagementCapability", {
                      state: externalSnapshot.management
                        ? t("workbench.externalNewApiAvailable")
                        : t("workbench.unavailable"),
                    })}
                  </p>
                  <p>
                    {t("workbench.externalNewApiModelCapability", {
                      state: externalSnapshot.model
                        ? t("workbench.externalNewApiAvailable")
                        : t("workbench.unavailable"),
                    })}
                  </p>
                  {externalSnapshot.model && externalSnapshot.models && (
                    <ExternalModelList models={externalSnapshot.models} />
                  )}
                  <p>
                    {t("workbench.externalNewApiObservedAt", {
                      time: new Date(
                        externalSnapshot.observedAt,
                      ).toLocaleString(),
                    })}
                  </p>
                  {externalSnapshot.management && (
                    <>
                      <p>
                        {t("workbench.externalNewApiUsage", {
                          quota:
                            externalSnapshot.quota ??
                            t("workbench.externalNewApiUnknown"),
                          rpm:
                            externalSnapshot.requestsPerMinute ??
                            t("workbench.externalNewApiUnknown"),
                          tpm:
                            externalSnapshot.tokensPerMinute ??
                            t("workbench.externalNewApiUnknown"),
                        })}
                      </p>
                      <p>
                        {t("workbench.externalNewApiChannelCount", {
                          count: externalSnapshot.totalChannels,
                        })}
                      </p>
                      {externalSnapshot.channels.length <
                        externalSnapshot.totalChannels && (
                        <p>
                          {t("workbench.externalNewApiChannelShown", {
                            shown: externalSnapshot.channels.length,
                            count: externalSnapshot.totalChannels,
                          })}
                        </p>
                      )}
                      <ExternalChannelList
                        channels={externalSnapshot.channels}
                      />
                    </>
                  )}
                </div>
              )}
            </>
          )}
        </div>
      </div>
      <button type="button" className="wb-action" onClick={onNavigateToAgent}>
        {t("workbench.agent")} <ArrowRight aria-hidden="true" />
      </button>
    </section>
  );
}
