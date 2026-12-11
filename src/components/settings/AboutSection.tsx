import { useEffect, useState } from "react";
import { ExternalLink, Info, Loader2 } from "lucide-react";
import { getVersion } from "@tauri-apps/api/app";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useUpdate } from "@/contexts/UpdateContext";
import { providersApi, settingsApi } from "@/lib/api";
import { startOnboardingTour } from "@/lib/onboardingTour";
import { toast } from "@/lib/toast";
import { extractErrorMessage } from "@/utils/errorUtils";
import { Switch } from "@/components/ui/switch";
import clashoLogo from "@/assets/icons/clasho-mark.svg";
import { SettingsRow } from "./SettingsLayout";

interface AboutSectionProps {
  isPortable: boolean;
  autoUpdateEnabled?: boolean;
  onAutoSave?: (updates: { autoUpdateEnabled: boolean }) => Promise<boolean>;
}

let appVersionCache: string | null = null;

export function AboutSection({
  isPortable,
  autoUpdateEnabled = false,
  onAutoSave,
}: AboutSectionProps) {
  const { t } = useTranslation();
  const [version, setVersion] = useState(appVersionCache);
  const [installing, setInstalling] = useState(false);
  const updates = useUpdate();

  useEffect(() => {
    let active = true;
    void getVersion().then(
      (value) => {
        appVersionCache = value;
        if (active) setVersion(value);
      },
      (error) => console.error("Failed to read app version", error),
    );
    return () => {
      active = false;
    };
  }, []);

  async function checkOrInstall() {
    if (!updates.hasUpdate) {
      try {
        if (!(await updates.checkUpdate()))
          toast.success(t("settings.upToDate"));
      } catch (error) {
        toast.error(t("settings.checkUpdateFailed"), {
          description: extractErrorMessage(error),
        });
      }
      return;
    }
    setInstalling(true);
    try {
      updates.resetDismiss();
      if (!(await settingsApi.installUpdateAndRestart()))
        toast.success(t("settings.upToDate"));
    } catch (error) {
      toast.error(t("settings.updateFailed"), {
        description: extractErrorMessage(error),
      });
    } finally {
      setInstalling(false);
    }
  }

  async function setAutoUpdate(enabled: boolean) {
    if (!(await onAutoSave?.({ autoUpdateEnabled: enabled }))) return;
    await updates.refreshAutoUpdate();
    providersApi.updateTrayMenu().catch(console.error);
    if (enabled) void updates.startAutoDownload();
  }

  return (
    <div className="divide-y divide-border overflow-hidden rounded-panel border border-border bg-surface">
      <div className="flex flex-wrap items-center gap-4 px-5 py-4">
        <img
          src={clashoLogo}
          alt=""
          draggable={false}
          className="h-10 w-10 shrink-0"
        />
        <div className="min-w-0 flex-1">
          <div className="text-title text-fg-1">{t("app.title")}</div>
          <div className="text-body text-fg-2">
            {t("app.description", { defaultValue: "Desktop workstation" })}
          </div>
          <div className="flex flex-wrap items-center gap-2 text-caption text-fg-2">
            <span className="tabular-nums">
              {t("common.version")}{" "}
              {version ? `v${version}` : t("common.unknown")}
            </span>
            {isPortable && (
              <Badge
                variant="secondary"
                className="gap-1 px-1.5 py-0 text-badge"
              >
                <Info className="h-3 w-3" />
                {t("settings.portableMode")}
              </Badge>
            )}
          </div>
          <p className="mt-2 max-w-3xl text-caption text-fg-2">
            Windows x64 managed-backend builds may include NewAPI, licensed
            under AGPL-3.0. Frontend design and development by New API
            contributors. The matching source archive, managed patch, LICENSE,
            NOTICE, and third-party notices are included in the installer inside
            <code>newapi/newapi-source.tar.gz</code>. Visit{" "}
            <button
              type="button"
              className="underline"
              onClick={() =>
                void settingsApi.openExternal(
                  "https://github.com/QuantumNous/new-api",
                )
              }
            >
              New API
            </button>
            .
          </p>
        </div>
        {updates.updateChannelConfigured && !isPortable && (
          <Button
            type="button"
            onClick={() => void checkOrInstall()}
            disabled={installing || updates.isChecking}
          >
            {(installing || updates.isChecking) && (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            )}
            {installing
              ? t("settings.updating")
              : updates.isChecking
                ? t("settings.checking")
                : updates.hasUpdate
                  ? t("settings.updateTo", {
                      version: updates.updateInfo?.availableVersion,
                    })
                  : t("settings.checkForUpdates")}
          </Button>
        )}
      </div>
      {updates.updateChannelConfigured === false && (
        <p className="px-5 py-4 text-body text-fg-2">
          {t("autoUpdate.channelUnavailable")}
        </p>
      )}
      {updates.updateInfo?.notes && (
        <p className="px-5 py-4 text-body text-fg-2">
          {updates.updateInfo.notes}
        </p>
      )}
      {updates.updateChannelConfigured && onAutoSave && (
        <SettingsRow
          className="px-5 py-4"
          label={t("autoUpdate.toggle")}
          description={
            updates.autoUpdateSupported
              ? undefined
              : t("autoUpdate.unsupported")
          }
          control={
            <Switch
              checked={autoUpdateEnabled && updates.autoUpdateSupported}
              disabled={!updates.autoUpdateSupported}
              onCheckedChange={(value) => void setAutoUpdate(value)}
              aria-label={t("autoUpdate.toggle")}
            />
          }
        />
      )}
      <div className="flex flex-wrap gap-2 px-5 py-4">
        <Button
          type="button"
          variant="neutral"
          size="compact"
          onClick={startOnboardingTour}
        >
          {t("tutorial.open")}
        </Button>
        <Button
          type="button"
          variant="neutral"
          size="compact"
          onClick={() =>
            void settingsApi.openExternal(
              "https://github.com/farion1231/cc-switch",
            )
          }
        >
          <ExternalLink className="h-3.5 w-3.5" />
          {t("settings.upstreamProject")}
        </Button>
      </div>
    </div>
  );
}
