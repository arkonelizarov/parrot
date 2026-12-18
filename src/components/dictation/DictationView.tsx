import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import { Dropdown } from "@/components/ui/Dropdown";
import { Switch } from "@/components/ui/Switch";
import { useSettings } from "@/hooks/useSettings";
import {
  ENGLISH_MODEL,
  FAST_MODEL,
  pickModel,
  useModelChoice,
} from "@/lib/models/offered";
import { formatSize } from "@/lib/utils/format";
import { AiKey } from "./AiKey";
import { MicrophoneDropdown } from "./MicrophoneDropdown";
import { ModelProgress } from "./ModelProgress";
import { PromptEditor } from "./PromptEditor";
import { Row } from "./Row";
import { Shortcut } from "./Shortcut";

const AI_SHORTCUTS = [
  { id: "transcribe_with_post_process", name: "clean" },
  { id: "transcribe_to_english", name: "english" },
] as const;

export const DictationView: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const model = useModelChoice();
  const ai = getSetting("post_process_enabled") ?? false;
  const prompts = getSetting("rewrite_prompts");
  // The AI shortcut whose prompt is open.
  const [editing, setEditing] = useState<string | null>(null);

  const toggle = (
    key: "audio_feedback" | "autostart_enabled" | "auto_update",
    label: string,
  ) => (
    <Row label={label}>
      <Switch
        checked={getSetting(key) ?? false}
        onChange={(on) => void updateSetting(key, on)}
        disabled={isUpdating(key)}
        ariaLabel={label}
      />
    </Row>
  );

  const edited = AI_SHORTCUTS.find(({ id }) => id === editing);
  if (edited) {
    return (
      <PromptEditor
        id={edited.id}
        title={t(`app.shortcut.${edited.name}`)}
        onClose={() => setEditing(null)}
      />
    );
  }

  return (
    <>
      <p className="pb-[10px] text-center text-xs text-ink-2">
        {t("app.shortcut.how")}
      </p>
      <div className="mb-[14px] divide-y divide-line rounded-[10px] border border-line bg-card">
        <Shortcut
          id="transcribe"
          title={t("app.shortcut.plain")}
          detail={t("app.shortcut.plainDetail")}
        />
        {AI_SHORTCUTS.map(({ id, name }) => (
          <Shortcut
            key={id}
            id={id}
            title={t(`app.shortcut.${name}`)}
            detail={t(
              prompts?.[id] ? "app.prompt.own" : `app.shortcut.${name}Detail`,
            )}
            off={!ai}
            onEditPrompt={() => setEditing(id)}
          />
        ))}
        <AiKey />
      </div>
      <div className="mb-[14px] rounded-[10px] border border-line bg-card">
        <Shortcut
          id="cancel"
          title={t("app.shortcut.cancel")}
          detail={t("app.shortcut.cancelDetail")}
          optional
        />
      </div>
      <div className="divide-y divide-line rounded-[10px] border border-line bg-card">
        <Row label={t("app.microphone")}>
          <MicrophoneDropdown />
        </Row>
        <Row label={t("app.model.title")} below={<ModelProgress canCancel />}>
          <Dropdown
            selectedValue={model.id}
            onSelect={(id) => void pickModel(id)}
            options={[
              {
                value: FAST_MODEL,
                label: t("app.model.fast"),
                description: t("app.model.fastDetail", {
                  size: formatSize(255e6, i18n.language),
                }),
              },
              {
                value: ENGLISH_MODEL,
                label: t("app.model.english"),
                description: t("app.model.englishDetail", {
                  size: formatSize(740e6, i18n.language),
                }),
              },
            ]}
          />
        </Row>
        <Row label={t("app.copy")}>
          <Switch
            checked={getSetting("clipboard_handling") === "copy_to_clipboard"}
            onChange={(on) =>
              void updateSetting(
                "clipboard_handling",
                on ? "copy_to_clipboard" : "dont_modify",
              )
            }
            disabled={isUpdating("clipboard_handling")}
            ariaLabel={t("app.copy")}
          />
        </Row>
        {toggle("audio_feedback", t("app.sound"))}
        {toggle("autostart_enabled", t("app.autostart"))}
        {toggle("auto_update", t("app.autoUpdate"))}
      </div>
    </>
  );
};
