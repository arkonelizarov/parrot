// Distance between grains. Smaller ones blur into the letter on the screen.
const GRAIN = 2;
// Behind the front, in px of text: grains grow, then the letter replaces them.
const GROW = 26;
const MELT_FROM = 48;
const MELT_TO = 82;
// Pixels looked at per px of text to find out where a letter is.
const SAMPLES = 4;
const COLORS = ["--s-live-1", "--s-live-2", "--s-live-3"];

interface Grain {
  x: number;
  y: number;
  radius: number;
}

const smooth = (t: number) => {
  const x = Math.min(1, Math.max(0, t));
  return x * x * (3 - 2 * x);
};

/** The grains that make up the text, on an even grid. */
const grainsOf = (
  text: string,
  font: string,
  baseline: number,
  width: number,
  height: number,
): Grain[] => {
  const canvas = document.createElement("canvas");
  canvas.width = Math.ceil(width * SAMPLES);
  canvas.height = Math.ceil(height * SAMPLES);
  const context = canvas.getContext("2d", { willReadFrequently: true });
  if (!context || !canvas.width || !canvas.height) return [];
  context.scale(SAMPLES, SAMPLES);
  context.font = font;
  context.fillText(text, 0, baseline);
  const { data } = context.getImageData(0, 0, canvas.width, canvas.height);
  const cell = GRAIN * SAMPLES;
  const grains: Grain[] = [];
  for (let top = 0; top + cell <= canvas.height; top += cell) {
    for (let left = 0; left < canvas.width; left += cell) {
      let ink = 0;
      for (let y = top; y < top + cell; y++)
        for (let x = left; x < Math.min(left + cell, canvas.width); x++)
          ink += data[(y * canvas.width + x) * 4 + 3];
      const cover = ink / (255 * cell * cell);
      if (cover < 0.15) continue;
      grains.push({
        x: left / SAMPLES + GRAIN / 2,
        y: top / SAMPLES + GRAIN / 2,
        radius: GRAIN * 0.5 * Math.min(1, Math.sqrt(cover * 1.3)),
      });
    }
  }
  return grains;
};

/**
 * Lets the letters of `text` gather from fine sand, left to right, drawn on the
 * canvas over them. `start` is when the first grain shows, `speed` is in px/ms.
 */
export const gatherFromSand = (
  text: HTMLElement,
  canvas: HTMLCanvasElement,
  start: number,
  speed: number,
) => {
  const context = canvas.getContext("2d");
  const width = text.offsetWidth;
  const height = text.offsetHeight;
  if (!context || !width) return;
  const style = getComputedStyle(text);
  const font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
  context.font = font;
  const { fontBoundingBoxAscent: ascent, fontBoundingBoxDescent: descent } =
    context.measureText("x");
  const baseline =
    (parseFloat(style.lineHeight) - ascent - descent) / 2 + ascent;
  const grains = grainsOf(
    text.textContent ?? "",
    font,
    baseline,
    width,
    height,
  );
  const colors = COLORS.map((name) => style.getPropertyValue(name).trim());
  const scale = window.devicePixelRatio || 1;
  canvas.width = Math.ceil(width * scale);
  canvas.height = Math.ceil(height * scale);
  canvas.style.width = `${canvas.width / scale}px`;
  canvas.style.height = `${canvas.height / scale}px`;

  const show = (mask: string) => {
    text.style.setProperty("-webkit-mask-image", mask);
    text.style.setProperty("mask-image", mask);
  };
  const draw = (now: number) => {
    if (!text.isConnected) return;
    const front = (now - start) * speed;
    if (front - MELT_TO >= width) {
      show("");
      canvas.width = 0;
      return;
    }
    const done = front - MELT_TO;
    const melting = front - MELT_FROM;
    show(`linear-gradient(to right, #000 ${done}px, transparent ${melting}px)`);
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.clearRect(0, 0, width + 1, height + 1);
    const fill = context.createLinearGradient(melting, 0, front, 0);
    colors.forEach((color, i) =>
      fill.addColorStop(i / (colors.length - 1), color),
    );
    context.fillStyle = fill;
    context.beginPath();
    for (const { x, y, radius } of grains) {
      const behind = front - x;
      const size =
        radius *
        smooth(behind / GROW) *
        (1 - smooth((behind - MELT_FROM) / (MELT_TO - MELT_FROM)));
      if (size < 0.05) continue;
      context.moveTo(x + size, y);
      context.arc(x, y, size, 0, 2 * Math.PI);
    }
    context.fill();
    requestAnimationFrame(draw);
  };
  draw(performance.now());
};
