import { commands, type DictionaryWord, type Result } from "@/bindings";

const ERRORS: Record<string, string> = {
  "too-long": "app.dictionary.tooLong",
  "too-many": "app.dictionary.tooMany",
  "not-a-word": "app.dictionary.notAWord",
};

/** Whether it's a word, or a few, that a dictation may have got wrong. Commas
    separate what a word is heard as. */
export const canBeHeard = (phrase: string) =>
  phrase.length <= 60 && !/[\n,]/.test(phrase) && /[\p{L}\p{N}]/u.test(phrase);

/** All words after the change, or what to say if there was none. */
export type Changed = { words: DictionaryWord[] } | { error: string };

const change = async (
  result: Promise<Result<DictionaryWord[], string>>,
): Promise<Changed> => {
  try {
    const changed = await result;
    if (changed.status === "ok") return { words: changed.data };
    return { error: ERRORS[changed.error] ?? "app.dictionary.failed" };
  } catch (e) {
    console.error("Failed to change the dictionary:", e);
    return { error: "app.dictionary.failed" };
  }
};

/** Adds a word, or what a known one is also heard as. Newest first. */
export const addWord = (word: string, heard: string[] = []) =>
  change(commands.addWord({ word, heard }));

/** `before` is the word as the user saw it, so that only their change is made. */
export const changeWord = (before: DictionaryWord, after: DictionaryWord) =>
  change(commands.changeWord(before, after));

export const removeWord = (word: string) => change(commands.removeWord(word));
