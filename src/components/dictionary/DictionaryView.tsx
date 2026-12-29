import React, { useCallback, useEffect, useRef, useState } from "react";
import { Pencil, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { commands, type DictionaryWord } from "@/bindings";
import { PopularNames } from "@/components/dictionary/PopularNames";
import { Button } from "@/components/ui/Button";
import { ConfirmDelete } from "@/components/ui/ConfirmDelete";
import { IconButton } from "@/components/ui/IconButton";
import { TextInput } from "@/components/ui/TextInput";
import { useFocusBack } from "@/hooks/useFocusBack";
import { useUnsavedInput } from "@/hooks/useUnsavedInput";
import { addWord, changeWord, removeWord } from "@/lib/dictionary";
import { notify } from "@/stores/noticeStore";

/** The file may change without this window, so it's looked at again this often. */
const LOOK_AGAIN_MS = 2000;

type OnWords = (words: DictionaryWord[]) => void;

const AddWord: React.FC<{ onWords: OnWords }> = ({ onWords }) => {
  const { t } = useTranslation();
  const [word, setWord] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  useUnsavedInput(word !== "");

  const add = async () => {
    setSaving(true);
    const changed = await addWord(word);
    setSaving(false);
    if ("error" in changed) {
      setError(changed.error);
      return;
    }
    setError(null);
    setWord("");
    onWords(changed.words);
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
const EditWord: React.FC<{
  entry: DictionaryWord;
  onWords: OnWords;
  onClose: () => void;
}> = ({ entry: now, onWords, onClose }) => {
  const { t } = useTranslation();
  // As it was when the user began.
  const [entry] = useState(now);
  const before = (entry.heard ?? []).join(", ");
  const [word, setWord] = useState(entry.word);
  const [heard, setHeard] = useState(before);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  useUnsavedInput(word !== entry.word || heard !== before);

  const save = async () => {
    setSaving(true);
    const changed = await changeWord(entry, { word, heard: heard.split(",") });
    setSaving(false);
    if ("error" in changed) {
      setError(changed.error);
      return;
    }
    onClose();
    onWords(changed.words);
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

const Word: React.FC<{
  entry: DictionaryWord;
  onWords: OnWords;
  /** Called with true while the user is at this word, and with false after. */
  onBusy: (busy: boolean) => void;
}> = ({ entry, onWords, onBusy }) => {
  const { t } = useTranslation();
  const [doing, setDoing] = useState<"edit" | "delete" | null>(null);
  useEffect(() => {
    if (!doing) return;
    onBusy(true);
    return () => onBusy(false);
  }, [doing, onBusy]);
  const opens = useFocusBack(doing);
  const heard = entry.heard ?? [];

  const remove = async () => {
    const changed = await removeWord(entry.word);
    if ("error" in changed) notify({ title: t(changed.error) });
    else onWords(changed.words);
  };

  if (doing === "edit")
    return (
      <li className="px-[14px] py-[10px]">
        <EditWord
          entry={entry}
          onWords={onWords}
          onClose={() => setDoing(null)}
        />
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
  const [words, setWords] = useState<DictionaryWord[] | null>(null);
  // How many words the user is at. The list stays as it is meanwhile, or a word could
  // go away under what they type.
  const busy = useRef(0);
  // Changes made here so far. What was read before one is out of date after it.
  const changes = useRef(0);
  const onBusy = useCallback((is: boolean) => {
    busy.current += is ? 1 : -1;
  }, []);
  const onWords = useCallback((changed: DictionaryWord[]) => {
    changes.current += 1;
    setWords(changed);
  }, []);

  useEffect(() => {
    let closed = false;
    const look = async () => {
      const before = changes.current;
      try {
        const found = await commands.getDictionary();
        if (closed || busy.current || before !== changes.current) return;
        setWords((words) =>
          JSON.stringify(words) === JSON.stringify(found) ? words : found,
        );
      } catch (e) {
        console.error("Failed to read the dictionary:", e);
      }
    };
    void look();
    const timer = setInterval(() => {
      if (!document.hidden && !busy.current) void look();
    }, LOOK_AGAIN_MS);
    return () => {
      closed = true;
      clearInterval(timer);
    };
  }, []);

  return (
    <>
      <AddWord onWords={onWords} />
      <PopularNames />
      {words?.length ? (
        <ul className="divide-y divide-line rounded-[10px] border border-line bg-card">
          {words.map((entry) => (
            <Word
              key={entry.word}
              entry={entry}
              onWords={onWords}
              onBusy={onBusy}
            />
          ))}
        </ul>
      ) : (
        words && (
          <p className="py-[100px] text-center text-sm text-ink-2">
            {t("app.dictionary.empty")}
          </p>
        )
      )}
    </>
  );
};
