import React, {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { Check, Copy, Folder, Pause, Play, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { commands, events, type HistoryEntry } from "@/bindings";
import { Dropdown } from "@/components/ui/Dropdown";
import { useSettings } from "@/hooks/useSettings";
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

/** How long History keeps recordings: a number of them, or a time. */
const COUNTS = [50, 100, 1000];
const PERIODS = [
  ["day_1", "day1"],
  ["days_3", "days3"],
  ["week_1", "week1"],
  ["weeks_2", "weeks2"],
  ["month_1", "month1"],
  ["months_3", "months3"],
  ["never", "forever"],
] as const;

const Keep: React.FC = () => {
  const { t, i18n } = useTranslation();
  const { getSetting, updateSetting } = useSettings();
  const period = getSetting("recording_retention_period") ?? "preserve_limit";
  const limit = getSetting("history_limit") ?? 1000;
  const counts = COUNTS.includes(limit)
    ? COUNTS
    : [...COUNTS, limit].sort((a, b) => a - b);
  const selected = period === "preserve_limit" ? `count:${limit}` : period;

  const pick = async (value: string) => {
    if (value.startsWith("count:")) {
      await updateSetting("history_limit", Number(value.slice(6)));
      await updateSetting("recording_retention_period", "preserve_limit");
    } else {
      await updateSetting(
        "recording_retention_period",
        value as (typeof PERIODS)[number][0],
      );
    }
  };

  return (
    <div className="flex min-h-[32px] items-center justify-between gap-4 px-[14px] py-[6px]">
      <span className="text-sm">{t("app.history.keep")}</span>
      <Dropdown
        selectedValue={selected}
        onSelect={(value) => void pick(value)}
        options={[
          ...counts.map((n) => ({
            value: `count:${n}`,
            label: t("app.history.last", {
              n: n.toLocaleString(i18n.language),
            }),
          })),
          ...PERIODS.map(([value, key]) => ({
            value,
            label: t(`app.history.${key}`),
          })),
        ]}
      />
    </div>
  );
};

const textButton =
  "cursor-pointer rounded-[3px] text-[13px] focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary";

/** What History keeps, where the recordings are, and deleting them all. */
const Header: React.FC<{ count: number | null; onDeleteAll: () => void }> = ({
  count,
  onDeleteAll,
}) => {
  const { t } = useTranslation();
  const [asking, setAsking] = useState(false);

  return (
    <div className="mb-[14px] divide-y divide-line rounded-[10px] border border-line bg-card">
      <Keep />
      <div className="flex min-h-[40px] items-center justify-between gap-4 px-[14px] py-[6px]">
        {asking ? (
          <>
            <span className="text-[13px]">
              {count === null
                ? t("app.history.deleteAllConfirmUnknown")
                : t("app.history.deleteAllConfirm", { n: count })}
            </span>
            <span className="flex gap-4">
              <button
                type="button"
                onClick={() => setAsking(false)}
                className={`${textButton} text-ink-2 hover:text-text`}
              >
                {t("app.history.deleteAllNo")}
              </button>
              <button
                type="button"
                onClick={() => {
                  setAsking(false);
                  onDeleteAll();
                }}
                className={`${textButton} text-red-600 hover:underline`}
              >
                {t("app.history.deleteAllYes")}
              </button>
            </span>
          </>
        ) : (
          <>
            <button
              type="button"
              onClick={() => void commands.openRecordingsFolder()}
              className={`${textButton} flex items-center gap-[6px] text-logo-primary hover:underline`}
            >
              <Folder size={14} />
              {t("app.history.showInFinder")}
            </button>
            {count !== 0 && (
              <button
                type="button"
                onClick={() => setAsking(true)}
                className={`${textButton} text-red-600 hover:underline`}
              >
                {t("app.history.deleteAll")}
              </button>
            )}
          </>
        )}
      </div>
    </div>
  );
};

const Entry: React.FC<{
  entry: HistoryEntry;
  playing: boolean;
  onPlay: () => void;
  onDelete: () => void;
}> = ({ entry, playing, onPlay, onDelete }) => {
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
          <IconButton
            label={t(playing ? "app.history.pause" : "app.history.play")}
            onClick={onPlay}
          >
            {playing ? <Pause size={15} /> : <Play size={15} />}
          </IconButton>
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

  // One recording plays at a time.
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const [playingId, setPlayingId] = useState<number | null>(null);

  const stop = useCallback(() => {
    audioRef.current?.pause();
    audioRef.current = null;
    setPlayingId(null);
  }, []);

  useEffect(() => stop, [stop]);

  const play = async (entry: HistoryEntry) => {
    const wasPlaying = playingId === entry.id;
    stop();
    if (wasPlaying) return;
    try {
      const result = await commands.getAudioFilePath(entry.file_name);
      if (result.status !== "ok") throw new Error(String(result.error));
      const audio = new Audio(convertFileSrc(result.data));
      audio.onended = () => {
        if (audioRef.current === audio) stop();
      };
      audioRef.current = audio;
      setPlayingId(entry.id);
      await audio.play();
    } catch (error) {
      console.error("Failed to play the recording:", error);
      stop();
      notify({ title: t("app.history.playError") });
    }
  };

  const removeAll = async () => {
    stop();
    setEntries([]);
    setHasMore(false);
    try {
      const result = await commands.deleteAllHistory();
      if (result.status !== "ok") throw new Error(String(result.error));
    } catch (error) {
      console.error("Failed to delete all entries:", error);
      notify({ title: t("app.history.deleteAllError") });
      void load(null);
    }
  };

  const remove = async (id: number) => {
    if (playingId === id) stop();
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
  const header = (
    <Header
      count={hasMore ? null : entries.length}
      onDeleteAll={() => void removeAll()}
    />
  );
  if (!entries.length)
    return (
      <>
        {header}
        <p className="py-[100px] text-center text-sm text-ink-2">
          {t("app.history.empty")}
        </p>
      </>
    );

  return (
    <>
      {header}
      <ul className="divide-y divide-line rounded-[10px] border border-line bg-card">
        {entries.map((entry) => (
          <Entry
            key={entry.id}
            entry={entry}
            playing={playingId === entry.id}
            onPlay={() => void play(entry)}
            onDelete={() => void remove(entry.id)}
          />
        ))}
      </ul>
      <div ref={sentinelRef} className="h-px" />
    </>
  );
};
