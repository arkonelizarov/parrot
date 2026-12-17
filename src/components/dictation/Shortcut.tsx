import React, { useRef } from "react";
import { useTranslation } from "react-i18next";
import { CapturedKeys, Keycaps } from "@/components/shared/Keycaps";
import { useOsType } from "@/hooks/useOsType";
import { usePressAway } from "@/hooks/usePressAway";
import { useSettings } from "@/hooks/useSettings";
import { useShortcutCapture } from "@/hooks/useShortcutCapture";

/** How to dictate, with the shortcut in it. Press the keys to change them. */
export const Shortcut: React.FC = () => {
  const { t } = useTranslation();
  const osType = useOsType();
  const { getSetting } = useSettings();
  const ref = useRef<HTMLDivElement>(null);
  const { capturing, partial, start, cancel } = useShortcutCapture(
    "transcribe",
    osType,
    { escapeCancels: true },
  );
  usePressAway(capturing, ref, cancel);

  const binding = getSetting("bindings")?.transcribe?.current_binding ?? "";

  return (
    <div className="flex flex-col items-center gap-[12px] py-[18px] text-center">
      <div ref={ref} className="flex h-[36px] items-center">
        {capturing ? (
          <CapturedKeys partial={partial} osType={osType} />
        ) : (
          <button
            type="button"
            onClick={start}
            aria-label={t("app.shortcut.change")}
            title={t("app.shortcut.change")}
            className="group/keycaps cursor-pointer rounded-[7px] focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary focus-visible:ring-offset-4 focus-visible:ring-offset-background"
          >
            <Keycaps binding={binding} osType={osType} lift />
          </button>
        )}
      </div>
      <div role="status">
        <h1 className="text-lg font-semibold leading-[1.3]">
          {t(capturing ? "app.shortcut.pressKeys" : "app.shortcut.title")}
        </h1>
        <p className="mt-[4px] min-h-[36px] text-balance text-small leading-[1.4] text-ink-2">
          {t(capturing ? "app.shortcut.escape" : "app.shortcut.detail")}
        </p>
      </div>
    </div>
  );
};
