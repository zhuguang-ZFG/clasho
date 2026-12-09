import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { CircleMinus, HeartHandshake } from "lucide-react";
import {
  confirmCandidates,
  listSites,
  previewBookmarks,
  removeSite,
  setSchedule,
  WelfareApiError,
  type BookmarkPreview,
  type SiteView,
} from "@/lib/api/welfareCheckin";

interface ScheduleDraft {
  time: string;
  timezone: string;
}

function errorCode(error: unknown): string {
  return error instanceof WelfareApiError ? error.code : "unknown";
}

function browserTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}

function defaultDraft(site: SiteView): ScheduleDraft {
  return {
    time: site.localTime,
    timezone: site.timezone === "UTC" ? browserTimeZone() : site.timezone,
  };
}

export function WelfareCheckinPane({ desktop }: { desktop: boolean }) {
  const { t } = useTranslation();
  const [sites, setSites] = useState<SiteView[]>([]);
  const [drafts, setDrafts] = useState<Record<string, ScheduleDraft>>({});
  const [preview, setPreview] = useState<BookmarkPreview | null>(null);
  const [selected, setSelected] = useState<number[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const refresh = useCallback(async () => {
    if (!desktop) return;
    setBusy("load");
    setError(null);
    try {
      const next = await listSites();
      if (!mounted.current) return;
      setSites(next);
      setDrafts((current) => {
        const updated: Record<string, ScheduleDraft> = {};
        for (const site of next) {
          updated[site.id] = current[site.id] ?? defaultDraft(site);
        }
        return updated;
      });
    } catch (cause) {
      if (mounted.current) setError(errorCode(cause));
    } finally {
      if (mounted.current) setBusy(null);
    }
  }, [desktop]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  async function importBookmarks() {
    setBusy("preview");
    setError(null);
    try {
      const next = await previewBookmarks();
      if (!next) return;
      setPreview(next);
      setSelected(next.candidates.map((_, index) => index));
    } catch (cause) {
      setError(errorCode(cause));
    } finally {
      setBusy(null);
    }
  }

  async function addSelected() {
    if (!preview || selected.length === 0) return;
    setBusy("confirm");
    setError(null);
    try {
      await confirmCandidates(preview.previewId, selected);
      setPreview(null);
      setSelected([]);
      await refresh();
    } catch (cause) {
      setError(errorCode(cause));
      setBusy(null);
    }
  }

  function toggleCandidate(index: number) {
    setSelected((current) =>
      current.includes(index)
        ? current.filter((value) => value !== index)
        : [...current, index].sort((left, right) => left - right),
    );
  }

  async function applySchedule(site: SiteView, enabled: boolean) {
    const draft = drafts[site.id] ?? defaultDraft(site);
    setBusy(`schedule:${site.id}`);
    setError(null);
    try {
      const updated = await setSchedule(
        site.id,
        enabled,
        draft.time,
        draft.timezone,
      );
      setSites((current) =>
        current.map((item) => (item.id === updated.id ? updated : item)),
      );
      setDrafts((current) => ({
        ...current,
        [updated.id]: {
          time: updated.localTime,
          timezone: updated.timezone,
        },
      }));
    } catch (cause) {
      setError(errorCode(cause));
    } finally {
      setBusy(null);
    }
  }

  async function remove(id: string) {
    setBusy(`remove:${id}`);
    setError(null);
    try {
      await removeSite(id);
      await refresh();
    } catch (cause) {
      setError(errorCode(cause));
      setBusy(null);
    }
  }

  return (
    <section
      className="wb-card wb-settings-card"
      aria-labelledby="welfare-settings-title"
      data-settings-section="welfare"
    >
      <h2 id="welfare-settings-title">
        <HeartHandshake aria-hidden="true" />{" "}
        {t("workbench.settingsGroups.welfare.title")}
      </h2>
      <p>{t("workbench.welfare.intro")}</p>
      <p>{t("workbench.welfare.secretHint")}</p>

      {!desktop ? (
        <p className="wb-settings-unavailable">
          <CircleMinus aria-hidden="true" /> {t("workbench.unavailable")}
        </p>
      ) : (
        <>
          <p>{t("workbench.welfare.importHint")}</p>
          <button
            type="button"
            className="wb-action"
            onClick={() => void importBookmarks()}
            disabled={busy !== null}
          >
            {t("workbench.welfare.import")}
          </button>

          {error ? (
            <p role="alert">
              {t(`workbench.welfare.errors.${error}`, {
                defaultValue: error,
              })}
            </p>
          ) : null}

          {preview ? (
            <div aria-labelledby="welfare-preview-title">
              <h3 id="welfare-preview-title">
                {t("workbench.welfare.previewTitle")}
              </h3>
              {preview.candidates.length > 0 ? (
                <ul>
                  {preview.candidates.map((candidate, index) => (
                    <li key={`${candidate.origin}-${index}`}>
                      <label>
                        <input
                          type="checkbox"
                          checked={selected.includes(index)}
                          onChange={() => toggleCandidate(index)}
                          aria-label={`${t("workbench.welfare.candidate")} ${candidate.title}`}
                        />{" "}
                        <strong>{candidate.title}</strong>{" "}
                        <span>{candidate.origin}</span>
                        {candidate.folderPath.length > 0 ? (
                          <>
                            {" — "}
                            {t("workbench.welfare.folder")}:{" "}
                            {candidate.folderPath.join(" / ")}
                          </>
                        ) : null}
                        {" — "}
                        <span className="wb-settings-unavailable">
                          {t("workbench.welfare.unsupported")}
                        </span>
                      </label>
                    </li>
                  ))}
                </ul>
              ) : (
                <p>{t("workbench.welfare.empty")}</p>
              )}
              {preview.duplicateCount > 0 ? (
                <p>
                  {t("workbench.welfare.duplicateCount", {
                    count: preview.duplicateCount,
                  })}
                </p>
              ) : null}
              {preview.rejected.length > 0 ? (
                <>
                  <h4>{t("workbench.welfare.rejected")}</h4>
                  <ul>
                    {preview.rejected.map((item, index) => (
                      <li key={`${item.title}-${index}`}>
                        {item.title} —{" "}
                        {t(`workbench.welfare.rejections.${item.reason}`)}
                      </li>
                    ))}
                  </ul>
                </>
              ) : null}
              <button
                type="button"
                className="wb-action"
                onClick={() => void addSelected()}
                disabled={busy !== null || selected.length === 0}
              >
                {t("workbench.welfare.confirm")}
              </button>{" "}
              <button
                type="button"
                onClick={() => {
                  setPreview(null);
                  setSelected([]);
                }}
                disabled={busy !== null}
              >
                {t("workbench.welfare.cancel")}
              </button>
            </div>
          ) : null}

          <h3>{t("workbench.welfare.sites")}</h3>
          {busy === "load" && sites.length === 0 ? (
            <p>{t("workbench.welfare.loading")}</p>
          ) : sites.length === 0 ? (
            <p>{t("workbench.welfare.empty")}</p>
          ) : (
            <ul aria-label={t("workbench.welfare.sites")}>
              {sites.map((site) => {
                const draft = drafts[site.id] ?? defaultDraft(site);
                const changed =
                  draft.time !== site.localTime ||
                  draft.timezone !== site.timezone;
                return (
                  <li key={site.id}>
                    <h4>{site.title || site.origin}</h4>
                    <p>{site.origin}</p>
                    <p>
                      {t(`workbench.welfare.states.${site.state}`)}
                      {site.reason
                        ? ` — ${t(`workbench.welfare.reasons.${site.reason}`)}`
                        : null}
                    </p>
                    {site.state === "pending_cleanup" ? (
                      <p>{t("workbench.welfare.pendingCleanup")}</p>
                    ) : null}
                    <label>
                      {t("workbench.welfare.time")}{" "}
                      <input
                        type="time"
                        value={draft.time}
                        onChange={(event) =>
                          setDrafts((current) => ({
                            ...current,
                            [site.id]: {
                              ...draft,
                              time: event.target.value,
                            },
                          }))
                        }
                        disabled={busy !== null}
                      />
                    </label>
                    <label>
                      {t("workbench.welfare.timezone")}{" "}
                      <input
                        value={draft.timezone}
                        onChange={(event) =>
                          setDrafts((current) => ({
                            ...current,
                            [site.id]: {
                              ...draft,
                              timezone: event.target.value,
                            },
                          }))
                        }
                        disabled={busy !== null}
                      />
                    </label>
                    {changed ? (
                      <button
                        type="button"
                        onClick={() => void applySchedule(site, site.enabled)}
                        disabled={busy !== null}
                      >
                        {t("common.save")}
                      </button>
                    ) : null}{" "}
                    <button
                      type="button"
                      onClick={() => void applySchedule(site, !site.enabled)}
                      disabled={
                        busy !== null ||
                        (!site.enabled && !site.connectorAvailable)
                      }
                      title={
                        !site.connectorAvailable
                          ? t("workbench.welfare.noConnector")
                          : undefined
                      }
                    >
                      {site.enabled
                        ? t("workbench.welfare.disable")
                        : t("workbench.welfare.enable")}
                    </button>{" "}
                    <button
                      type="button"
                      onClick={() => void remove(site.id)}
                      disabled={busy !== null}
                    >
                      {t("workbench.welfare.remove")}
                    </button>
                    {!site.connectorAvailable ? (
                      <p className="wb-settings-unavailable">
                        <CircleMinus aria-hidden="true" />{" "}
                        {t("workbench.welfare.noConnector")}
                      </p>
                    ) : null}
                  </li>
                );
              })}
            </ul>
          )}
        </>
      )}
    </section>
  );
}
