import { useTranslation } from "react-i18next";
import type { ExternalNewApiChannel } from "@/lib/api/externalNewApi";

interface ExternalChannelListProps {
  channels: ExternalNewApiChannel[];
}

/**
 * Read-only channel facts from an external NewAPI management read. Missing
 * optional metadata stays explicitly unconfirmed instead of showing a default.
 */
export function ExternalChannelList({ channels }: ExternalChannelListProps) {
  const { t } = useTranslation();
  const unknown = t("workbench.externalNewApiUnknown");
  return (
    <ul className="wb-external-channels">
      {channels.map((channel) => (
        <li key={channel.id}>
          <span>{channel.name}</span>{" "}
          <span>
            {channel.status === 1
              ? t("workbench.externalNewApiChannelEnabled")
              : channel.status === 3
                ? t("workbench.externalNewApiChannelAutoDisabled")
                : t("workbench.externalNewApiChannelDisabled")}
          </span>
          <span>{t("workbench.externalNewApiChannelModels")}: </span>
          <span>
            {channel.models?.length ? channel.models.join(", ") : unknown}
          </span>
          <span>{t("workbench.externalNewApiChannelGroup")}: </span>
          <span>{channel.group?.trim() ? channel.group : unknown}</span>
        </li>
      ))}
    </ul>
  );
}
