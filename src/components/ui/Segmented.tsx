import React from "react";

interface SegmentedProps<T extends string> {
  options: { value: T; label: string }[];
  value: T;
  onChange: (value: T) => void;
  /** Names the group for assistive tech. */
  ariaLabel: string;
}

/** A few choices side by side, one of them on. */
export const Segmented = <T extends string>({
  options,
  value,
  onChange,
  ariaLabel,
}: SegmentedProps<T>) => (
  <div
    role="group"
    aria-label={ariaLabel}
    className="inline-flex gap-[2px] rounded-[8px] bg-line p-[2px]"
  >
    {options.map((option) => {
      const on = option.value === value;
      return (
        <button
          key={option.value}
          type="button"
          aria-pressed={on}
          onClick={() => onChange(option.value)}
          className={`h-[24px] cursor-default rounded-[6px] px-[12px] text-small focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary ${
            on ? "bg-card font-medium shadow-sm" : "text-ink-2 hover:text-text"
          }`}
        >
          {option.label}
        </button>
      );
    })}
  </div>
);
