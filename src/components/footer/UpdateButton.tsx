import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, events, type UpdateStatus } from "@/bindings";

/** Offers a newer Parrot. One click installs it and starts Parrot again. */
export const UpdateButton: React.FC = () => {
  const { t } = useTranslation();
  const [status, setStatus] = useState<UpdateStatus | null>(null);

  useEffect(() => {
    let live = true;
    const unlisten = events.updateStatus.listen((e) => setStatus(e.payload));
    unlisten
      .then(() => commands.getUpdateStatus())
      .then((now) => live && setStatus(now))
      .catch((e) => console.warn("Failed to read the update status:", e));
    return () => {
      live = false;
      void unlisten.then((stop) => stop());
    };
  }, []);

  if (status?.installing) return <span>{t("app.update.installing")}</span>;
  if (!status?.version) return null;
  return (
    <button
      type="button"
      onClick={() => void commands.installUpdate()}
      className="cursor-pointer whitespace-nowrap rounded-sm font-medium text-logo-primary hover:underline focus:outline-none focus-visible:ring-1 focus-visible:ring-logo-primary"
    >
      {t("app.update.install", { version: status.version })}
    </button>
  );
};
