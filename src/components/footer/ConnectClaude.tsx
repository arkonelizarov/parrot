import React, { useId } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { notify } from "@/stores/noticeStore";

/**
 * What is left to do once Claude access is on, because Claude doesn't know about Parrot
 * yet. Stays until the person has seen how, or turns the access off.
 */
export const ConnectClaude: React.FC = () => {
  const { t } = useTranslation();
  const hint = useId();
  const { getSetting, refreshSettings } = useSettings();

  if (!getSetting("claude_access") || !getSetting("claude_to_connect"))
    return null;

  const showHow = async () => {
    const result = await commands.showHowToConnectClaude();
    if (result.status === "error")
      notify({ title: t("app.helpFailed"), detail: result.error });
    await refreshSettings();
  };

  // The window grows by the height of this, see `CONNECT_STRIP` in utils.rs.
  return (
    <div
      role="status"
      className="mx-[22px] mb-[2px] mt-[12px] flex h-[32px] shrink-0 items-center gap-[8px] rounded-[9px] bg-background-ui/10 pe-[6px] ps-[12px]"
    >
      <p className="min-w-0 flex-1 text-[12px] text-text">
        {t("app.connectClaude")}
      </p>
      {/* Looks as small as in the other apps, but is large enough to hit. */}
      <button
        type="button"
        aria-describedby={hint}
        onClick={() => void showHow()}
        className="group flex h-[24px] cursor-pointer items-center rounded-[6px] focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
      >
        <span className="flex h-[20px] items-center rounded-[5px] bg-background-ui px-[10px] text-[11px] font-medium text-white group-hover:bg-background-ui/80">
          {t("app.showHow")}
        </span>
      </button>
      <span id={hint} hidden>
        {t("app.showHowHint")}
      </span>
    </div>
  );
};
