import { useCallback, useEffect, useState } from "react";
import { ArrowRight, CircleMinus, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  externalNewApiFailureKey,
  readExternalNewApiStatus,
  refreshExternalNewApi,
  type ExternalNewApiSnapshot,
} from "@/lib/api/externalNewApi";
import { ExternalChannelList } from "@/components/workbench/ExternalChannelList";
import { ManagedChannelList } from "@/components/workbench/ManagedChannelList";
import { ExternalModelList } from "@/components/workbench/ExternalModelList";

interface ChannelsPaneProps {
  desktop: boolean;
  onNavigateSettings: () => void;
}

/**
 * Channels page: renders the managed channel list (edits go through the
 * managed backend) plus read-only external instance channels and models.
 * External instance data is never written; managed mutations go through the
 * managed backend. Trial requests stay unavailable until that capability
 * exists.
 */
export function ChannelsPane({
  desktop,
  onNavigateSettings,
}: ChannelsPaneProps) {
  const { t } = useTranslation();
  const [configured, setConfigured] = useState<boolean | null>(null);
  const [baseUrl, setBaseUrl] = useState<string | null>(null);
  const [snapshot, setSnapshot] = useState<ExternalNewApiSnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [failureKey, setFailureKey] = useState<string | null>(null);

  const load = useCallback(
    async (refresh: boolean) => {
      if (!desktop) return;
      setBusy(true);
      setFailureKey(null);
      let statusRead = false;
      try {
        const status = await readExternalNewApiStatus();
        statusRead = true;
        setConfigured(status.configured);
        setBaseUrl(status.configured ? status.baseUrl : null);
        if (status.configured) {
          setSnapshot(refresh ? await refreshExternalNewApi() : null);
        } else {
          setSnapshot(null);
        }
      } catch (error) {
        setFailureKey(externalNewApiFailureKey(error));
        if (!statusRead) setBaseUrl(null);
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
          <p role={failureKey ? "alert" : "status"}>
            {failureKey
              ? t(failureKey)
              : busy
                ? t("common.loading")
                : configured
                  ? t("workbench.externalNewApiConnected")
                  : t("workbench.channelsConnectHint")}
          </p>
          {failureKey && (
            <button
              type="button"
              className="wb-action"
              disabled={busy}
              onClick={() => void load(true)}
            >
              {t("common.retry")}
            </button>
          )}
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
          {configured && baseUrl && <p>{baseUrl}</p>}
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
                  {snapshot.model && snapshot.models && (
                    <ExternalModelList models={snapshot.models} />
                  )}
                  <p>
                    {t("workbench.externalNewApiObservedAt", {
                      time: new Date(snapshot.observedAt).toLocaleString(),
                    })}
                  </p>
                  {snapshot.management ? (
                    <>
                      <p>
                        {t("workbench.externalNewApiUsage", {
                          quota:
                            snapshot.quota ??
                            t("workbench.externalNewApiUnknown"),
                          rpm:
                            snapshot.requestsPerMinute ??
                            t("workbench.externalNewApiUnknown"),
                          tpm:
                            snapshot.tokensPerMinute ??
                            t("workbench.externalNewApiUnknown"),
                        })}
                      </p>
                      <p>
                        {t("workbench.externalNewApiChannelCount", {
                          count: snapshot.totalChannels,
                        })}
                      </p>
                      {snapshot.channels.length < snapshot.totalChannels && (
                        <p>
                          {t("workbench.externalNewApiChannelShown", {
                            shown: snapshot.channels.length,
                            count: snapshot.totalChannels,
                          })}
                        </p>
                      )}
                      <ExternalChannelList channels={snapshot.channels} />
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
          <ManagedChannelList desktop={desktop} />
        </>
      )}
    </section>
  );
}
