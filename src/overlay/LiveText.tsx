import React, { memo, useLayoutEffect, useRef, useState } from "react";

// Words animate one after another, but a long batch must not lag behind speech.
const STAGGER_MS = 55;
const MAX_DELAY_MS = 330;
// Only the last words can still change or animate; the rest is plain text, so a
// long dictation stays cheap to draw.
const ANIMATED_WORDS = 60;

/** A word's identity without case and punctuation, which often arrive a pass later. */
const core = (word: string) =>
  word.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "") || word;

const split = (text: string) => text.split(/\s+/).filter(Boolean);

interface WordProps {
  text: string;
  index: number;
  forming: boolean;
  delay: number;
}

const Word: React.FC<WordProps> = ({ text, index, forming, delay }) => {
  // Kept from when the word appeared: changing it would restart the animation.
  const [appearDelay] = useState(delay);
  return (
    <span
      className={`lword ${forming ? "forming" : ""}`}
      style={
        {
          animationDelay: `${appearDelay}ms`,
          "--i": index % 12,
        } as React.CSSProperties
      }
    >
      <span>{text}</span>
    </span>
  );
};

interface LiveTextProps {
  /** Words that won't change any more. */
  committed: string;
  /** Words the next pass may still change. */
  tentative: string;
  /** The AI is rewriting the text, so all of it is in motion again. */
  rewriting: boolean;
}

/**
 * What has been said so far. Each word comes into focus in colour and turns into
 * plain text once recognition is sure of it. A word that changes comes in anew.
 * Memoized: the overlay redraws with every microphone level.
 */
export const LiveText: React.FC<LiveTextProps> = memo(
  ({ committed, tentative, rewriting }) => {
    const shown = useRef(new Set<string>());
    const settled = split(committed);
    const words = [...settled, ...split(tentative)];
    const first = Math.max(
      0,
      Math.min(settled.length, words.length - ANIMATED_WORDS),
    );

    let fresh = 0;
    const live = words.slice(first).map((text, offset) => {
      const index = first + offset;
      const key = `${index}-${core(text)}`;
      const delay = shown.current.has(key)
        ? 0
        : Math.min(MAX_DELAY_MS, STAGGER_MS * fresh++);
      return { key, index, text, delay };
    });

    useLayoutEffect(() => {
      shown.current = new Set(live.map((word) => word.key));
    });

    return (
      <>
        {first > 0 && `${words.slice(0, first).join(" ")} `}
        {live.map(({ key, index, text, delay }) => (
          <React.Fragment key={key}>
            <Word
              text={text}
              index={index}
              forming={rewriting || index >= settled.length}
              delay={delay}
            />{" "}
          </React.Fragment>
        ))}
      </>
    );
  },
);
LiveText.displayName = "LiveText";
