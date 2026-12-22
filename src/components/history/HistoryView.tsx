import React, {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { Menu } from "@tauri-apps/api/menu";
import { Check, Copy, Folder, Pause, Play, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { commands, events, type HistoryEntry } from "@/bindings";
import { Button } from "@/components/ui/Button";
import { Dropdown } from "@/components/ui/Dropdown";
import { Switch } from "@/components/ui/Switch";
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
        label={t("app.history.keep")}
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

/** Whether new dictations keep the voice too. The texts are kept either way. */
const Recordings: React.FC = () => {
  const { t } = useTranslation();
  const { getSetting, updateSetting, isUpdating } = useSettings();
  return (
    <div className="flex min-h-[32px] items-center justify-between gap-4 px-[14px] py-[6px]">
      <span className="text-sm">{t("app.history.recordings")}</span>
      <Switch
        ariaLabel={t("app.history.recordings")}
        checked={getSetting("keep_recordings") ?? true}
        disabled={isUpdating("keep_recordings")}
        onChange={(on) => void updateSetting("keep_recordings", on)}
      />
    </div>
  );
};

/** With more room to click than the text takes. */
const textButton =
  "-my-[4px] inline-flex min-h-[24px] cursor-pointer items-center rounded-[3px] text-[13px] focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary";

/** Asks before something is gone for good. */
const ConfirmDelete: React.FC<{
  question: string;
  onNo: () => void;
  onYes: () => void;
}> = ({ question, onNo, onYes }) => {
  const { t } = useTranslation();
  return (
    <div
      role="alertdialog"
      aria-label={question}
      className="flex flex-1 items-center justify-between gap-4"
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key === "Escape") onNo();
      }}
    >
      <span className="text-[13px]">{question}</span>
      <span className="flex shrink-0 gap-4">
        <button
          type="button"
          autoFocus
          onClick={onNo}
          className={`${textButton} text-ink-2 hover:text-text`}
        >
          {t("app.history.deleteAllNo")}
        </button>
        <button
          type="button"
          onClick={onYes}
          className={`${textButton} text-error hover:underline`}
        >
          {t("app.history.deleteAllYes")}
        </button>
      </span>
    </div>
  );
};

