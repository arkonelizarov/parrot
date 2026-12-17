/** No new bytes for this long: say so instead of showing a frozen number. */
export const STALL_AFTER_MS = 8000;

interface Seen {
  bytes: number;
  since: number;
}

interface Download {
  downloaded: number;
  total: number;
}

/**
 * Which downloads have stopped receiving data. Judged by the bytes, not by the
 * backend's errors: a connection can hang for half a minute before it fails,
 * and the backend then retries without a word. Call it about once a second.
 */
export const makeStallWatch = () => {
  const seen = new Map<string, Seen>();

  return (
    downloads: Record<string, Download | undefined>,
    now: number,
  ): string[] => {
    for (const id of seen.keys()) if (!(id in downloads)) seen.delete(id);

    return Object.entries(downloads).flatMap(([id, download]) => {
      const bytes = download?.downloaded ?? 0;
      const last = seen.get(id);
      if (!last || last.bytes !== bytes) {
        seen.set(id, { bytes, since: now });
        return [];
      }
      // All there: it's being checked or unpacked, not waiting for data.
      const complete =
        !!download && download.total > 0 && bytes >= download.total;
      return !complete && now - last.since >= STALL_AFTER_MS ? [id] : [];
    });
  };
};
