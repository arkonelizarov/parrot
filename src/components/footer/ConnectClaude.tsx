import React from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { notify } from "@/stores/noticeStore";
import { Button } from "@/components/ui/Button";

/**
 * What is left to do once Claude access is on, because Claude doesn't know about Parrot
 * yet. Stays until the person has seen how, or turns the access off.
 */
export const ConnectClaude: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, refreshSettings } = useSettings();

  if (!getSetting("claude_access") || !getSetting("claude_to_connect"))
    return null;

  const showHow = async () => {
    const result = await commands.showHowToConnectClaude();
    if (result.status === "error")
      notify({ title: t("app.helpFailed"), detail: result.error });
    await refreshSettings();
  };

  return (
    <div
      role="status"
      className="flex shrink-0 items-center gap-3 border-t border-line px-[22px] py-[10px]"
    >
      <div className="min-w-0 flex-1">
        <p className="text-sm font-medium text-text">
          {t("app.connectClaude")}
        </p>
        <p className="text-xs text-ink-2">{t("app.claudeAccessNote")}</p>
      </div>
      <Button size="sm" onClick={() => void showHow()}>
        {t("app.showHow")}
      </Button>
    </div>
  );
};
