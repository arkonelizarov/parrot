import React from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { useUpdateStatus } from "@/hooks/useUpdateStatus";

/**
 * Offers a newer Parrot for one click. With Auto-update on there is nothing to
 * click, unless Parrot isn't allowed to replace itself.
 */
export const UpdateButton: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting } = useSettings();
  const status = useUpdateStatus();
  const auto = getSetting("auto_update") ?? false;

  if (!status?.version || (auto && status.stage !== "by_hand")) return null;
  if (status.stage === "installing")
    return <span>{t("app.update.installing")}</span>;
  return (
    <button
      type="button"
      onClick={() => void commands.installUpdate()}
      className="cursor-pointer whitespace-nowrap rounded-sm font-medium text-logo-primary hover:underline focus:outline-none focus-visible:ring-1 focus-visible:ring-logo-primary"
    >
      {t("app.update.install")}
    </button>
  );
};
