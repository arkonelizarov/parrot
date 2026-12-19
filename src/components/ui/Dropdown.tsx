import React, { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

export interface DropdownOption {
  value: string;
  label: React.ReactNode;
  description?: string;
  disabled?: boolean;
}

interface DropdownProps {
  options: DropdownOption[];
  /** What is being chosen, for VoiceOver. */
  label: string;
  className?: string;
  menuClassName?: string;
  selectedValue: string | null;
  onSelect: (value: string) => void;
  placeholder?: string;
  disabled?: boolean;
  onOpen?: () => void;
  /** Where the menu opens: below the button (default), or above it. */
  placement?: "below" | "above";
  /** "row": plain text at the end of a settings row. "field": a boxed field that fills its place. */
  look?: "row" | "field";
}

export const Dropdown: React.FC<DropdownProps> = ({
  options,
  label,
  selectedValue,
  onSelect,
  className = "",
  menuClassName,
  placeholder = "Select an option...",
  disabled = false,
  onOpen,
  placement = "below",
  look = "row",
}) => {
  const { t } = useTranslation();
  const id = useId();
  const [isOpen, setIsOpen] = useState(false);
  const dropdownRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const handleClickOutside = (event: MouseEvent) => {
      if (
        dropdownRef.current &&
        !dropdownRef.current.contains(event.target as Node)
      ) {
        setIsOpen(false);
      }
    };
    document.addEventListener("mousedown", handleClickOutside);
    return () => document.removeEventListener("mousedown", handleClickOutside);
  }, []);

  const selectedOption = options.find(
    (option) => option.value === selectedValue,
  );

  const handleSelect = (value: string) => {
    onSelect(value);
    setIsOpen(false);
    triggerRef.current?.focus();
  };

  const handleToggle = () => {
    if (disabled) return;
    if (!isOpen) onOpen?.();
    // WebKit doesn't focus a clicked button, and the arrow keys need it.
    triggerRef.current?.focus();
    setIsOpen(!isOpen);
  };

  const handleKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      if (disabled) return;
      event.preventDefault();
      if (!isOpen) {
        handleToggle();
        return;
      }
      const items = [
        ...(menuRef.current?.querySelectorAll<HTMLButtonElement>(
          "button:not(:disabled)",
        ) ?? []),
      ];
      if (!items.length) return;
      const at = items.indexOf(document.activeElement as HTMLButtonElement);
      const step = event.key === "ArrowDown" ? 1 : -1;
      const next = at < 0 ? (step > 0 ? 0 : items.length - 1) : at + step;
      items[(next + items.length) % items.length].focus();
      return;
    }
    if (event.key !== "Escape" || !isOpen || disabled) return;
    event.preventDefault();
    event.stopPropagation();
    setIsOpen(false);
    triggerRef.current?.focus();
  };

  return (
    <div
      className={`relative ${look === "row" ? "-me-2" : ""} ${className}`}
      ref={dropdownRef}
      onKeyDown={handleKeyDown}
    >
      <button
        type="button"
        ref={triggerRef}
        className={`min-h-[24px] px-2 py-[4px] text-sm border rounded-[7px] w-full text-start grid grid-cols-[1fr_auto] gap-[6px] items-center focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary ${
          look === "field"
            ? "min-w-[200px] bg-card border-line"
            : `max-w-[300px] border-transparent text-ink-2 ${isOpen ? "bg-wash" : ""}`
        } ${
          disabled
            ? "opacity-50 cursor-not-allowed"
            : look === "field"
              ? "cursor-pointer hover:border-line-strong"
              : "cursor-pointer hover:bg-wash hover:text-text"
        }`}
        onClick={handleToggle}
        disabled={disabled}
        aria-expanded={isOpen}
        aria-labelledby={`${id}-label ${id}-value`}
      >
        <span id={`${id}-label`} className="sr-only">
          {label}
        </span>
        <span id={`${id}-value`} className="truncate">
          {selectedOption?.label || placeholder}
        </span>
        <svg
          className="h-[14px] w-[14px] text-ink-3"
          aria-hidden="true"
          fill="none"
          stroke="currentColor"
          viewBox="0 0 24 24"
        >
          <path
            strokeLinecap="round"
            strokeLinejoin="round"
            strokeWidth={2}
            d="M8 9l4-4 4 4M8 15l4 4 4-4"
          />
        </svg>
      </button>
      {isOpen && !disabled && (
        <div
          ref={menuRef}
          className={`absolute ${placement === "above" ? "bottom-full mb-1" : "top-full mt-1"} bg-card border border-line rounded-[10px] shadow-lg z-50 max-h-60 overflow-y-auto p-1 ${
            menuClassName ??
            (look === "field"
              ? "left-0 right-0"
              : "end-0 w-max min-w-full max-w-[320px]")
          }`}
        >
          {options.length === 0 ? (
            <div className="px-2 py-1.5 text-sm text-ink-2">
              {t("common.noOptionsFound")}
            </div>
          ) : (
            options.map((option) => {
              const isChosen = selectedValue === option.value;
              return (
                <button
                  key={option.value}
                  type="button"
                  className={`flex w-full items-center gap-2 rounded-md px-2 text-sm text-start transition-colors duration-150 ${
                    option.description ? "py-2" : "py-1.5"
                  } ${isChosen ? "bg-wash" : "hover:bg-wash"} focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-logo-primary ${
                    option.disabled ? "opacity-50 cursor-not-allowed" : ""
                  }`}
                  aria-pressed={isChosen}
                  onClick={() => handleSelect(option.value)}
                  disabled={option.disabled}
                >
                  <span className="min-w-0 flex-1">
                    <span
                      className={`block whitespace-normal break-words ${
                        isChosen ? "font-medium" : ""
                      }`}
                    >
                      {option.label}
                    </span>
                    {option.description && (
                      <span className="mt-0.5 block whitespace-normal text-xs font-normal leading-snug text-ink-2">
                        {option.description}
                      </span>
                    )}
                  </span>
                  {isChosen && (
                    <svg
                      width="16"
                      height="16"
                      viewBox="0 0 24 24"
                      fill="none"
                      stroke="currentColor"
                      strokeWidth={2.2}
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      aria-hidden="true"
                      className="shrink-0 text-ink-2"
                    >
                      <path d="M5 12.5l4.5 4.5L19 7.5" />
                    </svg>
                  )}
                </button>
              );
            })
          )}
        </div>
      )}
    </div>
  );
};
