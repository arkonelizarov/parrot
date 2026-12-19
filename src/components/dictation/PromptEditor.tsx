import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type AiPrompt } from "@/bindings";
import { Button } from "@/components/ui/Button";
import { useUnsavedInput } from "@/hooks/useUnsavedInput";
import { useSettingsStore } from "@/stores/settingsStore";

interface PromptEditorProps {
  /** The binding of the AI shortcut. */
  id: string;
  title: string;
  onClose: () => void;
}

/** Changes what the AI does with the words of one shortcut. */
export const PromptEditor: React.FC<PromptEditorProps> = ({
  id,
  title,
  onClose,
}) => {
  const { t } = useTranslation();
  const refreshSettings = useSettingsStore((s) => s.refreshSettings);
  const [prompt, setPrompt] = useState<AiPrompt | null>(null);
  const [text, setText] = useState("");
  const [failed, setFailed] = useState<"load" | "save" | null>(null);

  useUnsavedInput(prompt !== null && text !== prompt.text);

  useEffect(() => {
    void commands.getAiPrompt(id).then((result) => {
      if (result.status !== "ok") {
        setFailed("load");
        return;
      }
      setPrompt(result.data);
      setText(result.data.text);
    });
  }, [id]);

  const save = async () => {
    const result = await commands.setAiPrompt(id, text);
    if (result.status !== "ok") {
      setFailed("save");
      return;
    }
    await refreshSettings();
    onClose();
  };

  return (
    <div
      className="flex h-full flex-col pb-[4px]"
      onKeyDown={(e) => {
        if (e.key === "Escape") onClose();
      }}
    >
      <h2 className="text-sm font-medium">
        {t("app.prompt.heading", { name: title })}
      </h2>
      <p
        id="prompt-note"
        role="status"
        className={`mt-[2px] text-xs leading-[1.4] ${failed ? "text-error" : "text-ink-2"}`}
      >
        {t(
          failed === "load"
            ? "app.prompt.loadFailed"
            : failed
              ? "app.prompt.failed"
              : "app.prompt.note",
        )}
      </p>
      <textarea
        autoFocus
        value={text}
        disabled={!prompt}
        onChange={(e) => setText(e.target.value)}
        aria-label={t("app.prompt.heading", { name: title })}
        aria-describedby="prompt-note"
        className="my-[10px] min-h-0 flex-1 resize-none select-text rounded-[10px] border border-line bg-card px-[12px] py-[10px] text-sm leading-[1.5] focus:border-logo-primary focus:outline-none focus:ring-1 focus:ring-logo-primary"
      />
      <div className="flex items-center gap-[8px]">
        <Button
          variant="ghost"
          className="-ms-[16px] me-auto"
          disabled={!prompt || text === prompt.standard}
          onClick={() => prompt && setText(prompt.standard)}
        >
          {t("app.prompt.standard")}
        </Button>
        <Button variant="secondary" onClick={onClose}>
          {t("app.prompt.cancel")}
        </Button>
        <Button disabled={!prompt || !text.trim()} onClick={() => void save()}>
          {t("app.prompt.save")}
        </Button>
      </div>
    </div>
  );
};
