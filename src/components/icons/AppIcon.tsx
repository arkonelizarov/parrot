import React from "react";
import { SAY_BOX, SAY_PATH } from "./sayPath";

// The icon's 824 body and lettering, as scripts/icons.swift draws them.
const SIZE = 824;
const SCALE = (SIZE - 2 * 122) / SAY_BOX.width;
const X = SIZE / 2 - (SAY_BOX.x + SAY_BOX.width * 0.49) * SCALE;
const Y = SIZE / 2 - (SAY_BOX.y / 2) * SCALE;

/** Say's app icon, without the margin macOS wants around it. */
const AppIcon: React.FC<{ size: number; className?: string }> = ({
  size,
  className,
}) => (
  <svg
    width={size}
    height={size}
    viewBox={`0 0 ${SIZE} ${SIZE}`}
    className={className}
    xmlns="http://www.w3.org/2000/svg"
    aria-hidden="true"
  >
    <rect width={SIZE} height={SIZE} rx="185" fill="var(--color-brand)" />
    <path
      d={SAY_PATH}
      transform={`translate(${X} ${Y}) scale(${SCALE})`}
      fill="var(--color-brand-ink)"
    />
  </svg>
);

export default AppIcon;
