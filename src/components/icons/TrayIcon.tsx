import React, { useId } from "react";
import { SAY_BOX, SAY_PATH } from "./sayPath";

/** The menu bar badge, as scripts/icons.swift draws it; uses currentColor like a macOS template image. */
type TrayIconState = "idle" | "recording" | "transcribing";

const SCALE = 16 / SAY_BOX.width;
const LETTERS = `translate(${10.5 - (SAY_BOX.x + SAY_BOX.width * 0.49) * SCALE} ${
  7 - (SAY_BOX.y / 2) * SCALE
}) scale(${SCALE})`;

const TrayIcon: React.FC<{
  state: TrayIconState;
  /** Height; the badge is half as wide again. */
  size: number | string;
}> = ({ state, size }) => {
  const mask = useId();
  return (
    <svg
      height={size}
      viewBox="0 0 21 14"
      className="shrink-0"
      xmlns="http://www.w3.org/2000/svg"
      aria-hidden="true"
    >
      {state === "recording" ? (
        <>
          <mask id={mask}>
            <rect width="21" height="14" rx="4" fill="#fff" />
            <path d={SAY_PATH} transform={LETTERS} fill="#000" />
          </mask>
          <rect
            width="21"
            height="14"
            rx="4"
            fill="currentColor"
            mask={`url(#${mask})`}
          />
        </>
      ) : (
        <>
          <rect
            x="0.5"
            y="0.5"
            width="20"
            height="13"
            rx="3.5"
            fill="none"
            stroke="currentColor"
          />
          {state === "idle" ? (
            <path d={SAY_PATH} transform={LETTERS} fill="currentColor" />
          ) : (
            [5.5, 10.5, 15.5].map((x) => (
              <circle key={x} cx={x} cy="7" r="1.25" fill="currentColor" />
            ))
          )}
        </>
      )}
    </svg>
  );
};

export default TrayIcon;
