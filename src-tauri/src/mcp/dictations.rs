//! Finds dictations in the history for Claude. It only reads, and the page it returns is
//! in memory before anything is sent, so the history is never held up for long.

use std::path::Path;
use std::time::{Duration, Instant};

use chrono::{DateTime, Days, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use icu_normalizer::ComposingNormalizerBorrowed;
use rusqlite::{params, Connection, ErrorCode, OpenFlags};
use serde::{Deserialize, Serialize};

use crate::actions::strip_invisible_chars;
use crate::managers::history::{NEWEST_VERSION, REWRITTEN};

/// How long to wait for Parrot to finish writing, and how long to read.
const TIME: Duration = Duration::from_secs(2);
/// Characters of a page. The answer around it stays under the limit of 20,000.
const ROOM: usize = 19_000;
/// Of what is around the text of a dictation: names, quotes, commas and the time.
const AROUND: usize = 100;
const DEFAULT_LIMIT: usize = 20;
const MAX_LIMIT: usize = 50;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arguments {
    day: Option<Day>,
    from: Option<String>,
    to: Option<String>,
    words: Option<String>,
    limit: Option<u64>,
    next: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Day {
    Today,
    Yesterday,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Page {
    /// Local time. `None` if the period has no beginning.
    from: Option<String>,
    to: String,
    dictations: Vec<Dictation>,
    more: bool,
    next: Option<String>,
}

#[derive(Debug, PartialEq, Serialize)]
struct Dictation {
    time: String,
    text: String,
    /// What was said, if AI rewrote it.
    #[serde(skip_serializing_if = "Option::is_none")]
    spoken: Option<String>,
    /// The rest of this one is at the beginning of the next page.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    continues: bool,
}

/// In seconds since 1970, without the end.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Period {
    from: i64,
    to: i64,
}

/// Where a page begins.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    time: i64,
    /// Dictations of the same second that were before it.
    skip: u32,
    /// Characters of this one that were returned already.
    done: usize,
}

impl Place {
    /// Has the period in it, so that "yesterday" is the same day after midnight.
    fn write(self, period: Period) -> String {
        let Period { from, to } = period;
        let Self { time, skip, done } = self;
        format!("{from}_{to}_{time}_{skip}_{done}")
    }

    fn read(text: &str) -> Option<(Period, Self)> {
        let numbers = text
            .split('_')
            .map(|part| part.parse().ok())
            .collect::<Option<Vec<i64>>>()?;
        let &[from, to, time, skip, done] = numbers.as_slice() else {
            return None;
        };
        let place = Self {
            time,
            skip: skip.try_into().ok()?,
            done: done.try_into().ok()?,
        };
        (0 <= from && from <= time && time < to).then_some((Period { from, to }, place))
    }
}

fn seconds(at: NaiveDateTime) -> Option<i64> {
    // An hour that a clock change leaves out begins when it's over.
    let there = |at| Local.from_local_datetime(&at).earliest();
    there(at)
        .or_else(|| there(at + chrono::Duration::hours(1)))
        .map(|at| at.timestamp())
}

fn begin_of(day: NaiveDate) -> Option<i64> {
    seconds(day.and_time(NaiveTime::MIN))
}

/// The beginning of a day or a minute, or its end.
fn moment(text: &str, end: bool) -> Option<i64> {
    if let Ok(day) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
        return begin_of(if end { day.succ_opt()? } else { day });
    }
    seconds(NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M").ok()?)
}

fn period(arguments: &Arguments, now: DateTime<Local>) -> Result<Period, &'static str> {
    const NO_TIME: &str = "Write times like 2026-12-28 or 2026-12-28T14:30.";
    let (from, to) = (arguments.from.as_deref(), arguments.to.as_deref());
    let today = now.date_naive();
    let until_now = now.timestamp() + 1;
    let period = match arguments.day {
        Some(_) if from.is_some() || to.is_some() => {
            return Err("Name either day, or from and to.");
        }
        Some(Day::Today) => Period {
            from: begin_of(today).ok_or(NO_TIME)?,
            to: until_now,
        },
        Some(Day::Yesterday) => Period {
            from: begin_of(today - Days::new(1)).ok_or(NO_TIME)?,
            to: begin_of(today).ok_or(NO_TIME)?,
        },
        None => Period {
            from: match from {
                Some(from) => moment(from, false).ok_or(NO_TIME)?.max(0),
                None => 0,
            },
            to: match to {
                Some(to) => moment(to, true).ok_or(NO_TIME)?,
                None => until_now,
            },
        },
    };
    if period.from >= period.to {
        return Err("This period ends before it begins, or hasn't begun yet.");
    }
    Ok(period)
}

