import React from "react";
import AppIcon from "../icons/AppIcon";

interface MascotProps {
  /** Height in px. */
  size: number;
  /** Nod once on arrival, or bounce (re-key it to play again). */
  animation?: "wave" | "slap" | null;
}

/** Say's app icon as the guide in onboarding, optionally animated. */
export const Mascot: React.FC<MascotProps> = ({ size, animation = null }) => (
  <span
    className={`block select-none ${animation === "wave" ? "animate-wave" : animation === "slap" ? "animate-slap" : ""}`}
  >
    <AppIcon size={size} className="block" />
  </span>
);
