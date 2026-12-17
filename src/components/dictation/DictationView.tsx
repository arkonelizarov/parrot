import React from "react";
import { useTranslation } from "react-i18next";
import { Dropdown } from "@/components/ui/Dropdown";
import { Segmented } from "@/components/ui/Segmented";
import { Switch } from "@/components/ui/Switch";
import { useSettings } from "@/hooks/useSettings";
import { SUPPORTED_LANGUAGES, getSupportedLanguage } from "@/i18n";
import {
  ENGLISH_MODEL,
  FAST_MODEL,
  pickModel,
  useModelChoice,
} from "@/lib/models/offered";
import { formatSize } from "@/lib/utils/format";
import { MicrophoneDropdown } from "./MicrophoneDropdown";
import { ModelProgress } from "./ModelProgress";
import { Row } from "./Row";
import { Shortcut } from "./Shortcut";

export const DictationView: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  const model = useModelChoice();

  const toggle = (
    key: "audio_feedback" | "autostart_enabled",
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

  return (
    <>
      <Shortcut />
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
        {toggle("audio_feedback", t("app.sound"))}
        {toggle("autostart_enabled", t("app.autostart"))}
        <Row label={t("app.language")}>
          <Segmented
            ariaLabel={t("app.language")}
            value={getSupportedLanguage(i18n.language) ?? "en"}
            onChange={(code) => {
              void i18n.changeLanguage(code);
              void updateSetting("app_language", code);
            }}
            options={SUPPORTED_LANGUAGES.map((l) => ({
              value: l.code,
              label: l.nativeName,
            }))}
          />
        </Row>
      </div>
    </>
  );
};
