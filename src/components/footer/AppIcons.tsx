import React, { useEffect, useId, useState } from "react";
import {
  Bot,
  BotOff,
  CircleOff,
  CirclePlay,
  CloudCheck,
  CloudOff,
  Power,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { platform } from "@tauri-apps/plugin-os";
import { commands, type UpdateStage } from "@/bindings";
import { useSettings } from "@/hooks/useSettings";
import { useUpdateStatus } from "@/hooks/useUpdateStatus";

/** What the tip of Auto-update says instead of the version. */
const UPDATE_NOTES: Partial<Record<UpdateStage, string>> = {
  checking: "app.updateNote.checking",
  up_to_date: "app.updateNote.upToDate",
  installing: "app.updateNote.installing",
  failed: "app.updateNote.failed",
  needs_move: "app.updateNote.needsMove",
};

const IconButton: React.FC<{
  name: string;
  /** Shown at once, unlike the system's own tooltips. */
  tip: string;
  onClick: () => void;
  /** Leave out for a button that isn't a switch. */
  on?: boolean;
  disabled?: boolean;
  /** Whether the tip goes with a click, until the pointer comes back. */
  hushes?: boolean;
  children: React.ReactNode;
}> = ({ name, tip, onClick, on, disabled, hushes, children }) => {
  const tipId = useId();
  const [isHushed, setHushed] = useState(false);
  return (
    <button
      type="button"
      aria-label={name}
      aria-pressed={on}
      aria-describedby={tipId}
      onClick={() => {
        if (hushes) setHushed(true);
        onClick();
      }}
      onPointerEnter={() => setHushed(false)}
      onBlur={() => setHushed(false)}
      disabled={disabled}
      className={`group relative cursor-pointer rounded-md p-[5px] transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary ${
        on ? "text-logo-primary" : "text-ink-2 hover:text-text"
      }`}
    >
      {children}
      <span
        id={tipId}
        aria-hidden="true"
        className={`pointer-events-none absolute bottom-full end-0 z-50 mb-[4px] hidden w-max max-w-[260px] text-start rounded-[6px] border border-line bg-card px-[8px] py-[3px] text-xs text-text shadow-md ${
          isHushed ? "" : "group-hover:block group-focus-visible:block"
        }`}
      >
        {tip}
      </span>
    </button>
  );
};

/** Claude access, Auto-launch, Auto-update and Quit, the same in every Superdone app. */
export const AppIcons: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating, refreshSettings } =
    useSettings();
  const [version, setVersion] = useState("");
  const claude = getSetting("claude_access") ?? false;
  const launch = getSetting("autostart_enabled") ?? false;
  const update = getSetting("auto_update") ?? false;
  const status = useUpdateStatus();
  const note = update && status ? UPDATE_NOTES[status.stage] : undefined;
  const updateTip = note
    ? t(note, { version: status?.version ?? version })
    : t(update ? "app.autoUpdateOn" : "app.autoUpdateOff", { version });

  useEffect(() => {
    commands
      .appVersion()
      .then(setVersion)
      .catch((e) => console.warn("Failed to read the version:", e));
  }, []);

  const changeClaude = async () => {
    await updateSetting("claude_access", !claude);
    // Turning it on also brings up how to connect Claude.
    await refreshSettings();
  };

  return (
    <div className="-me-[5px] flex items-center gap-[6px]">
      {platform() === "macos" && (
        <IconButton
          name={t("app.claudeAccess")}
          tip={t(claude ? "app.claudeAccessOn" : "app.claudeAccessOff")}
          on={claude}
          // The strip that comes with it is right where the tip would be.
          hushes
          disabled={isUpdating("claude_access")}
          onClick={() => void changeClaude()}
        >
          {claude ? <Bot size={18} /> : <BotOff size={18} />}
        </IconButton>
      )}
      <IconButton
        name={t("app.autoLaunch")}
        tip={t(launch ? "app.autoLaunchOn" : "app.autoLaunchOff")}
        on={launch}
        disabled={isUpdating("autostart_enabled")}
        onClick={() => void updateSetting("autostart_enabled", !launch)}
      >
        {launch ? <CirclePlay size={18} /> : <CircleOff size={18} />}
      </IconButton>
      <IconButton
        name={t("app.autoUpdate")}
        tip={updateTip}
        on={update}
        disabled={isUpdating("auto_update")}
        onClick={() => void updateSetting("auto_update", !update)}
      >
        {update ? <CloudCheck size={18} /> : <CloudOff size={18} />}
      </IconButton>
      <IconButton
        name={t("app.quit")}
        tip={t("app.quit")}
        onClick={() => void commands.quitApp()}
      >
        <Power size={18} />
      </IconButton>
    </div>
  );
};
