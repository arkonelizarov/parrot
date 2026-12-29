import type { TFunction } from "i18next";
import { platform } from "@tauri-apps/plugin-os";
import type { NoticeCode } from "@/bindings";

interface NoticeDisplay {
  title: string;
  // Without one, the Live overlay shows the notice's detail instead.
  explanation?: (t: TFunction) => string;
}

// See "Error notices" in AGENTS.md for how to add a code.
const NOTICE_DISPLAY: Record<NoticeCode, NoticeDisplay> = {
  TranscriptionFailed: {
    title: "errors.transcriptionFailedTitle",
  },
  PasteFailed: {
    title: "errors.pasteFailedTitle",
    explanation: (t) => t("errors.pasteFailed"),
  },
  PasteBlockedElevated: {
    title: "errors.pasteBlockedElevatedTitle",
    explanation: (t) => t("errors.pasteBlockedElevated"),
  },
  NoMicrophone: {
    title: "errors.noInputDeviceTitle",
    explanation: (t) => t("errors.noInputDevice"),
  },
  MicrophoneSilent: {
    title: "errors.microphoneSilentTitle",
    explanation: (t) => t("errors.microphoneSilent"),
  },
  MicPermissionDenied: {
    title: "errors.micPermissionDeniedTitle",
    explanation: (t) =>
      t(`errors.micPermissionDenied.${platform()}`, {
        defaultValue: t("errors.micPermissionDenied.generic"),
      }),
  },
  RecordingFailed: {
    title: "errors.recordingFailedTitle",
  },
  ModelLoadFailed: {
    title: "errors.modelLoadFailedTitle",
    explanation: (t) => t("errors.modelLoadFailed"),
  },
  NoModelSelected: {
    title: "errors.noModelSelectedTitle",
    explanation: (t) => t("errors.noModelSelected"),
  },
  PostProcessFailed: {
    title: "errors.postProcessFailedTitle",
    explanation: (t) => t("errors.postProcessFailed"),
  },
  AiKeyRejected: {
    title: "errors.aiKeyRejectedTitle",
    explanation: (t) => t("errors.aiKeyRejected"),
  },
  MoveToApplications: { title: "errors.moveToApplicationsTitle" },
  AiKeyNotInKeychain: {
    title: "errors.aiKeyNotInKeychainTitle",
    explanation: (t) => t("errors.aiKeyNotInKeychain"),
  },
  AiOffline: {
    title: "errors.aiOfflineTitle",
    explanation: (t) => t("errors.aiOffline"),
  },
  UpdateFailed: {
    title: "errors.updateFailedTitle",
    explanation: (t) => t("errors.updateFailed"),
  },
  SettingsReset: {
    title: "errors.settingsResetTitle",
    explanation: (t) => t("errors.settingsReset"),
  },
  DictionaryReset: {
    title: "errors.dictionaryResetTitle",
    explanation: (t) => t("errors.dictionaryReset"),
  },
  SettingsNotSaved: {
    title: "errors.settingsNotSavedTitle",
    explanation: (t) => t("errors.settingsNotSaved"),
  },
  HistoryReset: {
    title: "errors.historyResetTitle",
    explanation: (t) => t("errors.historyReset"),
  },
  HistoryUnavailable: {
    title: "errors.historyUnavailableTitle",
    explanation: (t) => t("errors.historyUnavailable"),
  },
  HistoryNotSaved: {
    title: "errors.historyNotSavedTitle",
    explanation: (t) => t("errors.historyNotSaved"),
  },
  HistoryNotDeleted: {
    title: "errors.historyNotDeletedTitle",
    explanation: (t) => t("errors.historyNotDeleted"),
  },
};

export const noticeDisplay = (code: NoticeCode) => NOTICE_DISPLAY[code];
