import { useId, useState } from "react";
import { Search } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  lookupManagedRequest,
  type ManagedRequestRecord,
} from "@/lib/api/managedChannels";

type LookupError =
  | "invalid_request_id"
  | "managed_request_not_found"
  | "managed_authentication_failed"
  | "managed_backend_unavailable"
  | "managed_request_invalid";

function failureKey(error: unknown): LookupError {
  const code =
    typeof error === "string"
      ? error
      : error instanceof Error
        ? error.message
        : "";
  if (code === "invalid_request_id") return "invalid_request_id";
  if (code === "managed_request_not_found") return "managed_request_not_found";
  if (code === "managed_authentication_failed")
    return "managed_authentication_failed";
  if (code === "managed_request_invalid") return "managed_request_invalid";
  return "managed_backend_unavailable";
}

/**
 * Read-only lookup of one managed NewAPI consume record by request id. The
 * native endpoint returns only attribution and billing fields; the panel never
 * receives prompt text or credentials.
 */
export function ManagedRequestLookup({ desktop }: { desktop: boolean }) {
  const { t } = useTranslation();
  const fieldId = useId();
  const [requestId, setRequestId] = useState("");
  const [busy, setBusy] = useState(false);
  const [record, setRecord] = useState<ManagedRequestRecord | null>(null);
  const [error, setError] = useState<LookupError | null>(null);

  const submit = async () => {
    if (!desktop || busy || requestId.trim().length === 0) return;
    setBusy(true);
    setError(null);
    setRecord(null);
    try {
      setRecord(await lookupManagedRequest(requestId));
    } catch (failure) {
      setError(failureKey(failure));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="wb-managed-request-lookup">
      <h3>{t("workbench.managedRequestLookupTitle")}</h3>
      <p>{t("workbench.managedRequestLookupIntro")}</p>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void submit();
        }}
      >
        <label htmlFor={`${fieldId}-request-id`}>
          {t("workbench.managedRequestLookupRequestId")}
        </label>
        <input
          id={`${fieldId}-request-id`}
          value={requestId}
          disabled={!desktop || busy}
          autoComplete="off"
          onChange={(event) => setRequestId(event.target.value)}
        />
        <button
          type="submit"
          className="wb-action"
          disabled={!desktop || busy || requestId.trim().length === 0}
        >
          <Search aria-hidden="true" />{" "}
          {busy
            ? t("workbench.managedRequestLookupBusy")
            : t("workbench.managedRequestLookupSubmit")}
        </button>
      </form>
      {error && (
        <p role="alert">
          {error === "managed_request_not_found"
            ? t("workbench.managedRequestLookupNotFound")
            : error === "invalid_request_id" ||
                error === "managed_request_invalid"
              ? t("workbench.managedRequestLookupInvalid")
              : t("workbench.managedRequestLookupFailed")}
        </p>
      )}
      {record && (
        <dl className="wb-facts" aria-live="polite">
          <div>
            <dt>{t("workbench.managedRequestLookupInstance")}</dt>
            <dd>{record.backendInstanceId}</dd>
          </div>
          <div>
            <dt>{t("workbench.managedRequestLookupRequestId")}</dt>
            <dd>{record.requestId}</dd>
          </div>
          <div>
            <dt>{t("workbench.managedRequestLookupCreatedAt")}</dt>
            <dd>{new Date(record.createdAt * 1000).toLocaleString()}</dd>
          </div>
          <div>
            <dt>{t("workbench.managedRequestLookupChannel")}</dt>
            <dd>
              {record.channelName
                ? `${record.channelName} (#${record.channelId})`
                : `#${record.channelId}`}
            </dd>
          </div>
          <div>
            <dt>{t("workbench.managedRequestLookupModel")}</dt>
            <dd>{record.modelName || t("workbench.unknown")}</dd>
          </div>
          <div>
            <dt>{t("workbench.managedRequestLookupTokens")}</dt>
            <dd>{record.promptTokens + record.completionTokens}</dd>
          </div>
          <div>
            <dt>{t("workbench.managedRequestLookupQuota")}</dt>
            <dd>{record.quota}</dd>
          </div>
          <div>
            <dt>{t("workbench.managedRequestLookupUseTime")}</dt>
            <dd>{record.useTime}</dd>
          </div>
          <div>
            <dt>{t("workbench.managedRequestLookupStream")}</dt>
            <dd>
              {t(
                record.isStream
                  ? "workbench.managedRequestLookupStreamYes"
                  : "workbench.managedRequestLookupStreamNo",
              )}
            </dd>
          </div>
          {record.upstreamRequestId && (
            <div>
              <dt>{t("workbench.managedRequestLookupUpstream")}</dt>
              <dd>{record.upstreamRequestId}</dd>
            </div>
          )}
        </dl>
      )}
    </div>
  );
}
