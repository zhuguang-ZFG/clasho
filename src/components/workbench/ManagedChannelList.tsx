import { useCallback, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { readManagedNewApiStatus } from "@/lib/api/managedNewApi";
import { ManagedChannelTrial } from "@/components/workbench/ManagedChannelTrial";
import {
  applyManagedChannelCreateOperation,
  applyManagedChannelDeleteOperation,
  applyManagedChannelOperation,
  applyManagedChannelUpdateOperation,
  clearManagedChannelPendingIntent,
  createManagedChannelIntentKey,
  listManagedChannels,
  loadManagedChannelPendingIntent,
  readManagedChannelCredential,
  rebindManagedChannelCredential,
  registerManagedChannelCredential,
  revokeManagedChannelCredential,
  registerManagedChannelCreateIntent,
  registerManagedChannelDeleteIntent,
  registerManagedChannelIntent,
  registerManagedChannelUpdateIntent,
  saveManagedChannelPendingIntent,
  testManagedChannel,
  CHANNEL_STATUS_ENABLED,
  CHANNEL_STATUS_MANUALLY_DISABLED,
  type ManagedChannel,
  type ManagedChannelCreateFields,
  type ManagedChannelCredential,
  type ManagedChannelTestResult,
  type ManagedChannelUpdateFields,
} from "@/lib/api/managedChannels";

type ManagedError = "ApplyError" | "ApplyUnknown" | "loadError";

type PendingIntent = {
  channelId: number | null;
  action: "status" | "delete" | "create" | "update";
  targetStatus: number | null;
  fields?: ManagedChannelCreateFields | ManagedChannelUpdateFields;
  intentKey: string;
  operationId: string | null;
};

const definiteRejections: Record<string, true> = {
  intent_conflict: true,
  invalid_channel_create: true,
  invalid_channel_id: true,
  invalid_channel_status: true,
  invalid_channel_update: true,
  managed_backend_rejected: true,
  managed_channel_not_found: true,
  operation_conflict: true,
  operation_not_found: true,
};

function updateViewMatches(
  view: ManagedChannel,
  fields: ManagedChannelUpdateFields,
): boolean {
  return (
    view.id === fields.channelId &&
    view.name === fields.name &&
    view.type === fields.type &&
    view.group === fields.group &&
    view.models === fields.models.join(",") &&
    view.baseUrl === fields.baseUrl
  );
}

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
  const [probeBusy, setProbeBusy] = useState<number | null>(null);
  const [probeResults, setProbeResults] = useState<
    Record<number, ManagedChannelTestResult | "error">
  >({});
  const [error, setError] = useState<ManagedError | null>(null);
  const [notice, setNotice] = useState<
    "status" | "delete" | "create" | "update" | null
  >(null);
  const fieldId = useId();
  const [formName, setFormName] = useState("");
  const [formType, setFormType] = useState("1");
  const [formGroup, setFormGroup] = useState("default");
  const [formModels, setFormModels] = useState("");
  const [formBaseUrl, setFormBaseUrl] = useState("");
  const [formKey, setFormKey] = useState("");
  const [formStatus, setFormStatus] = useState("1");
  const [armedDeleteId, setArmedDeleteId] = useState<number | null>(null);
  const [editingId, setEditingId] = useState<number | null>(null);
  const [trialId, setTrialId] = useState<number | null>(null);
  const [credential, setCredential] = useState<ManagedChannelCredential | null>(
    null,
  );
  const [credentialLoaded, setCredentialLoaded] = useState(false);
  const [credentialError, setCredentialError] = useState(false);
  const credentialRequest = useRef(0);
  const [tokenInput, setTokenInput] = useState("");
  const [credentialBusy, setCredentialBusy] = useState(false);
  const [credentialActionError, setCredentialActionError] = useState<
    string | null
  >(null);
  const [armedCredentialRevoke, setArmedCredentialRevoke] = useState(false);
  const [editName, setEditName] = useState("");
  const [editType, setEditType] = useState("1");
  const [editGroup, setEditGroup] = useState("");
  const [editModels, setEditModels] = useState("");
  const [editBaseUrl, setEditBaseUrl] = useState("");
  const [pending, setPending] = useState<PendingIntent | null>(null);
  const [applyLocked, setApplyLocked] = useState(false);
  // The resume path only owns an intent that was already on disk when this
  // pane mounted. Reading localStorage later could pick up the intent a
  // just-started user action just saved and execute that write twice.
  const [storedIntent] = useState(loadManagedChannelPendingIntent);
  const resumeStarted = useRef(false);

  const loadChannels = useCallback(async () => {
    const next = await listManagedChannels();
    setChannels(next);
  }, []);

  const runProbe = async (channel: ManagedChannel) => {
    if (!desktop || probeBusy !== null) return;
    setProbeBusy(channel.id);
    setProbeResults((previous) => {
      const next = { ...previous };
      delete next[channel.id];
      return next;
    });
    try {
      const result = await testManagedChannel(channel.id);
      setProbeResults((previous) => ({ ...previous, [channel.id]: result }));
      await loadChannels();
    } catch {
      setProbeResults((previous) => ({ ...previous, [channel.id]: "error" }));
    } finally {
      setProbeBusy(null);
    }
  };

  const resetCredential = useCallback(() => {
    credentialRequest.current += 1;
    setCredential(null);
    setCredentialLoaded(false);
    setCredentialError(false);
    setTokenInput("");
    setCredentialActionError(null);
    setArmedCredentialRevoke(false);
  }, []);

  const credentialFailureKey = (failure: unknown): string => {
    const code =
      typeof failure === "string"
        ? failure
        : failure instanceof Error
          ? failure.message
          : "";
    if (
      code === "managed_credential_rejected" ||
      code === "managed_credential_invalid_token"
    ) {
      return "workbench.managedCredentialRejected";
    }
    if (code === "managed_credential_vault_locked") {
      return "workbench.managedCredentialVaultLocked";
    }
    return "workbench.managedCredentialUnavailable";
  };

  // The credential read is metadata only (no vault access). A slower response
  // for a previously selected channel must not overwrite the current panel.
  const loadCredential = useCallback(async (channelId: number) => {
    const request = ++credentialRequest.current;
    setCredential(null);
    setCredentialLoaded(false);
    setCredentialError(false);
    try {
      const next = await readManagedChannelCredential(channelId);
      if (credentialRequest.current !== request) return;
      setCredential(next);
    } catch {
      if (credentialRequest.current !== request) return;
      setCredentialError(true);
    } finally {
      if (credentialRequest.current === request) setCredentialLoaded(true);
    }
  }, []);

  const executeApply = useCallback(
    async (intent: PendingIntent, createKey = "") => {
      setBusy(true);
      setError(null);
      try {
        if (!intent.operationId) {
          if (intent.action === "delete") {
            intent.operationId = (
              await registerManagedChannelDeleteIntent(
                intent.channelId as number,
                intent.intentKey,
              )
            ).operationId;
          } else if (intent.action === "create") {
            intent.operationId = (
              await registerManagedChannelCreateIntent(
                intent.fields as ManagedChannelCreateFields,
                intent.intentKey,
              )
            ).operationId;
          } else if (intent.action === "update") {
            intent.operationId = (
              await registerManagedChannelUpdateIntent(
                intent.fields as ManagedChannelUpdateFields,
                intent.intentKey,
              )
            ).operationId;
          } else {
            intent.operationId = (
              await registerManagedChannelIntent(
                intent.channelId as number,
                intent.targetStatus as number,
                intent.intentKey,
              )
            ).operationId;
          }
        }
        if (intent.action === "create") {
          const fields = intent.fields as
            | ManagedChannelCreateFields
            | undefined;
          if (!fields) throw new Error("operation_outcome_unknown");
          const view = await applyManagedChannelCreateOperation(
            intent.operationId,
            fields,
            createKey,
          );
          if (
            view.name !== fields.name ||
            view.models !== fields.models.join(",")
          ) {
            throw new Error("operation_outcome_unknown");
          }
        } else if (intent.action === "delete") {
          const result = await applyManagedChannelDeleteOperation(
            intent.operationId,
            intent.channelId as number,
          );
          if (!result.deleted || result.channelId !== intent.channelId) {
            throw new Error("operation_outcome_unknown");
          }
        } else if (intent.action === "update") {
          const fields = intent.fields as
            | ManagedChannelUpdateFields
            | undefined;
          if (!fields) throw new Error("operation_outcome_unknown");
          const view = await applyManagedChannelUpdateOperation(
            intent.operationId,
            fields,
          );
          if (!updateViewMatches(view, fields)) {
            throw new Error("operation_outcome_unknown");
          }
        } else {
          const result = await applyManagedChannelOperation(
            intent.operationId,
            intent.channelId as number,
            intent.targetStatus as number,
          );
          if (result.status !== intent.targetStatus) {
            throw new Error("operation_outcome_unknown");
          }
        }
        clearManagedChannelPendingIntent();
        setPending(null);
        setApplyLocked(false);
        setArmedDeleteId(null);
        setEditingId(null);
        resetCredential();
        if (intent.action === "create") setFormKey("");
        setNotice(intent.action);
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
        setNotice(null);
      } finally {
        setBusy(false);
      }
    },
    [loadChannels, resetCredential],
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
    if (!storedIntent) return;
    const intent: PendingIntent = { ...storedIntent, operationId: null };
    setPending(intent);
    if (intent.action === "create" && intent.fields) {
      const fields = intent.fields as ManagedChannelCreateFields;
      setFormName(fields.name);
      setFormType(String(fields.type));
      setFormGroup(fields.group);
      setFormModels(fields.models.join(", "));
      setFormBaseUrl(fields.baseUrl);
      setFormStatus(String(fields.status));
    }
    if (intent.action === "update" && intent.fields) {
      const fields = intent.fields as ManagedChannelUpdateFields;
      setEditingId(fields.channelId);
      setEditName(fields.name);
      setEditType(String(fields.type));
      setEditGroup(fields.group);
      setEditModels(fields.models.join(", "));
      setEditBaseUrl(fields.baseUrl);
    }
    void executeApply(intent);
  }, [desktop, executeApply, ready, storedIntent]);

  const ensureIntent = (
    channelId: number,
    action: "status" | "delete",
    targetStatus: number | null,
  ): PendingIntent => {
    let intent = pending;
    if (
      !intent ||
      intent.channelId !== channelId ||
      intent.action !== action ||
      intent.targetStatus !== targetStatus
    ) {
      intent = {
        channelId,
        action,
        targetStatus,
        intentKey: createManagedChannelIntentKey(),
        operationId: null,
      };
      setPending(intent);
      saveManagedChannelPendingIntent({
        channelId: intent.channelId,
        action: intent.action,
        targetStatus: intent.targetStatus,
        intentKey: intent.intentKey,
      });
    }
    return intent;
  };

  const toggle = (channel: ManagedChannel) => {
    if (!desktop || busy) return;
    if (applyLocked && pending?.channelId !== channel.id) return;
    const targetStatus =
      channel.status === CHANNEL_STATUS_ENABLED
        ? CHANNEL_STATUS_MANUALLY_DISABLED
        : CHANNEL_STATUS_ENABLED;
    void executeApply(ensureIntent(channel.id, "status", targetStatus));
  };

  const currentCreateFields = (): ManagedChannelCreateFields => ({
    name: formName.trim(),
    type: Number.parseInt(formType, 10),
    group: formGroup.trim(),
    models: formModels
      .split(",")
      .map((model) => model.trim())
      .filter(Boolean),
    baseUrl: formBaseUrl.trim(),
    status: Number(formStatus),
  });

  const ensureCreateIntent = (
    fields: ManagedChannelCreateFields,
  ): PendingIntent => {
    if (
      pending?.action === "create" &&
      pending.fields &&
      JSON.stringify(pending.fields) === JSON.stringify(fields)
    ) {
      return pending;
    }
    const intent: PendingIntent = {
      channelId: null,
      action: "create",
      targetStatus: null,
      fields,
      intentKey: createManagedChannelIntentKey(),
      operationId: null,
    };
    setPending(intent);
    saveManagedChannelPendingIntent({
      channelId: null,
      action: "create",
      targetStatus: null,
      fields,
      intentKey: intent.intentKey,
    });
    return intent;
  };

  const submitCreate = () => {
    if (!desktop || busy) return;
    const fields = currentCreateFields();
    const samePending =
      pending?.action === "create" &&
      pending.fields &&
      JSON.stringify(pending.fields) === JSON.stringify(fields);
    if (applyLocked && !samePending) return;
    void executeApply(ensureCreateIntent(fields), formKey);
  };

  const currentUpdateFields = (): ManagedChannelUpdateFields | null => {
    if (editingId === null) return null;
    return {
      channelId: editingId,
      name: editName.trim(),
      type: Number.parseInt(editType, 10),
      group: editGroup.trim(),
      models: editModels
        .split(",")
        .map((model) => model.trim())
        .filter(Boolean),
      baseUrl: editBaseUrl.trim(),
    };
  };

  const hasCompleteUpdateFields = (
    fields: ManagedChannelUpdateFields | null,
  ): fields is ManagedChannelUpdateFields =>
    fields !== null &&
    fields.name.length > 0 &&
    fields.group.length > 0 &&
    Number.isInteger(fields.type) &&
    fields.type > 0 &&
    fields.models.length > 0;

  const submitCredential = async () => {
    if (editingId === null || busy || credentialBusy) return;
    setCredentialBusy(true);
    setCredentialActionError(null);
    try {
      const next = credential?.binding
        ? await rebindManagedChannelCredential(editingId, tokenInput)
        : await registerManagedChannelCredential(editingId, tokenInput);
      credentialRequest.current += 1;
      setCredential(next);
      setCredentialLoaded(true);
      setTokenInput("");
      setArmedCredentialRevoke(false);
    } catch (failure) {
      setCredentialActionError(credentialFailureKey(failure));
    } finally {
      setCredentialBusy(false);
    }
  };

  const revokeCredential = async () => {
    if (editingId === null || busy || credentialBusy) return;
    if (!armedCredentialRevoke) {
      setArmedCredentialRevoke(true);
      return;
    }
    setCredentialBusy(true);
    setCredentialActionError(null);
    try {
      const next = await revokeManagedChannelCredential(editingId);
      credentialRequest.current += 1;
      setCredential(next);
      setCredentialLoaded(true);
      setTokenInput("");
      setArmedCredentialRevoke(false);
    } catch (failure) {
      setCredentialActionError(credentialFailureKey(failure));
    } finally {
      setCredentialBusy(false);
    }
  };

  const beginEdit = (channel: ManagedChannel) => {
    if (!desktop || busy) return;
    resetCredential();
    void loadCredential(channel.id);
    setEditingId(channel.id);
    setEditName(channel.name);
    setEditType(String(channel.type));
    setEditGroup(channel.group);
    setEditModels(
      channel.models
        .split(",")
        .map((model) => model.trim())
        .filter(Boolean)
        .join(", "),
    );
    setEditBaseUrl(channel.baseUrl);
  };

  const cancelEdit = () => {
    if (busy) return;
    resetCredential();
    setEditingId(null);
  };

  const ensureUpdateIntent = (
    fields: ManagedChannelUpdateFields,
  ): PendingIntent => {
    if (
      pending?.action === "update" &&
      pending.fields &&
      JSON.stringify(pending.fields) === JSON.stringify(fields)
    ) {
      return pending;
    }
    const intent: PendingIntent = {
      channelId: fields.channelId,
      action: "update",
      targetStatus: null,
      fields,
      intentKey: createManagedChannelIntentKey(),
      operationId: null,
    };
    setPending(intent);
    saveManagedChannelPendingIntent({
      channelId: fields.channelId,
      action: "update",
      targetStatus: null,
      fields,
      intentKey: intent.intentKey,
    });
    return intent;
  };

  const submitUpdate = () => {
    if (!desktop || busy) return;
    const fields = currentUpdateFields();
    if (!hasCompleteUpdateFields(fields)) return;
    const samePending =
      pending?.action === "update" &&
      pending.fields &&
      JSON.stringify(pending.fields) === JSON.stringify(fields);
    if (applyLocked && !samePending) return;
    void executeApply(ensureUpdateIntent(fields));
  };

  const confirmDelete = (channel: ManagedChannel) => {
    if (!desktop || busy) return;
    if (applyLocked && pending?.action !== "delete") return;
    setArmedDeleteId(null);
    void executeApply(ensureIntent(channel.id, "delete", null));
  };

  const liveMessage = loading
    ? t("common.loading")
    : notice === "delete"
      ? t("workbench.managedChannelDeleted")
      : notice === "create"
        ? t("workbench.managedChannelCreated")
        : notice === "status" || notice === "update"
          ? t("workbench.managedChannelUpdated")
          : "";

  const createFields = currentCreateFields();
  const sameCreatePending =
    pending?.action === "create" &&
    pending.fields &&
    JSON.stringify(pending.fields) === JSON.stringify(createFields);
  const createDisabled =
    busy ||
    (applyLocked && !sameCreatePending) ||
    !createFields.name ||
    createFields.models.length === 0 ||
    !Number.isInteger(createFields.type) ||
    createFields.type <= 0 ||
    (!formKey && !sameCreatePending);
  const editFields = currentUpdateFields();
  const sameUpdatePending =
    editFields !== null &&
    pending?.action === "update" &&
    pending.fields !== undefined &&
    JSON.stringify(pending.fields) === JSON.stringify(editFields);
  const editSaveDisabled =
    busy ||
    !hasCompleteUpdateFields(editFields) ||
    (applyLocked && !sameUpdatePending);
  const trialChannel =
    trialId === null
      ? null
      : (channels.find((channel) => channel.id === trialId) ?? null);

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
      ) : (
        <>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              submitCreate();
            }}
          >
            <label htmlFor={`${fieldId}-name`}>
              {t("workbench.managedChannelFieldName")}
            </label>
            <input
              id={`${fieldId}-name`}
              value={formName}
              disabled={busy}
              onChange={(event) => setFormName(event.target.value)}
            />
            <label htmlFor={`${fieldId}-type`}>
              {t("workbench.managedChannelFieldType")}
            </label>
            <input
              id={`${fieldId}-type`}
              type="number"
              min="1"
              value={formType}
              disabled={busy}
              onChange={(event) => setFormType(event.target.value)}
            />
            <label htmlFor={`${fieldId}-group`}>
              {t("workbench.managedChannelFieldGroup")}
            </label>
            <input
              id={`${fieldId}-group`}
              value={formGroup}
              disabled={busy}
              onChange={(event) => setFormGroup(event.target.value)}
            />
            <label htmlFor={`${fieldId}-models`}>
              {t("workbench.managedChannelFieldModels")}
            </label>
            <input
              id={`${fieldId}-models`}
              value={formModels}
              disabled={busy}
              onChange={(event) => setFormModels(event.target.value)}
            />
            <label htmlFor={`${fieldId}-base-url`}>
              {t("workbench.managedChannelFieldBaseUrl")}
            </label>
            <input
              id={`${fieldId}-base-url`}
              value={formBaseUrl}
              disabled={busy}
              onChange={(event) => setFormBaseUrl(event.target.value)}
            />
            <label htmlFor={`${fieldId}-key`}>
              {t("workbench.managedChannelFieldKey")}
            </label>
            <input
              id={`${fieldId}-key`}
              type="password"
              autoComplete="off"
              value={formKey}
              disabled={busy}
              onChange={(event) => setFormKey(event.target.value)}
            />
            <label htmlFor={`${fieldId}-status`}>
              {t("workbench.managedChannelFieldStatus")}
            </label>
            <select
              id={`${fieldId}-status`}
              value={formStatus}
              disabled={busy}
              onChange={(event) => setFormStatus(event.target.value)}
            >
              <option value="1">
                {t("workbench.managedChannelStatusEnabled")}
              </option>
              <option value="2">
                {t("workbench.managedChannelStatusDisabled")}
              </option>
            </select>
            <button
              type="submit"
              className="wb-action"
              disabled={createDisabled}
            >
              {t("workbench.managedChannelCreateSubmit")}
            </button>
          </form>
          {editingId !== null && (
            <form
              className="wb-managed-channel-edit"
              onSubmit={(event) => {
                event.preventDefault();
                submitUpdate();
              }}
            >
              <h4>{t("workbench.managedChannelEditTitle")}</h4>
              <label htmlFor={`${fieldId}-edit-name`}>
                {t("workbench.managedChannelFieldName")}
              </label>
              <input
                id={`${fieldId}-edit-name`}
                value={editName}
                disabled={busy}
                onChange={(event) => setEditName(event.target.value)}
              />
              <label htmlFor={`${fieldId}-edit-type`}>
                {t("workbench.managedChannelFieldType")}
              </label>
              <input
                id={`${fieldId}-edit-type`}
                type="number"
                min="1"
                value={editType}
                disabled={busy}
                onChange={(event) => setEditType(event.target.value)}
              />
              <label htmlFor={`${fieldId}-edit-group`}>
                {t("workbench.managedChannelFieldGroup")}
              </label>
              <input
                id={`${fieldId}-edit-group`}
                value={editGroup}
                disabled={busy}
                onChange={(event) => setEditGroup(event.target.value)}
              />
              <label htmlFor={`${fieldId}-edit-models`}>
                {t("workbench.managedChannelFieldModels")}
              </label>
              <input
                id={`${fieldId}-edit-models`}
                value={editModels}
                disabled={busy}
                onChange={(event) => setEditModels(event.target.value)}
              />
              <label htmlFor={`${fieldId}-edit-base-url`}>
                {t("workbench.managedChannelFieldBaseUrl")}
              </label>
              <input
                id={`${fieldId}-edit-base-url`}
                value={editBaseUrl}
                disabled={busy}
                onChange={(event) => setEditBaseUrl(event.target.value)}
              />
              <p>{t("workbench.managedChannelEditKeepsKey")}</p>
              <p
                role={
                  credentialActionError || credentialError ? "alert" : "status"
                }
              >
                <strong>{t("workbench.managedCredentialTitle")}</strong>{" "}
                {credentialActionError
                  ? t(credentialActionError)
                  : credentialError
                    ? t("workbench.managedCredentialLoadError")
                    : !credentialLoaded
                      ? t("workbench.managedCredentialLoading")
                      : credential?.binding
                        ? t("workbench.managedCredentialBound", {
                            ref: credential.binding.credentialRef,
                            verified: credential.binding.lastVerifiedAt,
                          })
                        : t("workbench.managedCredentialUnbound")}
              </p>
              {credential?.pendingCleanup ? (
                <p role="status">
                  {t("workbench.managedCredentialPendingCleanup")}
                </p>
              ) : null}
              <label htmlFor={`${fieldId}-credential-token`}>
                {t("workbench.managedCredentialTokenLabel")}
              </label>
              <input
                id={`${fieldId}-credential-token`}
                type="password"
                autoComplete="off"
                value={tokenInput}
                disabled={busy || credentialBusy}
                onChange={(event) => setTokenInput(event.target.value)}
              />
              <button
                type="button"
                className="wb-action"
                disabled={busy || credentialBusy || tokenInput.length === 0}
                onClick={() => void submitCredential()}
              >
                {credential?.binding
                  ? t("workbench.managedCredentialRebind")
                  : t("workbench.managedCredentialRegister")}
              </button>
              {credential?.binding ? (
                armedCredentialRevoke ? (
                  <>
                    <button
                      type="button"
                      className="wb-action"
                      disabled={busy || credentialBusy}
                      onClick={() => void revokeCredential()}
                    >
                      {t("workbench.managedCredentialRevokeConfirm")}
                    </button>
                    <button
                      type="button"
                      className="wb-action"
                      disabled={busy || credentialBusy}
                      onClick={() => setArmedCredentialRevoke(false)}
                    >
                      {t("workbench.managedCredentialRevokeCancel")}
                    </button>
                  </>
                ) : (
                  <button
                    type="button"
                    className="wb-action"
                    disabled={busy || credentialBusy}
                    onClick={() => setArmedCredentialRevoke(true)}
                  >
                    {t("workbench.managedCredentialRevoke")}
                  </button>
                )
              ) : null}
              <button
                type="submit"
                className="wb-action"
                disabled={editSaveDisabled}
              >
                {t("workbench.managedChannelEditSave")}
              </button>
              <button
                type="button"
                className="wb-action"
                disabled={busy}
                onClick={cancelEdit}
              >
                {t("workbench.managedChannelEditCancel")}
              </button>
            </form>
          )}
          {channels.length === 0 ? (
            <p>{t("workbench.managedChannelsEmpty")}</p>
          ) : (
            <ul>
              {channels.map((channel) => {
                const manageable =
                  channel.status === CHANNEL_STATUS_ENABLED ||
                  channel.status === CHANNEL_STATUS_MANUALLY_DISABLED;
                const probe = probeResults[channel.id];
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
                    <span>
                      {t(
                        channel.keyConfigured
                          ? "workbench.managedChannelKeyConfigured"
                          : "workbench.managedChannelKeyMissing",
                      )}
                    </span>{" "}
                    <span>
                      {channel.usageAvailable
                        ? t("workbench.managedChannelUsage", {
                            requests: channel.usage.requests,
                            quota: channel.usage.quota,
                            tokens: channel.usage.tokens,
                          })
                        : t("workbench.managedChannelUsageUnknown")}
                    </span>{" "}
                    <span>
                      {channel.testedAt > 0
                        ? t("workbench.managedChannelLastProbe", {
                            time: new Date(
                              channel.testedAt * 1000,
                            ).toLocaleString(),
                            latency: channel.responseTimeMs,
                          })
                        : t("workbench.managedChannelNeverProbed")}
                    </span>{" "}
                    {armedDeleteId === channel.id ? (
                      <>
                        <button
                          type="button"
                          className="wb-action"
                          disabled={busy}
                          onClick={() => confirmDelete(channel)}
                        >
                          {t("workbench.managedChannelDeleteConfirm")}
                        </button>
                        <button
                          type="button"
                          className="wb-action"
                          disabled={busy}
                          onClick={() => setArmedDeleteId(null)}
                        >
                          {t("workbench.managedChannelDeleteCancel")}
                        </button>
                      </>
                    ) : (
                      <>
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
                        <button
                          type="button"
                          className="wb-action"
                          disabled={probeBusy !== null || busy}
                          onClick={() => void runProbe(channel)}
                        >
                          {probeBusy === channel.id
                            ? t("workbench.managedChannelProbing")
                            : t("workbench.managedChannelProbe")}
                        </button>
                        <button
                          type="button"
                          className="wb-action"
                          disabled={busy}
                          onClick={() => setTrialId(channel.id)}
                        >
                          {t("workbench.managedChannelTrial")}
                        </button>
                        <button
                          type="button"
                          className="wb-action"
                          disabled={toggleDisabled}
                          onClick={() => beginEdit(channel)}
                        >
                          {t("workbench.managedChannelEdit")}
                        </button>
                        <button
                          type="button"
                          className="wb-action"
                          disabled={toggleDisabled}
                          onClick={() => setArmedDeleteId(channel.id)}
                        >
                          {t("workbench.managedChannelDelete")}
                        </button>
                      </>
                    )}
                    {probe && (
                      <span role="status">
                        {probe === "error"
                          ? t("workbench.managedChannelProbeError")
                          : probe.success
                            ? t("workbench.managedChannelProbePassed", {
                                time: probe.timeMs,
                              })
                            : t("workbench.managedChannelProbeFailed", {
                                code: probe.errorCode ?? t("workbench.unknown"),
                              })}
                      </span>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
          {trialChannel && (
            <ManagedChannelTrial
              channel={trialChannel}
              onClose={() => setTrialId(null)}
            />
          )}
        </>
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
