import { useCallback, useEffect, useId, useRef, useState } from "react";
import { Route } from "lucide-react";
import { useTranslation } from "react-i18next";
import { piApi } from "@/lib/api/pi";
import {
  PI_GATEWAY_BASE_URL,
  PI_TAKEOVER_PROFILE_ID,
  applyPiTakeoverOperation,
  clearPiTakeoverPendingIntent,
  createPiTakeoverIntentKey,
  loadPiTakeoverPendingIntent,
  previewPiTakeover,
  readPiTakeoverStatus,
  registerPiTakeoverIntent,
  restorePiTakeover,
  savePiTakeoverPendingIntent,
  type PiDefaults,
  type PiTakeoverPreview,
  type PiTakeoverState,
  type PiTakeoverStatus,
} from "@/lib/api/piTakeover";

type Busy = "preview" | "apply" | "restore" | null;
type ActionError =
  | "previewError"
  | "applyError"
  | "applyUnknown"
  | "restoreError";
type Notice = "previewReady" | "applied" | "restored" | "restoreUnconfirmed";
type PendingIntent = {
  previewId: string;
  intentKey: string;
  operationId: string | null;
};

const stateLabels: Partial<Record<PiTakeoverState, string>> = {
  none: "workbench.piTakeover.stateNone",
  active: "workbench.piTakeover.stateActive",
  conflict: "workbench.piTakeover.stateConflict",
};

const warningLabels: Record<string, string> = {
  existing_provider_differs:
    "workbench.piTakeover.warningExistingProviderDiffers",
};

const definiteRejections: Record<string, true> = {
  active_conflict: true,
  intent_conflict: true,
  invalid_profile: true,
  invalid_source: true,
  operation_conflict: true,
  operation_not_found: true,
  preview_missing: true,
  provider_conflict: true,
  source_changed: true,
};

function displayValue(value: string | null | undefined, unset: string) {
  const trimmed = value?.trim();
  return trimmed ? trimmed : unset;
}

function formatDefaults(
  defaults: PiDefaults | null | undefined,
  unset: string,
) {
  if (!defaults) return unset;
  return `${displayValue(defaults.provider, unset)} / ${displayValue(
    defaults.model,
    unset,
  )}`;
}

