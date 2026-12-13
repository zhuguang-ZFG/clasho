import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { readManagedNewApiStatus } from "@/lib/api/managedNewApi";
import {
  applyManagedChannelOperation,
  clearManagedChannelPendingIntent,
  createManagedChannelIntentKey,
  listManagedChannels,
  loadManagedChannelPendingIntent,
  registerManagedChannelIntent,
  saveManagedChannelPendingIntent,
  CHANNEL_STATUS_ENABLED,
  CHANNEL_STATUS_MANUALLY_DISABLED,
  type ManagedChannel,
} from "@/lib/api/managedChannels";

type ManagedError = "ApplyError" | "ApplyUnknown" | "loadError";

type PendingIntent = {
  channelId: number;
  targetStatus: number;
  intentKey: string;
  operationId: string | null;
};

const definiteRejections: Record<string, true> = {
  intent_conflict: true,
  invalid_channel_status: true,
  managed_backend_rejected: true,
  managed_channel_not_found: true,
  operation_conflict: true,
  operation_not_found: true,
};

function statusLabelKey(status: number): string {
  if (status === CHANNEL_STATUS_ENABLED) {
    return "workbench.managedChannelStatusEnabled";
  }
  if (status === CHANNEL_STATUS_MANUALLY_DISABLED) {
    return "workbench.managedChannelStatusDisabled";
  }
  return "workbench.managedChannelStatusAutoDisabled";
}

/**
 * Managed-backend channels with enable/disable. Writes go through the
 * persistent operation identity: one intent per user action, retries reuse
 * the original operation, and an unconfirmed outcome locks further writes
 * until the original operation is reconciled.
 */
export function ManagedChannelList({ desktop }: { desktop: boolean }) {
  const { t } = useTranslation();
  const [ready, setReady] = useState<boolean | null>(null);
  const [channels, setChannels] = useState<ManagedChannel[]>([]);
  const [loading, setLoading] = useState(desktop);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ManagedError | null>(null);
  const [notice, setNotice] = useState(false);
  const [pending, setPending] = useState<PendingIntent | null>(null);
  const [applyLocked, setApplyLocked] = useState(false);
  const resumeStarted = useRef(false);

  const loadChannels = useCallback(async () => {
    const next = await listManagedChannels();
    setChannels(next);
  }, []);

  const executeApply = useCallback(
    async (intent: PendingIntent) => {
      setBusy(true);
      setError(null);
      try {
        if (!intent.operationId) {
          const registration = await registerManagedChannelIntent(
            intent.channelId,
            intent.targetStatus,
            intent.intentKey,
          );
          intent.operationId = registration.operationId;
        }
        const result = await applyManagedChannelOperation(
          intent.operationId,
          intent.channelId,
          intent.targetStatus,
        );
        if (result.status !== intent.targetStatus) {
          throw new Error("operation_outcome_unknown");
        }
        clearManagedChannelPendingIntent();
        setPending(null);
        setApplyLocked(false);
        setNotice(true);
        await loadChannels();
      } catch (failure) {
        const code = typeof failure === "string" ? failure : "";
        if (intent.operationId && definiteRejections[code] !== true) {
          setApplyLocked(true);
          setError("ApplyUnknown");
        } else {
          if (intent.operationId || code === "intent_conflict") {
            clearManagedChannelPendingIntent();
            setPending(null);
            setApplyLocked(false);
          }
          setError("ApplyError");
        }
        setNotice(false);
      } finally {
        setBusy(false);
      }
    },
    [loadChannels],
  );

  const loadAll = useCallback(async () => {
    if (!desktop) return;
    setLoading(true);
    setError(null);
    try {
      const status = await readManagedNewApiStatus();
      const isReady = status.state === "ready";
      setReady(isReady);
      if (isReady) {
        await loadChannels();
      } else {
        setChannels([]);
      }
    } catch {
      setReady(false);
      setChannels([]);
      setError("loadError");
    } finally {
      setLoading(false);
    }
  }, [desktop, loadChannels]);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  useEffect(() => {
    if (!desktop || ready !== true || resumeStarted.current) return;
    resumeStarted.current = true;
    const stored = loadManagedChannelPendingIntent();
    if (!stored) return;
    const intent: PendingIntent = { ...stored, operationId: null };
    setPending(intent);
    void executeApply(intent);
  }, [desktop, executeApply, ready]);

  const toggle = (channel: ManagedChannel) => {
    if (!desktop || busy) return;
    if (applyLocked && pending?.channelId !== channel.id) return;
    const targetStatus =
      channel.status === CHANNEL_STATUS_ENABLED
        ? CHANNEL_STATUS_MANUALLY_DISABLED
        : CHANNEL_STATUS_ENABLED;
    let intent = pending;
    if (
      !intent ||
      intent.channelId !== channel.id ||
      intent.targetStatus !== targetStatus
    ) {
      intent = {
        channelId: channel.id,
        targetStatus,
        intentKey: createManagedChannelIntentKey(),
        operationId: null,
      };
      setPending(intent);
      saveManagedChannelPendingIntent({
        channelId: intent.channelId,
        targetStatus: intent.targetStatus,
        intentKey: intent.intentKey,
      });
    }
    void executeApply(intent);
  };

  const liveMessage = loading
    ? t("common.loading")
    : notice
      ? t("workbench.managedChannelUpdated")
      : "";

  return (
    <div className="wb-managed-channels">
      <h3>{t("workbench.managedChannelsTitle")}</h3>
      {loading ? (
        <p role="status">{liveMessage}</p>
      ) : error === "loadError" ? (
        <>
          <p role="alert">{t("workbench.managedChannelsLoadError")}</p>
          <button
            type="button"
            className="wb-action"
            onClick={() => void loadAll()}
          >
            {t("common.retry")}
          </button>
        </>
      ) : ready !== true ? (
        <p>{t("workbench.managedChannelsNotRunning")}</p>
      ) : channels.length === 0 ? (
        <p>{t("workbench.managedChannelsEmpty")}</p>
      ) : (
        <ul>
          {channels.map((channel) => {
            const manageable =
              channel.status === CHANNEL_STATUS_ENABLED ||
              channel.status === CHANNEL_STATUS_MANUALLY_DISABLED;
            const toggleDisabled =
              busy ||
              (applyLocked && pending?.channelId !== channel.id) ||
              (pending !== null &&
                pending.operationId !== null &&
                pending.channelId !== channel.id);
            return (
              <li key={channel.id}>
                <span>{channel.name}</span>{" "}
                <span>{t(statusLabelKey(channel.status))}</span>{" "}
                {manageable && (
                  <button
                    type="button"
                    className="wb-action"
                    disabled={toggleDisabled}
                    onClick={() => toggle(channel)}
                  >
                    {channel.status === CHANNEL_STATUS_ENABLED
                      ? t("workbench.managedChannelDisable")
                      : t("workbench.managedChannelEnable")}
                  </button>
                )}
              </li>
            );
          })}
        </ul>
      )}
      <p role="status" aria-live="polite">
        {liveMessage}
      </p>
      {error && error !== "loadError" && (
        <p role="alert">{t(`workbench.managedChannel${error}`)}</p>
      )}
    </div>
  );
}
