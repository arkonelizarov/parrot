import React, { useState } from "react";
import { Pencil, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { DictionaryWord } from "@/bindings";
import { Button } from "@/components/ui/Button";
import { ConfirmDelete } from "@/components/ui/ConfirmDelete";
import { IconButton } from "@/components/ui/IconButton";
import { TextInput } from "@/components/ui/TextInput";
import { useFocusBack } from "@/hooks/useFocusBack";
import { useSettings } from "@/hooks/useSettings";
import { useUnsavedInput } from "@/hooks/useUnsavedInput";
import { addWord, changeWord, removeWord } from "@/lib/dictionary";
import { notify } from "@/stores/noticeStore";

const AddWord: React.FC = () => {
  const { t } = useTranslation();
  const [word, setWord] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  useUnsavedInput(word !== "");

  const add = async () => {
    setSaving(true);
    const failed = await addWord(word);
    setSaving(false);
    setError(failed);
    if (!failed) setWord("");
  };

  return (
    <form
      className="mb-[14px] rounded-[10px] border border-line bg-card px-[14px] py-[10px]"
      onSubmit={(event) => {
        event.preventDefault();
        if (word.trim() && !saving) void add();
      }}
    >
      <div className="flex items-center gap-[8px]">
        <TextInput
          value={word}
          onChange={(value) => {
            setWord(value);
            setError(null);
          }}
          placeholder={t("app.dictionary.placeholder")}
          aria-label={t("app.dictionary.placeholder")}
          aria-describedby="dictionary-note"
        />
        <Button type="submit" disabled={saving || !word.trim()}>
          {t("app.dictionary.add")}
        </Button>
      </div>
      <p
        id="dictionary-note"
        role="status"
        className={`mt-[6px] text-xs leading-[1.4] ${error ? "text-error" : "text-ink-2"}`}
      >
        {t(error ?? "app.dictionary.note")}
      </p>
    </form>
  );
};

/** Changes a word, and what else it's heard as. */
const EditWord: React.FC<{ entry: DictionaryWord; onClose: () => void }> = ({
  entry,
  onClose,
}) => {
  const { t } = useTranslation();
  const before = (entry.heard ?? []).join(", ");
  const [word, setWord] = useState(entry.word);
  const [heard, setHeard] = useState(before);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  useUnsavedInput(word !== entry.word || heard !== before);

  const save = async () => {
    setSaving(true);
    const failed = await changeWord(entry.word, {
      word: word.normalize("NFC"),
      heard: heard.normalize("NFC").split(","),
    });
    setSaving(false);
    if (failed) setError(failed);
    else onClose();
  };

  return (
    <form
      className="flex flex-col gap-[8px]"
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
      <label className="flex items-center gap-[10px] text-xs text-ink-2">
        <span className="w-[84px] shrink-0">{t("app.dictionary.written")}</span>
        <TextInput value={word} onChange={setWord} className="text-text" />
      </label>
      <label className="flex items-center gap-[10px] text-xs text-ink-2">
        <span className="w-[84px] shrink-0">{t("app.dictionary.heard")}</span>
        <TextInput
          autoFocus
          value={heard}
          onChange={setHeard}
          placeholder={t("app.dictionary.heardPlaceholder")}
          className="text-text"
        />
      </label>
      {error && (
        <p role="alert" className="text-xs text-error">
          {t(error)}
        </p>
      )}
      <div className="flex justify-end gap-[8px]">
        <Button type="button" variant="secondary" onClick={onClose}>
          {t("app.dictionary.cancel")}
        </Button>
        <Button type="submit" disabled={saving || !word.trim()}>
          {t("app.dictionary.save")}
        </Button>
      </div>
    </form>
  );
};

const Word: React.FC<{ entry: DictionaryWord }> = ({ entry }) => {
  const { t } = useTranslation();
  const [doing, setDoing] = useState<"edit" | "delete" | null>(null);
  const opens = useFocusBack(doing);
  const heard = entry.heard ?? [];

  const remove = async () => {
    const failed = await removeWord(entry.word);
    if (failed) notify({ title: t(failed) });
  };

  if (doing === "edit")
    return (
      <li className="px-[14px] py-[10px]">
        <EditWord entry={entry} onClose={() => setDoing(null)} />
      </li>
    );

  return (
    <li className="flex min-h-[44px] items-center justify-between gap-4 px-[14px] py-[6px]">
      {doing === "delete" ? (
        <ConfirmDelete
          question={t("app.dictionary.deleteConfirm", { word: entry.word })}
          onNo={() => setDoing(null)}
          onYes={() => void remove()}
        />
      ) : (
        <>
          <div className="min-w-0">
            <p className="select-text break-words text-sm">{entry.word}</p>
            {heard.length > 0 && (
              <p className="break-words text-xs leading-[1.4] text-ink-2">
                {t("app.dictionary.alsoHeard", { list: heard.join(", ") })}
              </p>
            )}
          </div>
          <span className="-me-1.5 flex shrink-0">
            <IconButton
              buttonRef={opens("edit")}
              label={t("app.dictionary.edit")}
              onClick={() => setDoing("edit")}
            >
              <Pencil size={15} />
            </IconButton>
            <IconButton
              buttonRef={opens("delete")}
              label={t("app.dictionary.delete")}
              onClick={() => setDoing("delete")}
            >
              <Trash2 size={15} />
            </IconButton>
          </span>
        </>
      )}
    </li>
  );
};

/** The user's own words, which every dictation gets right. */
export const DictionaryView: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting } = useSettings();
  const words = getSetting("dictionary") ?? [];

  return (
    <>
      <AddWord />
      {words.length ? (
        <ul className="divide-y divide-line rounded-[10px] border border-line bg-card">
          {words.map((entry) => (
            <Word key={entry.word} entry={entry} />
          ))}
        </ul>
      ) : (
        <p className="py-[100px] text-center text-sm text-ink-2">
          {t("app.dictionary.empty")}
        </p>
      )}
    </>
  );
};
