import { useRef, useState } from "react";
import { ArrowRight, CircleMinus, Download } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  exportWorkbenchDiagnostics,
  type WorkbenchSnapshot,
} from "@/lib/api/workbench";
import { ManagedBackendSettings } from "./ManagedBackendSettings";
import { ManagedRequestLookup } from "./ManagedRequestLookup";

const settingsSectionIds = [
  "general",
  "tools",
  "backends",
  "external",
  "migration",
  "updates",
  "diagnostics",
  "about",
] as const;

export function WorkbenchSettings({
  desktop,
  snapshot,
  openEditor,
  onNavigateToAgent,
  onOpenOnboarding,
}: {
  desktop: boolean;
  snapshot: WorkbenchSnapshot | null;
  openEditor: (kind: "tools" | "preferences") => void;
  onNavigateToAgent: () => void;
  onOpenOnboarding: () => void;
}) {
  const { t } = useTranslation();
  const [diagnosticsBusy, setDiagnosticsBusy] = useState(false);
  const diagnosticsBusyRef = useRef(false);
  const [diagnosticsNotice, setDiagnosticsNotice] = useState<
    "exported" | "cancelled" | "failed" | null
  >(null);

  const exportDiagnostics = async () => {
    if (!desktop || diagnosticsBusyRef.current) return;
    diagnosticsBusyRef.current = true;
    setDiagnosticsBusy(true);
    setDiagnosticsNotice(null);
    try {
      const saved = await exportWorkbenchDiagnostics();
      setDiagnosticsNotice(saved ? "exported" : "cancelled");
    } catch {
      setDiagnosticsNotice("failed");
    } finally {
      diagnosticsBusyRef.current = false;
      setDiagnosticsBusy(false);
    }
  };

  return (
    <div className="wb-settings">
      {settingsSectionIds.map((id) => {
        if (id === "backends") {
          return (
            <ManagedBackendSettings
              key={id}
              desktop={desktop}
              onNavigateToAgent={onNavigateToAgent}
            />
          );
        }
        const editor =
          id === "general" ? "preferences" : id === "tools" ? "tools" : null;
        const unavailable = ["external", "updates"].includes(id);
        const titleId = `wb-settings-${id}-title`;
        return (
          <section
            className="wb-card wb-settings-card"
            key={id}
            aria-labelledby={titleId}
            data-settings-section={id}
          >
            <h2 id={titleId}>
              {t(
                id === "tools"
                  ? "workbench.tools"
                  : `workbench.settingsGroups.${id}.title`,
              )}
            </h2>
            {editor ? (
              <>
                <p>{t(`workbench.${editor}Intro`)}</p>
                <button
                  type="button"
                  className="wb-action"
                  aria-disabled={!desktop}
                  aria-describedby={
                    !desktop ? "wb-settings-desktop" : undefined
                  }
                  onClick={() => {
                    if (desktop) openEditor(editor);
                  }}
                >
                  {t(`workbench.${editor}`)} <ArrowRight aria-hidden="true" />
                </button>
              </>
            ) : id === "migration" ? (
              <>
                <p>{t("workbench.settingsGroups.migration.reason")}</p>
                <button
                  type="button"
                  className="wb-action"
                  onClick={onOpenOnboarding}
                >
                  {t("workbench.onboarding.open")}
                </button>
              </>
            ) : unavailable ? (
              <>
                <p className="wb-settings-unavailable">
                  <CircleMinus aria-hidden="true" />{" "}
                  {t("workbench.unavailable")}
                </p>
                <p>{t(`workbench.settingsGroups.${id}.reason`)}</p>
              </>
            ) : id === "diagnostics" ? (
              <>
                <p>{t("workbench.settingsGroups.diagnostics.intro")}</p>
                <dl className="wb-facts">
                  {([["gateway", snapshot?.gateway]] as const).map(
                    ([label, service]) => (
                      <div key={label}>
                        <dt>{t(`workbench.${label}`)}</dt>
                        <dd>
                          {t(
                            service
                              ? `workbench.${service.state}`
                              : "workbench.unknown",
                          )}
                        </dd>
                      </div>
                    ),
                  )}
                </dl>
                <div className="wb-actions">
                  <button
                    type="button"
                    className="wb-action"
                    disabled={!desktop || diagnosticsBusy}
                    aria-describedby={
                      !desktop ? "wb-diagnostics-desktop" : undefined
                    }
                    onClick={() => void exportDiagnostics()}
                  >
                    <Download aria-hidden="true" />{" "}
                    {diagnosticsBusy
                      ? t("workbench.settingsGroups.diagnostics.exporting")
                      : t("workbench.settingsGroups.diagnostics.export")}
                  </button>
                </div>
                {!desktop && (
                  <p id="wb-diagnostics-desktop">
                    {t("workbench.desktopRequired")}
                  </p>
                )}
                {diagnosticsNotice && (
                  <p role={diagnosticsNotice === "failed" ? "alert" : "status"}>
                    {t(
                      `workbench.settingsGroups.diagnostics.${diagnosticsNotice}`,
                    )}
                  </p>
                )}
                <ManagedRequestLookup desktop={desktop} />
              </>
            ) : (
              <>
                <p>{t("workbench.settingsGroups.about.intro")}</p>
                <dl className="wb-facts">
                  <div>
                    <dt>{t("workbench.settingsGroups.about.version")}</dt>
                    <dd>{snapshot?.app?.version ?? t("workbench.unknown")}</dd>
                  </div>
                  <div>
                    <dt>{t("workbench.settingsGroups.about.build")}</dt>
                    <dd>
                      {snapshot?.app
                        ? snapshot.app.buildId?.trim()
                          ? snapshot.app.buildId
                          : t("workbench.settingsGroups.about.notSupplied")
                        : t("workbench.unknown")}
                    </dd>
                  </div>
                  <div>
                    <dt>{t("workbench.settingsGroups.about.channel")}</dt>
                    <dd>{snapshot?.app?.channel ?? t("workbench.unknown")}</dd>
                  </div>
                  <div>
                    <dt>{t("workbench.settingsGroups.about.license")}</dt>
                    <dd>{snapshot?.app?.license ?? t("workbench.unknown")}</dd>
                  </div>
                </dl>
                <p>{t("workbench.settingsGroups.about.sources")}</p>
              </>
            )}
          </section>
        );
      })}
    </div>
  );
}
