import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, events, type HistoryStats as Stats } from "@/bindings";
import { formatSize } from "@/lib/utils/format";

/** How many dictations History keeps, and how much room they take. */
export const HistoryStats: React.FC = () => {
  const { t, i18n } = useTranslation();
  const [stats, setStats] = useState<Stats | null>(null);

  useEffect(() => {
    const read = () =>
      void commands
        .getHistoryStats()
        .then((result) => result.status === "ok" && setStats(result.data))
        .catch((error) => console.warn("Failed to read history stats:", error));
    read();
    const unlisten = events.historyUpdatePayload.listen(read);
    return () => {
      void unlisten.then((off) => off());
    };
  }, []);

  if (!stats) return <span />;
  return (
    <span>
      {t("app.stats", {
        count: stats.count,
        size: formatSize(stats.bytes, i18n.language),
      })}
    </span>
  );
};