/// The same for words that differ only in case, or in е and ё.
fn plain(text: &str) -> String {
    ComposingNormalizerBorrowed::new_nfc()
        .normalize(text)
        .to_lowercase()
        .replace('ё', "е")
}

fn written(at: i64) -> String {
    DateTime::from_timestamp(at, 0)
        .map(|at| {
            at.with_timezone(&Local)
                .format("%Y-%m-%dT%H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn clean(text: &str) -> String {
    strip_invisible_chars(text)
        .replace('\t', " ")
        .trim()
        .to_string()
}

fn size(text: &str) -> usize {
    text.chars().map(size_of).sum()
}

/// In JSON.
fn size_of(c: char) -> usize {
    if matches!(c, '"' | '\\' | '\n') {
        2
    } else {
        1
    }
}

/// As much of the beginning as fits into `room`, up to a space if there is one nearby.
fn beginning(text: &str, room: usize) -> &str {
    let mut used = 0;
    let Some((end, _)) = text.char_indices().find(|(_, c)| {
        used += size_of(*c);
        used > room
    }) else {
        return text;
    };
    let start = &text[..end];
    match start.rfind(char::is_whitespace) {
        Some(space) if end - space < 200 => &start[..=space],
        _ => start,
    }
}

fn after(text: &str, characters: usize) -> &str {
    text.char_indices()
        .nth(characters)
        .map_or("", |(at, _)| &text[at..])
}

#[derive(Debug, PartialEq)]
struct Found {
    time: i64,
    /// Whichever Parrot put out.
    text: String,
    spoken: Option<String>,
}

impl Found {
    fn has(&self, words: &[String]) -> bool {
        let all = plain(&format!(
            "{}\n{}",
            self.text,
            self.spoken.as_deref().unwrap_or_default()
        ));
        words.iter().all(|word| all.contains(word))
    }

    /// What is left after `done` characters of the text and then of what was spoken, and
    /// how many are done then, or 0 if that is all.
    fn part(&self, done: usize, room: usize) -> (Dictation, usize) {
        let in_text = self.text.chars().count();
        let left = after(&self.text, done);
        let text = beginning(left, room);
        let (mut spoken, mut now_done) = (None, done.min(in_text) + text.chars().count());
        if let Some(all) = self.spoken.as_deref().filter(|_| text.len() == left.len()) {
            let part = beginning(after(all, done.saturating_sub(in_text)), room - size(text));
            now_done = done.max(in_text) + part.chars().count();
            spoken = Some(part.to_string());
        }
        let all = in_text + self.spoken.as_deref().map_or(0, |all| all.chars().count());
        let continues = now_done < all;
        let dictation = Dictation {
            time: written(self.time),
            text: text.to_string(),
            spoken: spoken.filter(|part| !part.is_empty()),
            continues,
        };
        (dictation, if continues { now_done } else { 0 })
    }
}

impl Dictation {
    fn size(&self) -> usize {
        AROUND + size(&self.text) + self.spoken.as_deref().map_or(0, size)
    }
}

const NOT_YET: &str = "There is no history yet. The person has to open Parrot once.";
const BUSY: &str = "Parrot is writing its history. Try again in a moment.";
const DAMAGED: &str = "The history can't be read. The person can open Parrot, which repairs it.";
const NEWER: &str = "The history is from a newer Parrot than this one. \
    Reconnect it to use the new version: type /mcp in Claude Code, or quit and reopen the \
    Claude app. Nothing was done.";
const TOO_LONG: &str = "This took too long. Name a shorter period.";

fn reason(e: rusqlite::Error) -> &'static str {
    match e.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => BUSY,
        _ => DAMAGED,
    }
}

fn open(path: &Path) -> Result<Connection, &'static str> {
    if !path.is_file() {
        return Err(NOT_YET);
    }
    // Neither makes nor changes anything, not even a file next to it.
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let history = Connection::open_with_flags(path, flags).map_err(reason)?;
    history.busy_timeout(TIME).map_err(reason)?;
    history
        .pragma_update(None, "query_only", true)
        .map_err(reason)?;
    let number = |name| history.pragma_query_value(None, name, |row| row.get::<_, i32>(0));
    let version = number("user_version").map_err(reason)?;
    let mark = number("application_id").map_err(reason)?;
    if version > NEWEST_VERSION {
        return Err(NEWER);
    }
    // Parrot brings an older one up to date when it opens.
    if version < NEWEST_VERSION || mark != REWRITTEN {
        return Err(NOT_YET);
    }
    Ok(history)
}

