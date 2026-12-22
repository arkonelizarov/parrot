import React from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { useUpdateStatus } from "@/hooks/useUpdateStatus";

/**
 * Offers a newer Parrot for one click, where Auto-update is on but macOS doesn't
 * let Parrot replace itself.
 */
export const UpdateButton: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting } = useSettings();
  const status = useUpdateStatus();
  const auto = getSetting("auto_update") ?? false;

  if (!auto || !status?.version || status.stage !== "by_hand") return null;
  return (
    <button
      type="button"
      onClick={() => void commands.installUpdate()}
      className="-my-[4px] inline-flex min-h-[24px] cursor-pointer items-center whitespace-nowrap rounded-sm font-medium text-logo-primary hover:underline focus:outline-none focus-visible:ring-1 focus-visible:ring-logo-primary"
    >
      {t("app.update.install")}
    </button>
  );
};
