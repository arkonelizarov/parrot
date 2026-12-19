import React, { useRef } from "react";
import { useTranslation } from "react-i18next";
import { CapturedKeys, Keycaps } from "@/components/shared/Keycaps";
import { useOsType } from "@/hooks/useOsType";
import { usePressAway } from "@/hooks/usePressAway";
import { useSettings } from "@/hooks/useSettings";
import { useShortcutCapture } from "@/hooks/useShortcutCapture";

interface ShortcutProps {
  /** The binding in the settings, e.g. "transcribe". */
  id: string;
  title: string;
  detail: string;
  /** Off until something else is set up: shown, but greyed out. */
  off?: boolean;
  /** Opens the prompt the AI gets. */
  onEditPrompt?: () => void;
  /** Off until the user picks keys for it, and can be turned off again. */
  optional?: boolean;
}

/** One way to dictate and its shortcut. Press the keys to change them. */
export const Shortcut: React.FC<ShortcutProps> = ({
  id,
  title,
  detail,
  off = false,
  onEditPrompt,
  optional = false,
}) => {
  const { t } = useTranslation();
  const osType = useOsType();
  const { getSetting, updateBinding } = useSettings();
  const ref = useRef<HTMLDivElement>(null);
  const { capturing, partial, start, cancel } = useShortcutCapture(id, osType, {
    escapeCancels: true,
    deleteClears: optional,
  });
  usePressAway(capturing, ref, cancel);

  const binding = getSetting("bindings")?.[id]?.current_binding ?? "";
  const unset = optional && binding.trim() === "";
  // More room to click than the text takes.
  const link =
    "-my-[4px] inline-flex min-h-[24px] cursor-pointer items-center rounded-[3px] text-logo-primary hover:underline focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary";

  return (
    <div
      className={`flex min-h-[58px] items-center justify-between gap-4 px-[14px] py-[9px] ${off ? "opacity-45" : ""}`}
    >
      <div className="min-w-0" role="status">
        <h2 className="text-sm font-medium">
          {capturing ? t("app.shortcut.pressKeys") : title}
        </h2>
        <p className="mt-[1px] text-xs leading-[1.4] text-ink-2">
          {capturing
            ? t(
                optional
                  ? "app.shortcut.escapeOrDelete"
                  : "app.shortcut.escape",
              )
            : detail}
          {optional && !unset && !capturing && (
            <>
              {" "}
              <button
                type="button"
                onClick={() => void updateBinding(id, "")}
                aria-label={`${t("app.shortcut.turnOff")}: ${title}`}
                className={link}
              >
                {t("app.shortcut.turnOff")}
              </button>
            </>
          )}
          {onEditPrompt && !off && !capturing && (
            <>
              {" "}
              <button
                type="button"
                onClick={onEditPrompt}
                aria-label={`${t("app.prompt.edit")}: ${title}`}
                className={link}
              >
                {t("app.prompt.edit")}
              </button>
            </>
          )}
        </p>
      </div>
      <div ref={ref} className="flex h-[34px] shrink-0 items-center">
        {capturing ? (
          <CapturedKeys partial={partial} osType={osType} />
        ) : unset ? (
          <button
            type="button"
            onClick={start}
            aria-label={`${t("app.shortcut.set")}: ${title}`}
            className={`text-sm ${link}`}
          >
            {t("app.shortcut.set")}
          </button>
        ) : (
          <button
            type="button"
            onClick={start}
            disabled={off}
            aria-label={`${t("app.shortcut.change")}: ${title}`}
            title={t("app.shortcut.change")}
            className="group/keycaps cursor-pointer rounded-[7px] focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary focus-visible:ring-offset-4 focus-visible:ring-offset-background disabled:cursor-default"
          >
            <Keycaps binding={binding} osType={osType} lift={!off} />
          </button>
        )}
      </div>
    </div>
  );
};
