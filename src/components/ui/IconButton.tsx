import React from "react";

/** A small picture to click, named for assistive tech and on hover. */
export const IconButton: React.FC<{
  label: string;
  onClick: () => void;
  children: React.ReactNode;
  buttonRef?: React.Ref<HTMLButtonElement>;
}> = ({ label, onClick, children, buttonRef }) => (
  <button
    ref={buttonRef}
    type="button"
    onClick={onClick}
    aria-label={label}
    title={label}
    className="cursor-pointer rounded-md p-1.5 text-ink-3 transition-colors hover:text-text focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
  >
    {children}
  </button>
);
