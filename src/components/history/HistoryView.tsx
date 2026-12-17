import React, {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Check, Copy, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { commands, events, type HistoryEntry } from "@/bindings";
import { notify } from "@/stores/noticeStore";
import { formatDateTime } from "@/utils/dateFormat";

const PAGE_SIZE = 30;

const IconButton: React.FC<{
  label: string;
  onClick: () => void;
  children: React.ReactNode;
}> = ({ label, onClick, children }) => (
  <button
    type="button"
    onClick={onClick}
    aria-label={label}
    title={label}
    className="cursor-pointer rounded-md p-1.5 text-ink-3 transition-colors hover:text-text focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
  >
    {children}
  </button>
);

const Entry: React.FC<{ entry: HistoryEntry; onDelete: () => void }> = ({
  entry,
  onDelete,
}) => {
  const { t, i18n } = useTranslation();
  const [copied, setCopied] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [overflows, setOverflows] = useState(false);
  const textRef = useRef<HTMLParagraphElement>(null);
  // What was typed: the AI's version, if it made one.
  const text = (entry.post_processed_text || entry.transcription_text).trim();

  // Offer "Show more" only when the folded text is actually cut off.
  useLayoutEffect(() => {
    const el = textRef.current;
    if (!el || expanded) return;
    const measure = () => setOverflows(el.scrollHeight > el.clientHeight + 1);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [expanded, text]);

  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 2000);
    return () => clearTimeout(timer);
  }, [copied]);

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
    } catch (error) {
      console.error("Failed to copy to clipboard:", error);
      notify({ title: t("app.history.copyError") });
    }
  };

  return (
    <li className="px-[14px] py-[10px]">
      <div className="flex items-center justify-between">
        <span className="text-xs text-ink-2">
          {formatDateTime(String(entry.timestamp), i18n.language)}
        </span>
        <span className="-me-1.5 flex">
          {text && (
            <IconButton
              label={t(copied ? "app.history.copied" : "app.history.copy")}
              onClick={copy}
            >
              {copied ? <Check size={15} /> : <Copy size={15} />}
            </IconButton>
          )}
          <IconButton label={t("app.history.delete")} onClick={onDelete}>
            <Trash2 size={15} />
          </IconButton>
        </span>
      </div>
      <p
        ref={textRef}
        className={`text-sm leading-[1.5] ${expanded ? "" : "line-clamp-4"} ${
          text
            ? "cursor-text select-text whitespace-pre-wrap break-words"
            : "text-ink-3"
        }`}
      >
        {text || t("app.history.noText")}
      </p>
      {text && (expanded || overflows) && (
        <button
          type="button"
          onClick={() => setExpanded(!expanded)}
          className="cursor-pointer text-xs font-medium text-ink-2 hover:text-text"
        >
          {t(expanded ? "app.history.less" : "app.history.more")}
        </button>
      )}
    </li>
  );
};

/** What was dictated, newest first: copy it or delete it. */
export const HistoryView: React.FC = () => {
  const { t } = useTranslation();
  const [entries, setEntries] = useState<HistoryEntry[] | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const sentinelRef = useRef<HTMLDivElement>(null);
  const lastId = entries?.[entries.length - 1]?.id;

  const load = useCallback(async (after: number | null) => {
    try {
      const result = await commands.getHistoryEntries(after, PAGE_SIZE);
      if (result.status !== "ok") throw new Error(String(result.error));
      const { entries: page, has_more } = result.data;
      setEntries((prev) => {
        if (after === null || !prev) return page;
        const known = new Set(prev.map((e) => e.id));
        return [...prev, ...page.filter((e) => !known.has(e.id))];
      });
      setHasMore(has_more);
    } catch (error) {
      console.error("Failed to load history entries:", error);
      setEntries((prev) => prev ?? []);
      setHasMore(false);
    }
  }, []);

  useEffect(() => {
    void load(null);
    const unlisten = events.historyUpdatePayload.listen(({ payload }) => {
      // Deletions are applied here already.
      if (payload.action !== "added" && payload.action !== "updated") return;
      const { entry } = payload;
      setEntries((prev) => {
        if (!prev) return prev;
        return prev.some((e) => e.id === entry.id)
          ? prev.map((e) => (e.id === entry.id ? entry : e))
          : payload.action === "added"
            ? [entry, ...prev]
            : prev;
      });
    });
    return () => {
      void unlisten.then((off) => off());
    };
  }, [load]);

  // The next page, when the end of the list comes into view.
  useEffect(() => {
    const sentinel = sentinelRef.current;
    if (!sentinel || !hasMore || lastId === undefined) return;
    const observer = new IntersectionObserver(([seen]) => {
      if (seen.isIntersecting) void load(lastId);
    });
    observer.observe(sentinel);
    return () => observer.disconnect();
  }, [hasMore, lastId, load]);

  const remove = async (id: number) => {
    setEntries((prev) => prev && prev.filter((e) => e.id !== id));
    try {
      const result = await commands.deleteHistoryEntry(id);
      if (result.status !== "ok") throw new Error(String(result.error));
    } catch (error) {
      console.error("Failed to delete entry:", error);
      notify({ title: t("app.history.deleteError") });
      void load(null);
    }
  };

  if (!entries) return null;
  if (!entries.length)
    return (
      <p className="py-[120px] text-center text-sm text-ink-2">
        {t("app.history.empty")}
      </p>
    );

  return (
    <>
      <ul className="divide-y divide-line rounded-[10px] border border-line bg-card">
        {entries.map((entry) => (
          <Entry
            key={entry.id}
            entry={entry}
            onDelete={() => void remove(entry.id)}
          />
        ))}
      </ul>
      <div ref={sentinelRef} className="h-px" />
    </>
  );
};
