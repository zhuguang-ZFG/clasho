import { useTranslation } from "react-i18next";

interface ExternalModelListProps {
  models: string[];
}

/**
 * Model IDs returned by an authorized model key. An authorized key with no
 * returned models is shown as unconfirmed rather than as an empty success.
 */
export function ExternalModelList({ models }: ExternalModelListProps) {
  const { t } = useTranslation();
  return (
    <div>
      <p>{t("workbench.externalNewApiAuthorizedModels")}</p>
      {models.length ? (
        <ul>
          {models.map((model) => (
            <li key={model}>{model}</li>
          ))}
        </ul>
      ) : (
        <p>{t("workbench.externalNewApiUnknown")}</p>
      )}
    </div>
  );
}