export function PiTakeoverCard({
  desktop,
  profileId = PI_TAKEOVER_PROFILE_ID,
}: {
  desktop: boolean;
  profileId?: string;
}) {
  const { t } = useTranslation();
  const fieldId = useId();
  const [status, setStatus] = useState<PiTakeoverStatus | null>(null);
  const [statusLoading, setStatusLoading] = useState(desktop);
  const [statusFailed, setStatusFailed] = useState(false);
  const [busy, setBusy] = useState<Busy>(null);
  const [error, setError] = useState<ActionError | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [preview, setPreview] = useState<PiTakeoverPreview | null>(null);
  const [stale, setStale] = useState(false);
  const pendingIntent = useRef<PendingIntent | null>(null);
  const statusRequest = useRef(0);
  const [hasPendingIntent, setHasPendingIntent] = useState(false);
  const [applyLocked, setApplyLocked] = useState(false);
  const baseUrl = PI_GATEWAY_BASE_URL;
  const [modelId, setModelId] = useState("");

  const setPending = useCallback((pending: PendingIntent | null) => {
    pendingIntent.current = pending;
    setHasPendingIntent(pending !== null);
  }, []);

  const refresh = useCallback(async () => {
    if (!desktop) return;
    const request = ++statusRequest.current;
    setStatusLoading(true);
    setStatusFailed(false);
    try {
      const next = await readPiTakeoverStatus(profileId);
      if (request !== statusRequest.current) return;
      setStatus(next);
    } catch {
      if (request !== statusRequest.current) return;
      setStatus(null);
      setStatusFailed(true);
    } finally {
      if (request === statusRequest.current) setStatusLoading(false);
    }
  }, [desktop, profileId]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const executeApply = useCallback(
    async (pending: PendingIntent) => {
      setBusy("apply");
      setError(null);
      try {
        if (!pending.operationId) {
          const registration = await registerPiTakeoverIntent(
            profileId,
            pending.previewId,
            pending.intentKey,
          );
          pending.operationId = registration.operationId;
        }
        const nextStatus = await applyPiTakeoverOperation(pending.operationId);
        if (nextStatus.state !== "active" || !nextStatus.saved) {
          throw new Error("operation_outcome_unknown");
        }
        statusRequest.current += 1;
        setStatus(nextStatus);
        clearPiTakeoverPendingIntent();
        setStatusFailed(false);
        setStatusLoading(false);
        setPending(null);
        setApplyLocked(false);
        setPreview(null);
        setStale(false);
        setNotice("applied");
      } catch (failure) {
        const code = typeof failure === "string" ? failure : "";
        if (pending.operationId && definiteRejections[code] !== true) {
          setApplyLocked(true);
          setError("applyUnknown");
        } else {
          if (pending.operationId || code === "intent_conflict") {
            clearPiTakeoverPendingIntent();
            setPending(null);
            setPreview(null);
            setStale(true);
            setApplyLocked(false);
          }
          setError("applyError");
        }
        setNotice(null);
      } finally {
        setBusy(null);
      }
    },
    [profileId, setPending],
  );

  const resumeStarted = useRef(false);
  useEffect(() => {
    if (!desktop || resumeStarted.current) return;
    resumeStarted.current = true;
    const stored = loadPiTakeoverPendingIntent(profileId);
    if (!stored) return;
    const pending: PendingIntent = {
      previewId: stored.previewId,
      intentKey: stored.intentKey,
      operationId: null,
    };
    setPending(pending);
    void executeApply(pending);
  }, [desktop, executeApply, profileId, setPending]);

  const invalidatePreview = () => {
    if (pendingIntent.current) clearPiTakeoverPendingIntent();
    setPending(null);
    if (!preview) return;
    setPreview(null);
    setStale(true);
  };

  const updateModelId = (value: string) => {
    if (applyLocked) return;
    setModelId(value);
    setError(null);
    setNotice(null);
    invalidatePreview();
  };

  const requestPreview = async () => {
    const nextBaseUrl = baseUrl.trim();
    const nextModelId = modelId.trim();
    if (!desktop || busy || applyLocked || !nextBaseUrl || !nextModelId) return;
    setBusy("preview");
    setError(null);
    try {
      setPreview(await previewPiTakeover(profileId, nextBaseUrl, nextModelId));
      clearPiTakeoverPendingIntent();
      setPending(null);
      setApplyLocked(false);
      setStale(false);
      setNotice("previewReady");
    } catch {
      setPreview(null);
      setError("previewError");
      setNotice(null);
    } finally {
      setBusy(null);
    }
  };

  const requestApply = async () => {
    if (!desktop || busy) return;
    let pending = pendingIntent.current;
    if (!pending) {
      if (!preview) return;
      pending = {
        previewId: preview.previewId,
        intentKey: createPiTakeoverIntentKey(),
        operationId: null,
      };
      setPending(pending);
      savePiTakeoverPendingIntent({
        profileId,
        previewId: pending.previewId,
        intentKey: pending.intentKey,
      });
    } else if (preview && pending.previewId !== preview.previewId) {
      pending = {
        previewId: preview.previewId,
        intentKey: createPiTakeoverIntentKey(),
        operationId: null,
      };
      setPending(pending);
      savePiTakeoverPendingIntent({
        profileId,
        previewId: pending.previewId,
        intentKey: pending.intentKey,
      });
    }
    await executeApply(pending);
  };

  const requestRestore = async () => {
    if (!desktop || busy || hasPendingIntent || applyLocked) return;
    setBusy("restore");
    setError(null);
    try {
      const nextStatus = await restorePiTakeover(profileId);
      if (
        nextStatus.profileId !== profileId ||
        nextStatus.state !== "none" ||
        nextStatus.activeGeneration !== null
      ) {
        throw new Error("restore_incomplete");
      }
      statusRequest.current += 1;
      const original = status?.defaultsBefore;
      // getCurrentState reads the native default profile only. Never credit
      // that read to another profile or turn a readback into verification.
      const current =
        profileId === PI_TAKEOVER_PROFILE_ID
          ? await piApi.getCurrentState("pi").catch(() => null)
          : null;
      const defaults = current
        ? { provider: current.defaultProviderId, model: current.defaultModelId }
        : null;
      const matches =
        defaults?.provider?.trim() &&
        defaults.model?.trim() &&
        defaults.provider === original?.provider &&
        defaults.model === original.model;
      setStatus({
        ...nextStatus,
        defaultsBefore: original ?? null,
        defaultsAfter: defaults,
        verified: false,
      });
      setStatusFailed(false);
      setStatusLoading(false);
      clearPiTakeoverPendingIntent();
      setPending(null);
      setApplyLocked(false);
      setPreview(null);
      setStale(false);
      setNotice(matches ? "restored" : "restoreUnconfirmed");
    } catch {
      setError("restoreError");
      setNotice(null);
    } finally {
      setBusy(null);
    }
  };

  const currentStateLabel = statusLoading
    ? t("common.loading")
    : status
      ? t(stateLabels[status.state] ?? "workbench.unknown")
      : t("workbench.unknown");
  const canPreview =
    desktop &&
    busy === null &&
    !applyLocked &&
    baseUrl.trim().length > 0 &&
    modelId.trim().length > 0;
  const canApply =
    desktop && busy === null && (preview !== null || hasPendingIntent);
  const canRestore =
    desktop &&
    busy === null &&
    status !== null &&
    status.state !== "none" &&
    !hasPendingIntent &&
    !applyLocked;
  const liveMessage = !desktop
    ? t("workbench.desktopRequired")
    : statusLoading
      ? t("workbench.piTakeover.statusLoading")
      : busy === "preview"
        ? t("workbench.piTakeover.previewBusy")
        : busy === "apply"
          ? t("workbench.piTakeover.applyBusy")
          : busy === "restore"
            ? t("workbench.piTakeover.restoreBusy")
            : notice
              ? t(`workbench.piTakeover.${notice}`)
              : stale
                ? t("workbench.piTakeover.previewStale")
                : "";

  return (
    <section
      className="wb-card wb-takeover-card"
      aria-labelledby="wb-pi-takeover-title"
    >
      <h2 id="wb-pi-takeover-title">
        <Route aria-hidden="true" /> {t("workbench.piTakeover.title")}
      </h2>
      <p>{t("workbench.piTakeover.intro")}</p>
      {!desktop && (
        <p id="wb-pi-takeover-desktop">{t("workbench.desktopRequired")}</p>
      )}

      <dl className="wb-facts">
        <div>
          <dt>{t("workbench.piTakeover.state")}</dt>
          <dd>{currentStateLabel}</dd>
        </div>
        <div>
          <dt>{t("workbench.piTakeover.accessMethod")}</dt>
          <dd>
            {t("workbench.piTakeover.fixedGateway")} · {baseUrl}
          </dd>
        </div>
        <div>
          <dt>{t("workbench.piTakeover.activeGeneration")}</dt>
          <dd>
            {displayValue(status?.activeGeneration, t("workbench.unknown"))}
          </dd>
        </div>
        <div>
          <dt>{t("workbench.piTakeover.profileSource")}</dt>
          <dd>{displayValue(status?.sourceDir, t("workbench.unknown"))}</dd>
        </div>
        {status?.sourceDigest && (
          <div>
            <dt>{t("workbench.piTakeover.sourceDigest")}</dt>
            <dd>{status.sourceDigest.slice(0, 12)}</dd>
          </div>
        )}
        <div>
          <dt>{t("workbench.piTakeover.defaultsBefore")}</dt>
          <dd>
            {formatDefaults(
              status?.defaultsBefore,
              t("workbench.piTakeover.unset"),
            )}
          </dd>
        </div>
        <div>
          <dt>{t("workbench.piTakeover.defaultsAfter")}</dt>
          <dd>
            {notice === "restoreUnconfirmed" && !status?.defaultsAfter
              ? t("workbench.unknown")
              : formatDefaults(
                  status?.defaultsAfter,
                  t(
                    notice === "restoreUnconfirmed"
                      ? "workbench.unknown"
                      : "workbench.piTakeover.unset",
                  ),
                )}
          </dd>
        </div>
        <div>
          <dt>{t("workbench.piTakeover.saved")}</dt>
          <dd>
            {status
              ? status.saved
                ? t("workbench.piTakeover.yes")
                : t("workbench.piTakeover.no")
              : t("workbench.unknown")}
          </dd>
        </div>
        <div>
          <dt>{t("workbench.piTakeover.verification")}</dt>
          <dd>{t("workbench.piTakeover.notVerifiedSlice")}</dd>
        </div>
      </dl>

      {status?.state === "active" && (
        <div className="wb-takeover-badge">
          <strong>{t("workbench.piTakeover.savedNotVerified")}</strong>
          <p>{t("workbench.piTakeover.notVerifiedNote")}</p>
        </div>
      )}
      {status?.reason && (
        <p>
          <strong>{t("workbench.piTakeover.reason")}:</strong> {status.reason}
        </p>
      )}

      <div className="wb-takeover-fields">
        <label className="wb-takeover-field" htmlFor={`${fieldId}-base-url`}>
          <span>{t("workbench.piTakeover.baseUrl")}</span>
          <input
            id={`${fieldId}-base-url`}
            className="wb-takeover-input"
            type="url"
            value={baseUrl}
            placeholder={t("workbench.piTakeover.baseUrlPlaceholder")}
            autoComplete="off"
            spellCheck={false}
            readOnly
            disabled={!desktop || busy !== null}
          />
        </label>
        <label className="wb-takeover-field" htmlFor={`${fieldId}-model-id`}>
          <span>{t("workbench.piTakeover.modelId")}</span>
          <input
            id={`${fieldId}-model-id`}
            className="wb-takeover-input"
            type="text"
            value={modelId}
            placeholder={t("workbench.piTakeover.modelIdPlaceholder")}
            autoComplete="off"
            spellCheck={false}
            disabled={!desktop || busy !== null || applyLocked}
            onChange={(event) => updateModelId(event.target.value)}
          />
        </label>
      </div>

      <div className="wb-takeover-actions">
        <button
          type="button"
          className="wb-action"
          disabled={!canPreview}
          onClick={() => void requestPreview()}
        >
          {t("workbench.piTakeover.preview")}
        </button>
        <button
          type="button"
          className="wb-action"
          disabled={!canApply}
          onClick={() => void requestApply()}
        >
          {t("workbench.piTakeover.apply")}
        </button>
        <button
          type="button"
          className="wb-action"
          disabled={!canRestore}
          onClick={() => void requestRestore()}
        >
          {t("workbench.piTakeover.restore")}
        </button>
      </div>

      <p role="status" aria-live="polite" className="wb-takeover-live">
        {liveMessage}
      </p>
      {error && <p role="alert">{t(`workbench.piTakeover.${error}`)}</p>}
      {statusFailed && (
        <div role="alert">
          <p>{t("workbench.piTakeover.statusError")}</p>
          <button
            type="button"
            className="wb-action"
            disabled={statusLoading}
            onClick={() => void refresh()}
          >
            {t("common.retry")}
          </button>
        </div>
      )}

      {preview && (
        <div className="wb-takeover-preview">
          <p>
            {t("workbench.piTakeover.previewSummary", {
              before: formatDefaults(
                preview.defaultsBefore,
                t("workbench.piTakeover.unset"),
              ),
              after: formatDefaults(
                preview.defaultsAfter,
                t("workbench.piTakeover.unset"),
              ),
            })}
          </p>
          {preview.warnings.length > 0 && (
            <div className="wb-takeover-warnings">
              <h3>{t("workbench.piTakeover.warnings")}</h3>
              <ul>
                {preview.warnings.map((warning, index) => (
                  <li key={`${warning}-${index}`}>
                    {warningLabels[warning]
                      ? t(warningLabels[warning])
                      : warning}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      )}
    </section>
  );
}
