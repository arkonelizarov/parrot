import { useEffect } from "react";
import { commands } from "@/bindings";

/** Keeps an update from restarting Parrot while something typed isn't saved. */
export const useUnsavedInput = (unsaved: boolean) => {
  useEffect(() => {
    if (!unsaved) return;
    const tell = (value: boolean) =>
      void commands
        .setUnsavedInput(value)
        .catch((e) => console.warn("Failed to hold back an update:", e));
    tell(true);
    return () => tell(false);
  }, [unsaved]);
};
