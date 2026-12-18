import React from "react";
import { useTranslation } from "react-i18next";
import { Dropdown } from "@/components/ui/Dropdown";
import { useSettings } from "@/hooks/useSettings";

export const MicrophoneDropdown: React.FC = () => {
  const { t } = useTranslation();
  const {
    getSetting,
    updateSetting,
    isUpdating,
    audioDevices,
    refreshAudioDevices,
  } = useSettings();

  const saved = getSetting("selected_microphone");
  const selected = !saved || saved === "default" ? "Default" : saved;

  return (
    <Dropdown
      label={t("app.microphone")}
      options={audioDevices.map(({ name }) => ({
        value: name,
        label: name === "Default" ? t("app.microphoneDefault") : name,
      }))}
      selectedValue={selected}
      // A saved microphone that's unplugged isn't in the list.
      placeholder={
        selected === "Default" ? t("app.microphoneDefault") : selected
      }
      onSelect={(name) => void updateSetting("selected_microphone", name)}
      disabled={isUpdating("selected_microphone")}
      onOpen={refreshAudioDevices}
    />
  );
};
