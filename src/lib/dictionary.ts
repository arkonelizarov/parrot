import { commands, type DictionaryWord } from "@/bindings";
import { useSettingsStore } from "@/stores/settingsStore";

const ERRORS: Record<string, string> = {
  "too-long": "app.dictionary.tooLong",
  "too-many": "app.dictionary.tooMany",
  "not-a-word": "app.dictionary.notAWord",
};

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** Whether it's a word, or a few, that a dictation may have got wrong. Commas
    separate what a word is heard as. */
export const canBeHeard = (phrase: string) =>
  phrase.length <= 60 && !/[\n,]/.test(phrase) && /[\p{L}\p{N}]/u.test(phrase);

/** Saves the whole list. Returns what to say if it couldn't. */
const save = async (words: DictionaryWord[]): Promise<string | null> => {
  let error: string | null = null;
  try {
    const result = await commands.updateDictionary(words);
    if (result.status !== "ok")
      error = ERRORS[result.error] ?? "app.dictionary.failed";
  } catch (e) {
    console.error("Failed to save the dictionary:", e);
    error = "app.dictionary.failed";
  }
  await useSettingsStore.getState().refreshSettings();
  return error;
};

const current = () => useSettingsStore.getState().settings?.dictionary ?? [];

/** Adds a word, or what a known one is also heard as. Newest first. */
export const addWord = (word: string, heard: string[] = []) => {
  const written = word.normalize("NFC").trim();
  const words = current();
  const known = words.find((entry) => same(entry.word, written));
  return save([
    { word: written, heard: [...(known?.heard ?? []), ...heard] },
    ...words.filter((entry) => entry !== known),
  ]);
};

export const changeWord = (before: string, after: DictionaryWord) =>
  save(current().map((entry) => (entry.word === before ? after : entry)));

export const removeWord = (word: string) =>
  save(current().filter((entry) => entry.word !== word));
