import React from "react";
import { PARROT_BOX, PARROT_PATH } from "./parrotPath";

// The icon's 824 body and parrot, as scripts/icons.swift draws them.
const SIZE = 824;
const SCALE = 500 / PARROT_BOX.height;
const X = SIZE / 2 - (PARROT_BOX.x + PARROT_BOX.width / 2) * SCALE;
const Y = SIZE / 2 - (PARROT_BOX.y + PARROT_BOX.height / 2) * SCALE;

/** Parrot's app icon, without the margin macOS wants around it. */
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
      d={PARROT_PATH}
      fillRule="evenodd"
      transform={`translate(${X} ${Y}) scale(${SCALE})`}
      fill="var(--color-brand-ink)"
    />
  </svg>
);

export default AppIcon;
