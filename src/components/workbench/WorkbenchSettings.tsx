import { ArrowRight, CircleMinus } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { WorkbenchSnapshot } from "@/lib/api/workbench";
import { ManagedBackendSettings } from "./ManagedBackendSettings";
import { WelfareCheckinPane } from "./WelfareCheckinPane";

const settingsSectionIds = [
  "general",
  "tools",
  "backends",
  "welfare",
  "network",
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
}: {
  desktop: boolean;
  snapshot: WorkbenchSnapshot | null;
  openEditor: (kind: "tools" | "preferences") => void;
  onNavigateToAgent: () => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="wb-settings">
      {settingsSectionIds.map((id) => {
        if (id === "welfare") {
          return <WelfareCheckinPane key={id} desktop={desktop} />;
        }
        if (id === "backends") {
          return (
            <ManagedBackendSettings
              key={id}
              onNavigateToAgent={onNavigateToAgent}
            />
          );
        }
        const editor =
          id === "general" ? "preferences" : id === "tools" ? "tools" : null;
        const unavailable = [
          "backends",
          "network",
          "external",
          "migration",
          "updates",
        ].includes(id);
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
                  {(
                    [
                      ["gateway", snapshot?.gateway],
                      ["networkProxy", snapshot?.network],
                    ] as const
                  ).map(([label, service]) => (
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
                  ))}
                </dl>
              </>
            ) : (
              <>
                <p>{t("workbench.settingsGroups.about.intro")}</p>
                <p>{t("workbench.settingsGroups.about.sources")}</p>
              </>
            )}
          </section>
        );
      })}
    </div>
  );
}