/** What History keeps, where the recordings are, and deleting them all. */
const Header: React.FC<{
  count: number | null;
  /** Whether a damaged history is left to delete, even with nothing listed. */
  damaged: boolean;
  onDeleteAll: () => void;
}> = ({ count, damaged, onDeleteAll }) => {
  const { t } = useTranslation();
  const [asking, setAsking] = useState(false);

  return (
    <div className="mb-[14px] divide-y divide-line rounded-[10px] border border-line bg-card">
      <Keep />
      <Recordings />
      <div className="flex min-h-[40px] items-center justify-between gap-4 px-[14px] py-[6px]">
        {asking ? (
          <ConfirmDelete
            question={
              count === null
                ? t("app.history.deleteAllConfirmUnknown")
                : t("app.history.deleteAllConfirm", { n: count })
            }
            onNo={() => setAsking(false)}
            onYes={() => {
              setAsking(false);
              onDeleteAll();
            }}
          />
        ) : (
          <>
            <button
              type="button"
              onClick={() => void commands.openRecordingsFolder()}
              className={`${textButton} gap-[6px] text-logo-primary hover:underline`}
            >
              <Folder size={14} />
              {t("app.history.showInFinder")}
            </button>
            {(count !== 0 || damaged) && (
              <button
                type="button"
                onClick={() => setAsking(true)}
                className={`${textButton} text-error hover:underline`}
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

/** The last menu an entry showed. Freed when the next one opens: its click may
    still be on the way when it closes. */
let lastMenu: Menu | null = null;
/** Tauri can deadlock if a second menu is made while one is opening. */
let menuOpen = false;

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
  const [asking, setAsking] = useState(false);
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

  const copy = async (what: string) => {
    try {
      await navigator.clipboard.writeText(what);
      setCopied(true);
    } catch (error) {
      console.error("Failed to copy to clipboard:", error);
      notify({ title: t("app.history.copyError") });
    }
  };

  /** The phrase selected in this entry when the mouse went down: a right click
      makes WebKit select the word under it, which nobody asked to copy. */
  const selectedBefore = useRef("");
  const rememberSelection = (event: React.MouseEvent<HTMLElement>) => {
    const selection = window.getSelection();
    selectedBefore.current =
      selection?.anchorNode &&
      selection.focusNode &&
      event.currentTarget.contains(selection.anchorNode) &&
      event.currentTarget.contains(selection.focusNode)
        ? selection.toString().trim()
        : "";
  };

  const openMenu = async (event: React.MouseEvent) => {
    event.preventDefault();
    if (menuOpen) return;
    menuOpen = true;
    const selected = selectedBefore.current;
    if (!selected) window.getSelection()?.removeAllRanges();
    try {
      const old = lastMenu;
      lastMenu = null;
      await old?.close();
      lastMenu = await Menu.new({
        items: [
          ...(text
            ? [
                {
                  text: t("app.history.copy"),
                  action: () => void copy(selected || text),
                },
              ]
            : []),
          { text: t("app.history.delete"), action: () => setAsking(true) },
        ],
      });
      await lastMenu.popup();
    } catch (error) {
      console.error("Failed to open the menu:", error);
    } finally {
      menuOpen = false;
    }
  };

  return (
    <li
      className="px-[14px] py-[10px]"
      onMouseDownCapture={rememberSelection}
      onContextMenu={(event) => void openMenu(event)}
      onKeyDown={(event) => {
        if (event.key !== "Backspace" && event.key !== "Delete") return;
        event.preventDefault();
        setAsking(true);
      }}
    >
      <div className="flex items-center justify-between">
        <span className="text-xs text-ink-2">
          {formatDateTime(String(entry.timestamp), i18n.language)}
        </span>
        <span className="-me-1.5 flex">
          {entry.file_name && (
            <IconButton
              label={t(playing ? "app.history.pause" : "app.history.play")}
              onClick={onPlay}
            >
              {playing ? <Pause size={15} /> : <Play size={15} />}
            </IconButton>
          )}
          {text && (
            <IconButton
              label={t(copied ? "app.history.copied" : "app.history.copy")}
              onClick={() => void copy(text)}
            >
              {copied ? <Check size={15} /> : <Copy size={15} />}
            </IconButton>
          )}
          <IconButton
            label={t("app.history.delete")}
            onClick={() => setAsking(true)}
          >
            <Trash2 size={15} />
          </IconButton>
        </span>
      </div>
      <p
        ref={textRef}
        className={`text-sm leading-[1.5] ${expanded ? "" : "line-clamp-4"} ${
          text
            ? "cursor-text select-text whitespace-pre-wrap break-words"
            : "text-ink-2"
        }`}
      >
        {text || t("app.history.noText")}
      </p>
      {text && (expanded || overflows) && (
        <button
          type="button"
          onClick={() => setExpanded(!expanded)}
          className="-my-[4px] inline-flex min-h-[24px] cursor-pointer items-center rounded-sm text-xs font-medium text-ink-2 hover:text-text focus:outline-none focus-visible:ring-2 focus-visible:ring-logo-primary"
        >
          {t(expanded ? "app.history.less" : "app.history.more")}
        </button>
      )}
      {asking && (
        <div className="mt-[8px] flex">
          <ConfirmDelete
            question={t("app.history.deleteConfirm")}
            onNo={() => setAsking(false)}
            onYes={() => {
              setAsking(false);
              onDelete();
            }}
          />
        </div>
      )}
    </li>
  );
};

/** What was dictated, newest first: copy it or delete it. */
export const HistoryView: React.FC = () => {
  const { t } = useTranslation();
  const [entries, setEntries] = useState<HistoryEntry[] | null>(null);
  const [hasMore, setHasMore] = useState(false);
  const [failed, setFailed] = useState(false);
  const [damaged, setDamaged] = useState(false);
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
      setFailed(false);
    } catch (error) {
      console.error("Failed to load history entries:", error);
      setEntries((prev) => prev ?? []);
      setHasMore(false);
      setFailed(true);
    }
  }, []);

  const look = useCallback(
    () =>
      void commands
        .getHistoryStats()
        .then((r) => r.status === "ok" && setDamaged(r.data.has_damaged_copy))
        .catch((error) => console.warn("Failed to read history stats:", error)),
    [],
  );

  useEffect(() => {
    void load(null);
    look();
    const unlisten = events.historyUpdatePayload.listen(({ payload }) => {
      // Those made here are applied already; what got too old goes by itself.
      if (payload.action === "deleted")
        setEntries(
          (prev) => prev && prev.filter((entry) => entry.id !== payload.id),
        );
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
  }, [load, look]);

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
    setFailed(false);
    try {
      const result = await commands.deleteAllHistory();
      if (result.status !== "ok") throw new Error(String(result.error));
    } catch (error) {
      console.error("Failed to delete all entries:", error);
      notify({ title: t("app.history.deleteAllError") });
      void load(null);
    }
    look();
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
      count={hasMore || failed ? null : entries.length}
      damaged={damaged}
      onDeleteAll={() => void removeAll()}
    />
  );
  if (!entries.length)
    return (
      <>
        {header}
        {failed ? (
          <div className="flex flex-col items-center gap-3 py-[100px] text-sm text-ink-2">
            <p role="alert">{t("app.history.loadError")}</p>
            <Button variant="secondary" onClick={() => void load(null)}>
              {t("app.history.retry")}
            </Button>
          </div>
        ) : (
          <p className="py-[100px] text-center text-sm text-ink-2">
            {t("app.history.empty")}
          </p>
        )}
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
      {failed && (
        <div className="flex items-center justify-center gap-3 py-[14px] text-xs text-ink-2">
          <span role="alert">{t("app.history.loadError")}</span>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void load(lastId ?? null)}
          >
            {t("app.history.retry")}
          </Button>
        </div>
      )}
      <div ref={sentinelRef} className="h-px" />
    </>
  );
};
