import { useEffect, useId, useState } from "react";
import { Send, Square, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  cancelManagedChannelTrial,
  lookupManagedRequest,
  previewManagedChannelTrial,
  startManagedChannelTrial,
  type ChannelTrialEvent,
  type ChannelTrialPreview,
  type ManagedChannel,
  type ManagedRequestRecord,
} from "@/lib/api/managedChannels";
import { Channel } from "@tauri-apps/api/core";

type TrialState = "idle" | "sending" | "completed" | "failed" | "cancelled";

export function ManagedChannelTrial({
  channel,
  onClose,
}: {
  channel: ManagedChannel;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const fieldId = useId();
  const [preview, setPreview] = useState<ChannelTrialPreview | null>(null);
  const [previewError, setPreviewError] = useState(false);
  const [model, setModel] = useState("");
  const [prompt, setPrompt] = useState("");
  const [stream, setStream] = useState(true);
  const [trialId, setTrialId] = useState<string | null>(null);
  const [state, setState] = useState<TrialState>("idle");
  const [text, setText] = useState("");
  const [firstTextMs, setFirstTextMs] = useState<number | null>(null);
  const [requestId, setRequestId] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [record, setRecord] = useState<ManagedRequestRecord | null>(null);
  const [unconfirmed, setUnconfirmed] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void previewManagedChannelTrial(channel.id)
      .then((next) => {
        if (cancelled) return;
        setPreview(next);
        setModel(next.modelOptions[0] ?? "");
      })
      .catch(() => {
        if (!cancelled) setPreviewError(true);
      });
    return () => {
      cancelled = true;
    };
  }, [channel.id]);

  const close = () => {
    if (trialId) void cancelManagedChannelTrial(trialId).catch(() => {});
    onClose();
  };

  const start = async () => {
    if (!preview?.canSend || !preview.credentialRef || !model || !prompt.trim())
      return;
    const events = new Channel<ChannelTrialEvent>();
    setState("sending");
    setText("");
    setFirstTextMs(null);
    setRequestId(null);
    setFailure(null);
    setRecord(null);
    setUnconfirmed(false);
    events.onmessage = (event) => {
      switch (event.kind) {
        case "started":
          setRequestId(event.requestId);
          break;
        case "first_text":
          setFirstTextMs(event.elapsedMs);
          break;
        case "delta":
          setText((current) => current + event.text);
          break;
        case "completed":
          setRequestId(event.requestId);
          setState("completed");
          setTrialId(null);
          if (event.requestId) {
            void lookupManagedRequest(event.requestId)
              .then(setRecord)
              .catch(() => setUnconfirmed(true));
          } else {
            setUnconfirmed(true);
          }
          break;
        case "failed":
          setFailure(event.code);
          setState("failed");
          setTrialId(null);
          break;
        case "cancelled":
          setState("cancelled");
          setTrialId(null);
          break;
      }
    };
    try {
      const started = await startManagedChannelTrial(
        {
          channelId: channel.id,
          model,
          credentialRef: preview.credentialRef,
          prompt,
          stream,
          configRevision: preview.configRevision,
        },
        events,
      );
      setTrialId(started.trialId);
    } catch (error) {
      setFailure(error instanceof Error ? error.message : String(error));
      setState("failed");
    }
  };

  const stop = () => {
    if (!trialId) return;
    void cancelManagedChannelTrial(trialId).catch(() => {});
  };

  const promptBytes = new TextEncoder().encode(prompt).length;
  const canSend =
    preview?.canSend === true &&
    preview.credentialRef !== null &&
    model.length > 0 &&
    prompt.trim().length > 0 &&
    promptBytes <= 4096 &&
    state !== "sending";

  return (
    <section className="wb-managed-trial" aria-labelledby={`${fieldId}-title`}>
      <h4 id={`${fieldId}-title`}>{t("workbench.managedTrialTitle")}</h4>
      <p>{t("workbench.managedTrialIntro")}</p>
      {previewError ? (
        <p role="alert">{t("workbench.managedTrialPreviewFailed")}</p>
      ) : !preview ? (
        <p role="status">{t("common.loading")}</p>
      ) : (
        <>
          <p role="status">
            {preview.canSend
              ? t("workbench.managedTrialReady")
              : `${t("workbench.managedTrialNotReady")} (${preview.reason ?? "unknown"})`}
          </p>
          <label htmlFor={`${fieldId}-model`}>
            {t("workbench.managedTrialModel")}
          </label>
          <select
            id={`${fieldId}-model`}
            value={model}
            disabled={state === "sending" || preview.modelOptions.length === 0}
            onChange={(event) => setModel(event.target.value)}
          >
            {preview.modelOptions.map((option) => (
              <option key={option} value={option}>
                {option}
              </option>
            ))}
          </select>
          <label htmlFor={`${fieldId}-prompt`}>
            {t("workbench.managedTrialPrompt")}
          </label>
          <textarea
            id={`${fieldId}-prompt`}
            value={prompt}
            maxLength={4096}
            aria-describedby={`${fieldId}-prompt-bytes`}
            disabled={state === "sending"}
            onChange={(event) => setPrompt(event.target.value)}
          />
          <p id={`${fieldId}-prompt-bytes`}>
            {t("workbench.managedTrialPromptBytes", { used: promptBytes })}
          </p>
          <label>
            <input
              type="checkbox"
              checked={stream}
              disabled={state === "sending"}
              onChange={(event) => setStream(event.target.checked)}
            />{" "}
            {t("workbench.managedTrialStream")}
          </label>
          <div className="wb-actions">
            {state === "sending" ? (
              <button type="button" className="wb-action" onClick={stop}>
                <Square aria-hidden="true" /> {t("workbench.managedTrialStop")}
              </button>
            ) : (
              <button
                type="button"
                className="wb-action"
                disabled={!canSend}
                onClick={() => void start()}
              >
                <Send aria-hidden="true" /> {t("workbench.managedTrialSend")}
              </button>
            )}
          </div>
        </>
      )}
      <div className="wb-actions">
        <button type="button" className="wb-action" onClick={close}>
          <X aria-hidden="true" /> {t("workbench.managedTrialClose")}
        </button>
      </div>
      {text && <pre aria-live="polite">{text}</pre>}
      {firstTextMs !== null && (
        <p>{t("workbench.managedTrialFirstText", { time: firstTextMs })}</p>
      )}
      {requestId && (
        <p>{t("workbench.managedTrialRequestId", { id: requestId })}</p>
      )}
      {state === "completed" && (
        <p role="status">{t("workbench.managedTrialCompleted")}</p>
      )}
      {state === "cancelled" && (
        <p role="status">{t("workbench.managedTrialCancelled")}</p>
      )}
      {failure && (
        <p role="alert">
          {t("workbench.managedTrialFailed", { code: failure })}
        </p>
      )}
      {record && (
        <p>
          {t("workbench.managedTrialAttribution", {
            channel: record.channelName || `#${record.channelId}`,
            model: record.modelName || t("workbench.unknown"),
            tokens: record.promptTokens + record.completionTokens,
          })}
        </p>
      )}
      {(unconfirmed || (state === "completed" && !record && !requestId)) && (
        <p role="status">{t("workbench.managedTrialUnconfirmed")}</p>
      )}
    </section>
  );
}