pub fn find(history: &Path, arguments: &Arguments) -> Result<Page, String> {
    find_at(history, arguments, Local::now()).map_err(str::to_string)
}

fn find_at(
    history: &Path,
    arguments: &Arguments,
    now: DateTime<Local>,
) -> Result<Page, &'static str> {
    let words = arguments.words.as_deref().unwrap_or_default();
    if words.chars().count() > 200 {
        return Err("Too many words: up to 200 characters.");
    }
    let words: Vec<String> = plain(words)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    if arguments.words.is_some() && words.is_empty() {
        return Err("There are no words to look for.");
    }
    let limit = match arguments.limit {
        Some(limit @ 1..=50) => limit as usize,
        Some(_) => return Err("limit is from 1 to 50."),
        None => DEFAULT_LIMIT,
    };
    debug_assert_eq!(MAX_LIMIT, 50);
    let has_period = arguments.day.is_some() || arguments.from.is_some() || arguments.to.is_some();
    let (period, place) = match &arguments.next {
        Some(_) if has_period => {
            return Err("next already has the period in it. Leave out day, from and to.");
        }
        Some(next) => {
            let (period, place) =
                Place::read(next).ok_or("Pass next exactly as it was in the last answer.")?;
            (period, Some(place))
        }
        None if !has_period && words.is_empty() => {
            return Err("Name a period, words, or both.");
        }
        None => (period(arguments, now)?, None),
    };

    let started = Instant::now();
    let (dictations, next) = page(&open(history)?, period, place, &words, limit, started)?;
    Ok(Page {
        from: (period.from > 0).then(|| written(period.from)),
        to: written(period.to),
        dictations,
        more: next.is_some(),
        next: next.map(|place| place.write(period)),
    })
}

