import React from "react";
import { InfoTooltip } from "./InfoTooltip";

interface SettingContainerProps {
  title: string;
  description: string;
  children: React.ReactNode;
  descriptionMode?: "inline" | "tooltip";
  grouped?: boolean;
  layout?: "horizontal" | "stacked";
  disabled?: boolean;
  tooltipPosition?: "top" | "bottom";
  /** Horizontal only: the control takes the row's free width, for content that fits itself to it. */
  grow?: boolean;
}

export const SettingContainer: React.FC<SettingContainerProps> = ({
  title,
  description,
  children,
  descriptionMode = "tooltip",
  grouped = false,
  layout = "horizontal",
  disabled = false,
  tooltipPosition = "top",
  grow = false,
}) => {
  // Quiet until the row is hovered or the icon has focus.
  const info = (
    <span className="opacity-0 transition-opacity group-hover/row:opacity-100 focus-within:opacity-100">
      <InfoTooltip
        text={description}
        placement={tooltipPosition === "bottom" ? "below" : "above"}
      />
    </span>
  );

  const containerClasses = grouped
    ? "px-[14px] py-[8px]"
    : "px-[14px] py-[8px] rounded-lg border border-line";

  if (layout === "stacked") {
    if (descriptionMode === "tooltip") {
      return (
        <div data-setting-row className={`group/row ${containerClasses}`}>
          <div className="flex items-center gap-2 mb-2">
            <h3 className={`text-sm ${disabled ? "opacity-50" : ""}`}>
              {title}
            </h3>
            {info}
          </div>
          <div className="w-full">{children}</div>
        </div>
      );
    }

    return (
      <div data-setting-row className={`group/row ${containerClasses}`}>
        <div className="mb-2">
          <h3 className={`text-sm ${disabled ? "opacity-50" : ""}`}>{title}</h3>
          <p className={`text-sm ${disabled ? "opacity-50" : ""}`}>
            {description}
          </p>
        </div>
        <div className="w-full">{children}</div>
      </div>
    );
  }

  // Horizontal layout (default)
  const horizontalContainerClasses = `${
    grouped
      ? "flex items-center justify-between min-h-[42px] px-[14px] py-[6px]"
      : "flex items-center justify-between min-h-[42px] px-[14px] py-[6px] rounded-lg border border-line"
  }${grow ? " gap-4" : ""}`;
  const titleClasses = grow ? "max-w-2/3 shrink-0" : "min-w-0 max-w-2/3";
  const controlClasses = grow
    ? "relative flex min-w-0 flex-1 justify-end"
    : "relative";

  if (descriptionMode === "tooltip") {
    return (
      <div
        data-setting-row
        className={`group/row ${horizontalContainerClasses}`}
      >
        <div className={titleClasses}>
          <div className="flex items-center gap-2">
            <h3 className={`text-sm ${disabled ? "opacity-50" : ""}`}>
              {title}
            </h3>
            {info}
          </div>
        </div>
        <div className={controlClasses}>{children}</div>
      </div>
    );
  }

  return (
    <div data-setting-row className={`group/row ${horizontalContainerClasses}`}>
      <div className={titleClasses}>
        <h3 className={`text-sm ${disabled ? "opacity-50" : ""}`}>{title}</h3>
        <p className={`text-sm ${disabled ? "opacity-50" : ""}`}>
          {description}
        </p>
      </div>
      <div className={controlClasses}>{children}</div>
    </div>
  );
};
