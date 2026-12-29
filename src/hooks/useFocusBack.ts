import { useCallback, useLayoutEffect, useRef } from "react";

/** Gives the keyboard back to the button that opened something once that is
    closed: with nowhere to go, it would start over at the top of the window.
    `open` says which one it was. */
export const useFocusBack = <Name extends string>(open: Name | null) => {
  const buttons = useRef(new Map<Name, HTMLButtonElement>());
  const before = useRef(open);

  useLayoutEffect(() => {
    const closed = before.current;
    before.current = open;
    if (!closed || open) return;
    // Unless the user has gone on to something else.
    if (document.activeElement && document.activeElement !== document.body)
      return;
    buttons.current.get(closed)?.focus();
  }, [open]);

  return useCallback(
    (name: Name) => (button: HTMLButtonElement | null) => {
      if (button) buttons.current.set(name, button);
      else buttons.current.delete(name);
    },
    [],
  );
};