fn page(
    history: &Connection,
    period: Period,
    place: Option<Place>,
    words: &[String],
    limit: usize,
    started: Instant,
) -> Result<(Vec<Dictation>, Option<Place>), &'static str> {
    let mut query = history
        .prepare(
            "SELECT timestamp, transcription_text, post_processed_text
             FROM transcription_history
             WHERE timestamp >= ?1 AND timestamp < ?2
             ORDER BY timestamp DESC, id DESC",
        )
        .map_err(reason)?;
    let to = place.map_or(period.to, |place| place.time + 1);
    let mut rows = query.query(params![period.from, to]).map_err(reason)?;
    let (mut found, mut room) = (Vec::new(), ROOM);
    // How many of the same second came before.
    let mut same = (i64::MIN, 0);
    while let Some(row) = rows.next().map_err(reason)? {
        if started.elapsed() > TIME {
            return Err(TOO_LONG);
        }
        let time: i64 = row.get(0).map_err(reason)?;
        same = if same.0 == time {
            (time, same.1 + 1)
        } else {
            (time, 0)
        };
        let mut here = Place {
            time,
            skip: same.1,
            done: 0,
        };
        if let Some(place) = place.filter(|place| place.time == time) {
            if here.skip < place.skip {
                continue;
            }
            if here.skip == place.skip {
                here.done = place.done;
            }
        }
        let said = clean(&row.get::<_, String>(1).map_err(reason)?);
        let rewritten = row.get::<_, Option<String>>(2).map_err(reason)?;
        let rewritten = rewritten
            .map(|text| clean(&text))
            .filter(|text| !text.is_empty());
        let one = match rewritten {
            Some(text) => Found {
                time,
                text,
                spoken: Some(said).filter(|said| !said.is_empty()),
            },
            None => Found {
                time,
                text: said,
                spoken: None,
            },
        };
        // A recording without its text, or nothing that was looked for.
        if one.text.is_empty() || !one.has(words) {
            continue;
        }
        if found.len() == limit {
            return Ok((found, Some(here)));
        }
        let (whole, _) = one.part(here.done, usize::MAX);
        // One that is too long even for a page of its own is split.
        if whole.size() > room && !found.is_empty() {
            return Ok((found, Some(here)));
        }
        let (part, done) = one.part(here.done, room.saturating_sub(AROUND));
        room = room.saturating_sub(part.size());
        found.push(part);
        if done > 0 {
            return Ok((found, Some(Place { done, ..here })));
        }
    }
    Ok((found, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managers::history::empty_history;

    fn at(text: &str) -> i64 {
        moment(text, false).unwrap()
    }

    fn now() -> DateTime<Local> {
        DateTime::from_timestamp(at("2026-12-29T12:00"), 0)
            .unwrap()
            .with_timezone(&Local)
    }

    struct History {
        _folder: tempfile::TempDir,
        path: std::path::PathBuf,
    }

    impl History {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("history.db");
            empty_history(&path);
            Self {
                _folder: folder,
                path,
            }
        }

        fn add(&self, time: i64, said: &str, rewritten: Option<&str>) {
            Connection::open(&self.path)
                .unwrap()
                .execute(
                    "INSERT INTO transcription_history
                     (file_name, timestamp, title, transcription_text, post_processed_text,
                      post_process_prompt)
                     VALUES ('handy-secret.wav', ?1, 'secret title', ?2, ?3, 'secret prompt')",
                    params![time, said, rewritten],
                )
                .unwrap();
        }

        fn find(&self, arguments: serde_json::Value) -> Result<Page, &'static str> {
            let arguments = serde_json::from_value(arguments).unwrap();
            find_at(&self.path, &arguments, now())
        }

        fn texts(&self, arguments: serde_json::Value) -> Vec<String> {
            let page = self.find(arguments).unwrap();
            page.dictations.into_iter().map(|one| one.text).collect()
        }
    }

    #[test]
    fn finds_a_day_or_a_period() {
        let history = History::new();
        for (time, text) in [
            ("2026-12-27T23:59", "before"),
            ("2026-12-28T00:00", "first"),
            ("2026-12-28T23:59", "last"),
            ("2026-12-29T00:00", "today"),
        ] {
            history.add(at(time), text, None);
        }
        let find = |arguments| history.texts(arguments);
        use serde_json::json;
        assert_eq!(find(json!({"day": "yesterday"})), ["last", "first"]);
        assert_eq!(find(json!({"day": "today"})), ["today"]);
        assert_eq!(
            find(json!({"from": "2026-12-28", "to": "2026-12-28"})),
            ["last", "first"]
        );
        assert_eq!(find(json!({"from": "2026-12-28T00:01"})), ["today", "last"]);
        assert_eq!(find(json!({"to": "2026-12-28T00:00"})), ["before"]);
        let page = history.find(json!({"day": "yesterday"})).unwrap();
        assert_eq!(page.from.as_deref(), Some("2026-12-28T00:00"));
        assert_eq!(page.to, "2026-12-29T00:00");
        assert_eq!(page.dictations[1].time, "2026-12-28T00:00");
        assert_eq!((page.more, page.next), (false, None));
    }

    #[test]
    fn refuses_what_it_cannot_understand() {
        use serde_json::json;
        let history = History::new();
        for wrong in [
            json!({}),
            json!({"limit": 5}),
            json!({"words": "  "}),
            json!({"words": "a".repeat(201)}),
            json!({"day": "today", "from": "2026-12-28"}),
            json!({"from": "28.12.2026"}),
            json!({"from": "2026-13-01"}),
            json!({"from": "2026-12-28' OR 1"}),
            json!({"from": "2026-12-30"}),
            json!({"from": "2026-12-29", "to": "2026-12-27"}),
            json!({"day": "today", "limit": 0}),
            json!({"day": "today", "limit": 51}),
            json!({"next": "x"}),
            json!({"next": "1_2_3"}),
            json!({"next": "0_100_100_0_0"}),
            json!({"next": "0_100_50_-1_0"}),
            json!({"next": "0_100_50_0_0", "day": "today"}),
        ] {
            assert!(history.find(wrong.clone()).is_err(), "{wrong}");
        }
        assert!(serde_json::from_value::<Arguments>(json!({"file": "x"})).is_err());
        assert!(serde_json::from_value::<Arguments>(json!({"day": "tomorrow"})).is_err());
    }

    #[test]
    fn finds_all_the_words_in_any_case_and_order() {
        use serde_json::json;
        let history = History::new();
        history.add(at("2020-01-01"), "Ещё один отчёт про Voyk", None);
        history.add(at("2020-01-02"), "plain", Some("Rewritten by AI"));
        history.add(at("2020-01-03"), "100% _done_", None);
        let find = |words: &str| history.texts(json!({ "words": words }));
        assert_eq!(find("VOYK еще"), ["Ещё один отчёт про Voyk"]);
        assert_eq!(find("отче\u{308}т"), ["Ещё один отчёт про Voyk"]);
        assert_eq!(find("voyk нет"), [""; 0]);
        assert_eq!(find("PLAIN rewritten"), ["Rewritten by AI"]);
        // No wildcards.
        assert_eq!(find("%"), ["100% _done_"]);
        assert_eq!(find("p%n"), [""; 0]);
    }

    #[test]
    fn returns_only_the_time_and_the_texts() {
        use serde_json::json;
        let history = History::new();
        history.add(
            at("2026-12-28T10:00"),
            "so, um, hello",
            Some("Hello.\n\nBye"),
        );
        history.add(
            at("2026-12-28T11:00"),
            "\u{202e}one\u{200b}\ttwo\u{1b}[2J",
            None,
        );
        history.add(at("2026-12-28T12:00"), " ", None);
        let page = history.find(json!({"day": "yesterday"})).unwrap();
        assert_eq!(
            serde_json::to_value(&page).unwrap(),
            json!({
                "from": "2026-12-28T00:00",
                "to": "2026-12-29T00:00",
                "dictations": [
                    {"time": "2026-12-28T11:00", "text": "one two[2J"},
                    {"time": "2026-12-28T10:00", "text": "Hello.\n\nBye",
                     "spoken": "so, um, hello"},
                ],
                "more": false,
                "next": null,
            })
        );
    }

    /// Reads all pages, and checks the size of each.
    fn all_pages(history: &History, mut arguments: serde_json::Value) -> Vec<Dictation> {
        let mut all: Vec<Dictation> = Vec::new();
        for _ in 0..1000 {
            let page = history.find(arguments.clone()).unwrap();
            let json = serde_json::to_string(&page).unwrap();
            assert!(json.chars().count() <= 20_000, "{}", json.chars().count());
            assert!(!page.dictations.is_empty());
            assert_eq!(page.more, page.next.is_some());
            for one in page.dictations {
                match all.last_mut().filter(|last| last.continues) {
                    Some(last) => {
                        assert_eq!(last.time, one.time);
                        last.text += &one.text;
                        last.spoken = match (last.spoken.take(), one.spoken) {
                            (Some(a), Some(b)) => Some(a + &b),
                            (a, b) => a.or(b),
                        };
                        last.continues = one.continues;
                    }
                    None => all.push(one),
                }
            }
            let Some(next) = page.next else {
                return all;
            };
            let map = arguments.as_object_mut().unwrap();
            for period in ["day", "from", "to"] {
                map.remove(period);
            }
            map.insert("next".into(), next.into());
        }
        panic!("it never ends");
    }

    #[test]
    fn the_pages_together_have_everything_once() {
        use serde_json::json;
        let history = History::new();
        // Several in the same second.
        for n in 0..130 {
            history.add(
                at("2026-12-28T10:00") + n / 7,
                &format!("number {n}."),
                None,
            );
        }
        for limit in [1, 3, 50] {
            let all = all_pages(&history, json!({"day": "yesterday", "limit": limit}));
            let texts: Vec<_> = all.into_iter().map(|one| one.text).collect();
            let expected: Vec<_> = (0..130).rev().map(|n| format!("number {n}.")).collect();
            assert_eq!(texts, expected);
        }
        let some = all_pages(
            &history,
            json!({"day": "yesterday", "words": "9.", "limit": 2}),
        );
        assert_eq!(some.len(), 13);
    }

    #[test]
    fn a_long_dictation_is_split_and_nothing_is_lost() {
        use serde_json::json;
        let history = History::new();
        let long = "Он сказал \"да\" и ушёл.\nПотом \\ вернулся. ".repeat(1500);
        let long = long.trim();
        let without_spaces = "ы".repeat(45_000);
        history.add(at("2026-12-28T10:00"), "short", None);
        history.add(at("2026-12-28T11:00"), &without_spaces, Some(long));
        history.add(at("2026-12-28T12:00"), "also short", None);
        let all = all_pages(&history, json!({"day": "yesterday"}));
        assert_eq!(all.len(), 3);
        assert_eq!(all[1].text, long);
        assert_eq!(all[1].spoken.as_deref(), Some(without_spaces.as_str()));
        assert_eq!(all[2].text, "short");
        assert!(!all[2].continues);
    }

    #[test]
    fn says_why_there_is_no_history() {
        use serde_json::json;
        let find = |history: &History| history.find(json!({"day": "today"})).unwrap_err();
        let history = History::new();
        let run = |sql: &str| {
            Connection::open(&history.path)
                .unwrap()
                .execute_batch(sql)
                .unwrap();
        };
        run(&format!("PRAGMA user_version = {}", NEWEST_VERSION + 1));
        assert_eq!(find(&history), NEWER);
        run("PRAGMA user_version = 1");
        assert_eq!(find(&history), NOT_YET);
        run(&format!(
            "PRAGMA user_version = {NEWEST_VERSION}; PRAGMA application_id = 0"
        ));
        assert_eq!(find(&history), NOT_YET);
        run(&format!(
            "PRAGMA application_id = {REWRITTEN}; DROP TABLE transcription_history"
        ));
        assert_eq!(find(&history), DAMAGED);
        std::fs::write(&history.path, "not a database, but long enough".repeat(100)).unwrap();
        assert_eq!(find(&history), DAMAGED);
        std::fs::remove_file(&history.path).unwrap();
        assert_eq!(find(&history), NOT_YET);
        // Nor does looking make one.
        assert!(!history.path.exists());
    }

    #[test]
    fn waits_for_parrot_but_not_forever() {
        use serde_json::json;
        let history = History::new();
        history.add(at("2026-12-29T10:00"), "one", None);
        let writer = Connection::open(&history.path).unwrap();
        writer.execute_batch("BEGIN EXCLUSIVE").unwrap();
        assert_eq!(history.find(json!({"day": "today"})).unwrap_err(), BUSY);
        std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                writer.execute_batch("COMMIT").unwrap();
            });
            assert_eq!(history.texts(json!({"day": "today"})), ["one"]);
        });
    }

    #[test]
    fn changes_nothing_on_the_disk() {
        use serde_json::json;
        let history = History::new();
        history.add(at("2026-12-29T10:00"), "one", None);
        let before = std::fs::read(&history.path).unwrap();
        history.find(json!({"day": "today"})).unwrap();
        assert_eq!(std::fs::read(&history.path).unwrap(), before);
        let folder = history.path.parent().unwrap();
        assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
        assert!(open(&history.path)
            .unwrap()
            .execute_batch("DELETE FROM transcription_history")
            .is_err());
    }
}
