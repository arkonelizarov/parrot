import React from "react";

/** One setting: its name, and its control at the end. */
export const Row: React.FC<{
  label: string;
  children: React.ReactNode;
  /** A line under both. */
  below?: React.ReactNode;
}> = ({ label, children, below }) => (
  <div className="px-[14px] py-[6px]">
    <div className="flex min-h-[32px] items-center justify-between gap-4">
      <span className="shrink-0 text-sm">{label}</span>
      <div className="flex min-w-0 justify-end">{children}</div>
    </div>
    {below}
  </div>
);
