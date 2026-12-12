import { useCallback, useEffect, useState } from "react";
import { ArrowRight, CircleMinus, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  readExternalNewApiStatus,
  refreshExternalNewApi,
  type ExternalNewApiSnapshot,
} from "@/lib/api/externalNewApi";

interface ChannelsPaneProps {
  desktop: boolean;
  onNavigateSettings: () => void;
}

/**
 * Read-only channels page for an explicitly connected external NewAPI
 * instance. Managed channels, edits, and trial requests stay unavailable until
 * their backend capabilities exist; this pane never writes remote data.
 */
export function ChannelsPane({
  desktop,
  onNavigateSettings,
}: ChannelsPaneProps) {
  const { t } = useTranslation();
  const [configured, setConfigured] = useState<boolean | null>(null);
  const [snapshot, setSnapshot] = useState<ExternalNewApiSnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);

  const load = useCallback(
    async (refresh: boolean) => {
      if (!desktop) return;
      setBusy(true);
      setFailed(false);
      try {
        const status = await readExternalNewApiStatus();
        setConfigured(status.configured);
        if (status.configured) {
          setSnapshot(refresh ? await refreshExternalNewApi() : null);
        } else {
          setSnapshot(null);
        }
      } catch {
        setFailed(true);
        setSnapshot(null);
      } finally {
        setBusy(false);
      }
    },
    [desktop],
  );

  useEffect(() => {
    void load(true);
  }, [load]);

  return (
    <section
      className="wb-card wb-channels"
      aria-labelledby="wb-channels-title"
    >
      <h2 id="wb-channels-title">{t("workbench.channels")}</h2>
      {!desktop ? (
        <p>{t("workbench.desktopRequired")}</p>
      ) : (
        <>
          <p role={failed ? "alert" : "status"}>
            {failed
              ? t("workbench.externalNewApiFailed")
              : busy
                ? t("common.loading")
                : configured
                  ? t("workbench.externalNewApiConnected")
                  : t("workbench.channelsConnectHint")}
          </p>
          {configured === false && (
            <button
              type="button"
              className="wb-action"
              onClick={onNavigateSettings}
            >
              {t("workbench.channelsOpenSettings")}{" "}
              <ArrowRight aria-hidden="true" />
            </button>
          )}
          {configured && (
            <>
              <div className="wb-actions">
                <button
                  type="button"
                  className="wb-action"
                  disabled={busy}
                  onClick={() => void load(true)}
                >
                  <RefreshCw aria-hidden="true" />{" "}
                  {t("workbench.externalNewApiRefresh")}
                </button>
              </div>
              {snapshot && (
                <div aria-live="polite">
                  <p>
                    {t("workbench.externalNewApiManagementCapability", {
                      state: snapshot.management
                        ? t("workbench.externalNewApiAvailable")
                        : t("workbench.unavailable"),
                    })}
                  </p>
                  <p>
                    {t("workbench.externalNewApiModelCapability", {
                      state: snapshot.model
                        ? t("workbench.externalNewApiAvailable")
                        : t("workbench.unavailable"),
                    })}
                  </p>
                  {snapshot.management ? (
                    <>
                      <p>
                        {t("workbench.externalNewApiUsage", {
                          quota: snapshot.quota ?? "0",
                          rpm: snapshot.requestsPerMinute ?? "0",
                          tpm: snapshot.tokensPerMinute ?? "0",
                        })}
                      </p>
                      <p>
                        {t("workbench.externalNewApiChannelCount", {
                          count: snapshot.totalChannels,
                        })}
                      </p>
                      <ul>
                        {snapshot.channels.map((channel) => (
                          <li key={channel.id}>
                            <span>{channel.name}</span>{" "}
                            <span>
                              {channel.status === 1
                                ? t("workbench.externalNewApiChannelEnabled")
                                : t("workbench.externalNewApiChannelDisabled")}
                            </span>
                          </li>
                        ))}
                      </ul>
                    </>
                  ) : (
                    <p>
                      <CircleMinus aria-hidden="true" />{" "}
                      {t("workbench.channelsManagementUnavailable")}
                    </p>
                  )}
                </div>
              )}
              <p>{t("workbench.channelsReadOnly")}</p>
            </>
          )}
        </>
      )}
    </section>
  );
}
