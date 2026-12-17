import React, {
  memo,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { gatherFromSand } from "./sand";

// Letters form at the pace of speech, one after another across words and passes.
// A long batch goes faster, so the text never lags behind by more than MAX_LAG_MS.
const LETTER_MS = 50;
const MIN_LETTER_MS = 16;
const MAX_LAG_MS = 450;
// Only the last words can still change or animate; the rest is plain text, so a
// long dictation stays cheap to draw.
const ANIMATED_WORDS = 60;
// Recognition comes back every 0.4 s or so. Nothing new for longer than this is
// a pause, and what's there can be shown as final.
const REST_MS = 600;
// Words make room for a longer one.
const GLIDE_MS = 240;
export const GLIDE_EASING = "cubic-bezier(0.22, 1, 0.36, 1)";

export const prefersStill = () =>
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** A word's identity without case and punctuation, which often arrive a pass later. */
const core = (word: string) =>
  word.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "") || word;

const split = (text: string) => text.split(/\s+/).filter(Boolean);

interface LiveWord {
  id: number;
  text: string;
  core: string;
  settled: boolean;
  /** What is drawn: the text, without the full stop of an unfinished phrase. */
  visible: string;
  /** Where the parts that appeared together start. Only a new part is animated. */
  cuts: number[];
}

/**
 * Matches the words of a new pass to those on screen, so a word that is heard
 * better keeps its place and only its letters change. What both passes start and
 * end with stays; the words between are taken in order.
 */
const follow = (
  before: LiveWord[],
  words: string[],
  settledCount: number,
  resting: boolean,
  newId: () => number,
): LiveWord[] => {
  const cores = words.map(core);
  const shorter = Math.min(before.length, words.length);
  let start = 0;
  while (start < shorter && before[start].core === cores[start]) start++;
  let end = 0;
  while (
    end < shorter - start &&
    before[before.length - 1 - end].core === cores[words.length - 1 - end]
  )
    end++;

  return words.map((text, i) => {
    const fromEnd = words.length - i;
    const old =
      fromEnd <= end
        ? before[before.length - fromEnd]
        : i < before.length - end
          ? before[i]
          : undefined;
    // A pass can take back what the last one was sure of. The word itself
    // rarely changes, so neither does its colour.
    const settled =
      i < settledCount || (old?.settled === true && old.core === cores[i]);
    // Each pass ends with a full stop, which goes as soon as the next word
    // comes. It's shown once there's a pause.
    const visible =
      fromEnd === 1 && !settled && !resting ? text.replace(/[.…]+$/, "") : text;
    const cuts = old ? old.cuts.filter((at) => at < visible.length) : [0];
    if (old && visible.length > old.visible.length)
      cuts.push(old.visible.length);
    return {
      id: old?.id ?? newId(),
      text,
      core: cores[i],
      settled,
      visible,
      cuts,
    };
  });
};

interface WordProps {
  word: LiveWord;
  index: number;
  forming: boolean;
}

const Word: React.FC<WordProps> = ({ word, index, forming }) => (
  <span
    className={`lword ${forming ? "forming" : ""}`}
    style={{ "--i": index % 12 } as React.CSSProperties}
  >
    {word.cuts.map((from, i) => (
      <span key={from} className="lpart">
        <span>{word.visible.slice(from, word.cuts[i + 1])}</span>
        <canvas />
      </span>
    ))}
  </span>
);

interface LiveTextProps {
  /** Words that won't change any more. */
  committed: string;
  /** Words the next pass may still change. */
  tentative: string;
  /** Still hearing speech, so more words may come. */
  listening: boolean;
  /** The AI is rewriting the text, so all of it is in motion again. */
  rewriting: boolean;
}

/**
 * What has been said so far. Letters gather from fine dots in colour and turn into
 * plain text once recognition is sure of them. Until then a word may change, and
 * does so in place, with its neighbours gliding aside.
 * Memoized: the overlay redraws with every microphone level.
 */
