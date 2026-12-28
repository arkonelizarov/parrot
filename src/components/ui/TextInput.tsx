import React from "react";

/** A line to type a word in, which nothing corrects on the way. */
export const TextInput: React.FC<
  Omit<React.InputHTMLAttributes<HTMLInputElement>, "onChange"> & {
    onChange: (value: string) => void;
  }
> = ({ onChange, className = "", ...props }) => (
  <input
    type="text"
    autoComplete="off"
    autoCorrect="off"
    autoCapitalize="off"
    spellCheck={false}
    onChange={(event) => onChange(event.target.value)}
    className={`h-[28px] min-w-0 flex-1 select-text rounded-[7px] border border-line bg-background px-[9px] text-sm placeholder:text-ink-2 focus:border-logo-primary focus:outline-none focus:ring-1 focus:ring-logo-primary ${className}`}
    {...props}
  />
);
