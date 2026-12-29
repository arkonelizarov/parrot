import React, { useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/Button";
import { TextInput } from "@/components/ui/TextInput";
import { useUnsavedInput } from "@/hooks/useUnsavedInput";
import { addWord } from "@/lib/dictionary";

/** Asks how something heard wrong is written, and keeps it in the dictionary. */
export const TeachWord: React.FC<{ heard: string; onClose: () => void }> = ({
  heard,
  onClose,
}) => {
  const { t } = useTranslation();
  const [word, setWord] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  useUnsavedInput(word !== "");

  const save = async () => {
    setSaving(true);
    const changed = await addWord(word, [heard]);
    setSaving(false);
    if ("error" in changed) setError(changed.error);
    else onClose();
  };

  return (
    <form
      className="mt-[8px]"
      onSubmit={(event) => {
        event.preventDefault();
        if (word.trim() && !saving) void save();
      }}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.stopPropagation();
        onClose();
      }}
    >
      <label className="block break-words text-xs text-ink-2">
        {t("app.dictionary.teachLabel", { heard })}
        <span className="mt-[6px] flex items-center gap-[8px]">
          <TextInput
            autoFocus
            value={word}
            onChange={setWord}
            className="text-text"
          />
          <Button type="button" variant="secondary" onClick={onClose}>
            {t("app.dictionary.cancel")}
          </Button>
          <Button type="submit" disabled={saving || !word.trim()}>
            {t("app.dictionary.save")}
          </Button>
        </span>
      </label>
      {error && (
        <p role="alert" className="mt-[6px] text-xs text-error">
          {t(error)}
        </p>
      )}
    </form>
  );
};