export const LiveText: React.FC<LiveTextProps> = memo(
  ({ committed, tentative, listening, rewriting }) => {
    const lastId = useRef(0);
    const shown = useRef<LiveWord[]>([]);
    const places = useRef(new Map<number, { x: number; y: number }>());
    const lineRef = useRef<HTMLSpanElement>(null);
    // Parts that have had their animation, and when the last one's letters end.
    const formed = useRef(new WeakSet<Element>());
    const formedUntil = useRef(0);

    // The text that has been on screen long enough to be taken as final.
    const heard = `${committed}|${tentative}`;
    const [restedOn, setRestedOn] = useState<string>();
    const resting = !listening || restedOn === heard;
    useEffect(() => {
      const timer = setTimeout(() => setRestedOn(heard), REST_MS);
      return () => clearTimeout(timer);
    }, [heard]);

    const settledCount = split(committed).length;
    const texts = [...split(committed), ...split(tentative)];
    const words = follow(
      shown.current,
      texts,
      settledCount,
      resting,
      () => ++lastId.current,
    );
    const first = Math.max(
      0,
      Math.min(settledCount, words.length - ANIMATED_WORDS),
    );

    useLayoutEffect(() => {
      shown.current = words;
    });

    useLayoutEffect(() => {
      const line = lineRef.current;
      if (!line) return;
      const still = prefersStill();
      const elements = Array.from(line.children) as HTMLElement[];
      const now = new Map<number, { x: number; y: number }>();
      // Read every place first: animating in between would lay out each time.
      elements.forEach((element, i) => {
        const word = words[first + i];
        if (word)
          now.set(word.id, { x: element.offsetLeft, y: element.offsetTop });
      });
      elements.forEach((element, i) => {
        const word = words[first + i];
        const from = word && places.current.get(word.id);
        const to = word && now.get(word.id);
        if (still || !from || !to) return;
        if (from.y !== to.y) {
          // Flying across the panel to the next line would draw the eye.
          element.animate([{ opacity: 0 }, {}], {
            duration: GLIDE_MS,
            easing: "ease-out",
          });
        } else if (Math.abs(from.x - to.x) > 0.5) {
          element.animate(
            [
              { transform: `translateX(${from.x - to.x}px)` },
              { transform: "none" },
            ],
            { duration: GLIDE_MS, easing: GLIDE_EASING, composite: "add" },
          );
        }
      });
      places.current = now;

      const fresh = Array.from(
        line.querySelectorAll<HTMLElement>(".lpart"),
      ).filter((part) => !formed.current.has(part));
      fresh.forEach((part) => formed.current.add(part));
      if (still || fresh.length === 0) return;
      const length = (part: HTMLElement) => part.textContent?.length ?? 0;
      const letters = fresh.reduce((sum, part) => sum + length(part), 0);
      const time = performance.now();
      let start = Math.max(time, formedUntil.current);
      const pace = Math.min(
        LETTER_MS,
        Math.max(MIN_LETTER_MS, (time + MAX_LAG_MS - start) / letters),
      );
      for (const part of fresh) {
        const [text, canvas] = part.children;
        gatherFromSand(
          text as HTMLElement,
          canvas as HTMLCanvasElement,
          start,
          part.offsetWidth / (length(part) * pace),
        );
        start += length(part) * pace;
      }
      formedUntil.current = start;
    });

    return (
      <>
        {first > 0 &&
          `${words
            .slice(0, first)
            .map((word) => word.text)
            .join(" ")} `}
        <span ref={lineRef}>
          {words.slice(first).map((word, offset) => (
            <React.Fragment key={word.id}>
              <Word
                word={word}
                index={first + offset}
                forming={rewriting || !word.settled}
              />{" "}
            </React.Fragment>
          ))}
        </span>
      </>
    );
  },
);
LiveText.displayName = "LiveText";
