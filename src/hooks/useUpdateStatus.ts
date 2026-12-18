import { useEffect, useState } from "react";
import { commands, events, type UpdateStatus } from "@/bindings";

/** The newer Parrot, if there is one, and what is being done about updates. */
export const useUpdateStatus = (): UpdateStatus | null => {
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

  return status;
};
