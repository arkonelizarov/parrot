import React, { useEffect, useState } from "react";
import { platform } from "@tauri-apps/plugin-os";
import { Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { commands, type Result } from "@/bindings";
import { Button } from "@/components/ui/Button";
import { IconButton } from "@/components/ui/IconButton";

const ERRORS: Record<string, string> = {
  offline: "app.dictionary.popular.failed",
  wrong: "app.dictionary.popular.wrong",
};

/** The list of well-known names from GitHub, downloaded only when the user clicks. */
export const PopularNames: React.FC = () => {
  const { t } = useTranslation();
  const [count, setCount] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    commands
      .countPopularNames()
      .then(setCount)
      .catch((e) => console.error("Failed to count the popular names:", e));
  }, []);

  const change = async (
    result: Promise<Result<number | null, string>>,
  ): Promise<void> => {
    setBusy(true);
    setError(null);
    try {
      const changed = await result;
      if (changed.status === "ok") setCount(changed.data ?? 0);
      else setError(ERRORS[changed.error] ?? "app.dictionary.popular.notSaved");
    } catch (e) {
      console.error("Failed to change the popular names:", e);
      setError("app.dictionary.popular.notSaved");
    }
    setBusy(false);
  };

  // Its signature can only be checked there.
  if (count === null || platform() !== "macos") return null;
  const note = count
    ? "app.dictionary.popular.on"
    : "app.dictionary.popular.off";
  return (
    <section className="mb-[14px] flex min-h-[52px] items-center justify-between gap-4 rounded-[10px] border border-line bg-card px-[14px] py-[8px]">
      <div className="min-w-0">
        <h2 className="text-sm">{t("app.dictionary.popular.title")}</h2>
        <p
          role="status"
          className={`text-xs leading-[1.4] ${error ? "text-error" : "text-ink-2"}`}
        >
          {t(error ?? note, { count })}
        </p>
      </div>
      {count ? (
        <span className="-me-1.5 flex shrink-0">
          <IconButton
            label={t("app.dictionary.popular.remove")}
            onClick={() => {
              if (!busy) void change(commands.removePopularNames());
            }}
          >
            <Trash2 size={15} />
          </IconButton>
        </span>
      ) : (
        <Button
          variant="secondary"
          className="shrink-0"
          disabled={busy}
          onClick={() => void change(commands.downloadPopularNames())}
        >
          {t(
            busy
              ? "app.dictionary.popular.downloading"
              : "app.dictionary.popular.download",
          )}
        </Button>
      )}
    </section>
  );
};
