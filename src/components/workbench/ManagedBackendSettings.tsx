import { ArrowRight, CircleMinus, Database } from "lucide-react";
import { useTranslation } from "react-i18next";

/** Informational settings panel. It deliberately has no start/connect controls. */
export function ManagedBackendSettings({
  onNavigateToAgent,
}: {
  onNavigateToAgent: () => void;
}) {
  const { t } = useTranslation();

  return (
    <section
      className="wb-card wb-settings-card"
      aria-labelledby="managed-backend-settings-title"
      data-settings-section="backends"
    >
      <h2 id="managed-backend-settings-title">
        <Database aria-hidden="true" />{" "}
        {t("workbench.settingsGroups.backends.title")}
      </h2>
      <div className="wb-facts">
        <div aria-labelledby="managed-newapi-title">
          <h3 id="managed-newapi-title">{t("workbench.gateway")}</h3>
          <p className="wb-settings-unavailable">
            <CircleMinus aria-hidden="true" /> {t("workbench.unavailable")}
          </p>
          <p>{t("workbench.managedBackendSupervisorMissing")}</p>
        </div>
        <div aria-labelledby="external-newapi-title">
          <h3 id="external-newapi-title">
            {t("workbench.settingsGroups.external.title")}
          </h3>
          <p className="wb-settings-unavailable">
            <CircleMinus aria-hidden="true" /> {t("workbench.unavailable")}
          </p>
          <p>{t("workbench.managedBackendExternalUnavailable")}</p>
          <p>{t("workbench.settingsGroups.backends.reason")}</p>
        </div>
      </div>
      <button type="button" className="wb-action" onClick={onNavigateToAgent}>
        {t("workbench.agent")} <ArrowRight aria-hidden="true" />
      </button>
    </section>
  );
}
