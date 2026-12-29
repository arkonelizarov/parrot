import { useEffect, useRef, useState } from "react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import "./App.css";
import { commands } from "@/bindings";
import { DictationView } from "@/components/dictation/DictationView";
import { DictionaryView } from "@/components/dictionary/DictionaryView";
import { AppIcons } from "@/components/footer/AppIcons";
import { ConnectClaude } from "@/components/footer/ConnectClaude";
import { HistoryStats } from "@/components/footer/HistoryStats";
import NoticeChip from "@/components/footer/NoticeChip";
import { UpdateButton } from "@/components/footer/UpdateButton";
import { HistoryView } from "@/components/history/HistoryView";
import { NoticePanel } from "@/components/notices/NoticePanel";
import SecureInputWarning from "@/components/SecureInputWarning";
import { SetupScreen } from "@/components/setup/SetupScreen";
import { usePermissions } from "@/components/setup/usePermissions";
import { Segmented } from "@/components/ui/Segmented";
import { notify, useNoticeStore } from "@/stores/noticeStore";
import { useSettingsStore } from "@/stores/settingsStore";

type View = "dictation" | "dictionary" | "history";

/** After Parrot's change of name: says what couldn't be taken over. */
const finishRename = async (t: TFunction) => {
  const result = await commands.finishRename();
  if (result.status !== "ok") {
    console.error("Failed to finish the rename:", result.error);
    return;
  }
  if (result.data.auto_launch)
    notify({
      title: t("app.setup.renamedAutoLaunch"),
      detail: t("app.setup.renamedAutoLaunchDetail"),
      level: "warning",
      key: "renamed-auto-launch",
    });
  if (result.data.ai_key) {
    await useSettingsStore.getState().refreshSettings();
    notify({
      title: t("app.setup.renamedAiKey"),
      detail: t("app.setup.renamedAiKeyDetail"),
      level: "warning",
      key: "renamed-ai-key",
    });
  }
};

/** The whole window: how to dictate and a few settings, the words to get
    right, or what was dictated. */
const MainWindow: React.FC = () => {
  const { t } = useTranslation();
  const [view, setView] = useState<View>("dictation");
  const scrollRef = useRef<HTMLElement>(null);

  // In braces: newer engines return a promise from scrollTo, which React
  // would take for a cleanup function.
  useEffect(() => {
    scrollRef.current?.scrollTo({ top: 0 });
  }, [view]);

  // After the permissions, so macOS doesn't ask on its own.
  const started = useRef(false);
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    Promise.all([
      commands.initializeEnigo(),
      commands.initializeShortcuts(),
    ]).catch((e) => console.warn("Failed to initialize:", e));
    void useSettingsStore.getState().refreshAudioDevices();
    void finishRename(t);
  }, [t]);

  return (
    <div className="flex h-screen cursor-default select-none flex-col">
      <header
        data-tauri-drag-region
        className="flex h-[48px] shrink-0 items-center justify-center"
      >
        <Segmented
          ariaLabel={t("app.views")}
          value={view}
          onChange={setView}
          options={[
            { value: "dictation", label: t("app.dictation") },
            { value: "dictionary", label: t("app.dictionary.title") },
            { value: "history", label: t("app.history.title") },
          ]}
        />
      </header>
      <main ref={scrollRef} className="flex-1 overflow-y-auto px-[22px]">
        <SecureInputWarning />
        {view === "dictation" && <DictationView />}
        {view === "dictionary" && <DictionaryView />}
        {view === "history" && <HistoryView />}
      </main>
      <ConnectClaude />
      <footer className="flex h-[38px] shrink-0 items-center justify-between px-[22px] text-xs text-ink-2">
        <HistoryStats />
        <div className="flex items-center gap-3">
          <NoticeChip />
          <UpdateButton />
          <AppIcons />
        </div>
      </footer>
    </div>
  );
};

function App() {
  const permissions = usePermissions();
  // Null until the settings are read.
  const [onboarded, setOnboarded] = useState<boolean | null>(null);
  // Finished in this run; until then a missing permission brings setup back.
  const [finished, setFinished] = useState(false);
  const [inDiskImage, setInDiskImage] = useState<boolean | null>(null);

  useEffect(() => {
    commands
      .runsFromADiskImage()
      .then(setInDiskImage)
      .catch((e) => {
        console.error("Failed to find out where Parrot is:", e);
        setInDiskImage(false);
      });
  }, []);

  useEffect(() => {
    commands
      .getAppSettings()
      .then((result) =>
        setOnboarded(
          result.status === "ok" && result.data.onboarding_completed === true,
        ),
      )
      .catch((e) => {
        console.error("Failed to read the settings:", e);
        setOnboarded(false);
      });
  }, []);

  const known =
    onboarded !== null && inDiskImage !== null && permissions.checked;
  const setup = known && !finished && (!onboarded || permissions.needed);

  // It may have started hidden, where nobody would see what's missing.
  useEffect(() => {
    if (!setup) return;
    commands
      .showMainWindowCommand()
      .catch((e) => console.warn("Failed to show the window for setup:", e));
  }, [setup]);

  // Setup says it by itself.
  const asksToMove = known && !setup && inDiskImage;
  useEffect(() => {
    if (asksToMove) useNoticeStore.getState().popUp("place");
  }, [asksToMove]);

  const finish = async () => {
    if (!onboarded) await commands.completeOnboarding();
    setFinished(true);
  };

  if (!known) return null;

  return (
    <>
      {setup ? (
        <div className="flex h-screen cursor-default select-none flex-col">
          <div data-tauri-drag-region className="h-[28px] shrink-0" />
          <div className="min-h-0 flex-1">
            <SetupScreen
              permissions={permissions}
              inDiskImage={inDiskImage}
              onDone={() => void finish()}
            />
          </div>
        </div>
      ) : (
        <MainWindow />
      )}
      <NoticePanel />
    </>
  );
}

export default App;
