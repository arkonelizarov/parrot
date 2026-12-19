import React from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/Button";
import { ProgressLine } from "@/components/shared/ProgressLine";
import { cancelPick, pickModel, useModelChoice } from "@/lib/models/offered";
import { formatSize } from "@/lib/utils/format";

/** The picked model's download, or a way to start it. Nothing once it's ready. */
export const ModelProgress: React.FC<{ canCancel?: boolean }> = ({
  canCancel = false,
}) => {
  const { t, i18n } = useTranslation();
  const { id, download, loading } = useModelChoice();

  if (loading || download.state === "ready") return null;

  if (download.state === "none" || download.state === "failed")
    return (
      <div className="flex items-center justify-between gap-3 pb-[4px] text-xs text-ink-2">
        {t("app.model.missing")}
        <Button size="sm" onClick={() => void pickModel(id)}>
          {t("app.model.download")}
        </Button>
      </div>
    );

  const checking = download.state === "checking";
  const stalled = !checking && download.stalled;
  const progress = checking ? 1 : download.progress;
  const status = checking
    ? t("app.model.checking")
    : stalled
      ? t("app.model.waiting")
      : download.total > 0
        ? t("app.model.progress", {
            done: formatSize(download.downloaded, i18n.language),
            total: formatSize(download.total, i18n.language),
          })
        : t("app.model.connecting");

  return (
    <div className="pb-[6px]">
      <ProgressLine
        value={progress}
        busy={checking || stalled}
        className="h-[4px]"
      />
      <div className="mt-[4px] flex items-center justify-between gap-3 text-xs tabular-nums text-ink-2">
        <span>{status}</span>
        {canCancel && !checking && (
          <button
            type="button"
            onClick={() => cancelPick(id)}
            className="-my-[4px] inline-flex min-h-[24px] cursor-pointer items-center rounded-sm hover:text-text focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
          >
            {t("app.model.cancel")}
          </button>
        )}
      </div>
    </div>
  );
};
