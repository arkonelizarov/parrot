import React from "react";
import { useTranslation } from "react-i18next";

/** With more room to click than the text takes. */
export const textButton =
  "-my-[4px] inline-flex min-h-[24px] cursor-pointer items-center rounded-[3px] text-[13px] focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary";

/** Asks before something is gone for good. */
export const ConfirmDelete: React.FC<{
  question: string;
  onNo: () => void;
  onYes: () => void;
}> = ({ question, onNo, onYes }) => {
  const { t } = useTranslation();
  return (
    <div
      role="alertdialog"
      aria-label={question}
      className="flex flex-1 items-center justify-between gap-4"
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key === "Escape") onNo();
      }}
    >
      <span className="text-[13px]">{question}</span>
      <span className="flex shrink-0 gap-4">
        <button
          type="button"
          autoFocus
          onClick={onNo}
          className={`${textButton} text-ink-2 hover:text-text`}
        >
          {t("app.history.deleteAllNo")}
        </button>
        <button
          type="button"
          onClick={onYes}
          className={`${textButton} text-error hover:underline`}
        >
          {t("app.history.deleteAllYes")}
        </button>
      </span>
    </div>
  );
};
