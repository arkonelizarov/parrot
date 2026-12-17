import { prefersStill } from "./LiveText";

const GLIDE_MS = 340;
const easeOut = (t: number) => 1 - Math.pow(1 - t, 4);

/** Where the text is drawn: the region's height, and the text's top measured
 * from the edge of the region that stays put on the screen. */
interface Place {
  height: number;
  top: number;
}

export interface TextGlide {
  /** What is on screen right now, for the next glide to start from. */
  place: Place | null;
  /** Puts the region at rest, with nothing left to animate. */
  stop: () => void;
}

/**
 * Follows the newest line after the text has changed. When a line is added, the
 * panel grows and the lines above rise as one movement, instead of jumping by a
 * whole line. `before` is the last glide, which this one takes over from.
 *
 * Runs only while something moves. The height has to change along with the text
 * every frame, which CSS can't do for a region that is scrolled to its end.
 */
export const glideText = (
  region: HTMLElement,
  position: "top" | "bottom",
  before: TextGlide | undefined,
  pinned: () => boolean,
): TextGlide => {
  const text = region.firstElementChild as HTMLElement | null;
  const glide: TextGlide = { place: null, stop: () => {} };
  if (!text || !text.textContent?.trim()) return glide;
  if (!pinned()) return glide;

  const contentHeight = () => parseFloat(getComputedStyle(region).height);
  // From the edge the card is anchored to, so a growing card doesn't move it.
  const textTop = () =>
    text.offsetTop -
    region.scrollTop -
    (position === "bottom" ? region.clientHeight : 0);
  const toEnd = () => {
    region.scrollTop = region.scrollHeight;
  };

  toEnd();
  const to: Place = { height: contentHeight(), top: textTop() };
  const from = before?.place;
  glide.place = to;
  if (
    !from ||
    prefersStill() ||
    (Math.abs(from.height - to.height) < 1 && Math.abs(from.top - to.top) < 1)
  )
    return glide;

  let frame = 0;
  const started = performance.now();
  const rest = () => {
    cancelAnimationFrame(frame);
    region.style.height = "";
    text.style.transform = "";
  };
  const draw = (now: number) => {
    const t = Math.min(1, Math.max(0, (now - started) / GLIDE_MS));
    if (t === 1 || !pinned()) {
      rest();
      if (pinned()) toEnd();
      glide.place = to;
      return;
    }
    const left = 1 - easeOut(t);
    const place: Place = {
      height: to.height + (from.height - to.height) * left,
      top: to.top + (from.top - to.top) * left,
    };
    text.style.transform = "";
    region.style.height = `${place.height}px`;
    toEnd();
    text.style.transform = `translateY(${place.top - textTop()}px)`;
    glide.place = place;
    frame = requestAnimationFrame(draw);
  };
  glide.stop = rest;
  draw(started);
  return glide;
};
