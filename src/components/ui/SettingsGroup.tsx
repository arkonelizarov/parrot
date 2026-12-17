import React from "react";

interface SettingsGroupProps {
  title?: string;
  description?: string;
  children: React.ReactNode;
  /** A note under the group. */
  footer?: React.ReactNode;
}

export const SettingsGroup: React.FC<SettingsGroupProps> = ({
  title,
  description,
  children,
  footer,
}) => {
  return (
    <div className="space-y-2">
      {title && (
        <div className="px-1">
          <h2 className="text-sm font-semibold text-text">{title}</h2>
          {description && <p className="text-xs text-ink-2">{description}</p>}
        </div>
      )}
      <div className="bg-card border border-line rounded-[10px] overflow-visible">
        <div className="divide-y divide-line">{children}</div>
      </div>
      {footer && <p className="px-1 text-xs text-ink-2">{footer}</p>}
    </div>
  );
};
