//! The user's own words. Whatever a word was heard as, the text gets it the
//! way the user writes it.
//!
//! Recognition writes a name it doesn't know by ear, in either alphabet, so
//! words are compared by their sounds, which are the same for "Voyk" and
//! "Войк". What still comes out wrong can be added to a word as heard.

use std::collections::{HashMap, HashSet};

use icu_normalizer::ComposingNormalizerBorrowed;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::actions::strip_invisible_chars;

const MAX_WORDS: usize = 500;
const MAX_HEARD: usize = 30;
const MAX_CHARS: usize = 60;
/// A name is rarely heard as more words than this.
const MAX_SPLIT: usize = 3;

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq, Type)]
pub struct DictionaryWord {
    /// How it's written.
    pub word: String,
    /// What the user said it's heard as, on top of what sounds like it.
    #[serde(default)]
    pub heard: Vec<String>,
}

/// The list as it's saved: no spaces to spare, nothing empty, no word twice.
pub fn tidy(words: Vec<DictionaryWord>) -> Result<Vec<DictionaryWord>, String> {
    let mut tidied: Vec<DictionaryWord> = Vec::new();
    for DictionaryWord { word, heard } in words {
        let word = tidy_phrase(&word)?;
        if tokens(&word).is_empty() {
            continue;
        }
        let at = tidied
            .iter()
            .position(|known| known.word.to_lowercase() == word.to_lowercase())
            .unwrap_or_else(|| {
                tidied.push(DictionaryWord {
                    word: word.clone(),
                    heard: Vec::new(),
                });
                tidied.len() - 1
            });
        for phrase in heard {
            let phrase = tidy_phrase(&phrase)?;
            // The window separates them with commas.
            if phrase.contains(',') {
                return Err("comma".into());
            }
            let known = &mut tidied[at].heard;
            if !tokens(&phrase).is_empty()
                && !known
                    .iter()
                    .any(|k| k.to_lowercase() == phrase.to_lowercase())
            {
                known.push(phrase);
            }
        }
        if tidied[at].heard.len() > MAX_HEARD {
            return Err("too-many".into());
        }
    }
    if tidied.len() > MAX_WORDS {
        return Err("too-many".into());
    }
    Ok(tidied)
}

fn tidy_phrase(phrase: &str) -> Result<String, String> {
    let phrase = phrase.split_whitespace().collect::<Vec<_>>().join(" ");
    // One way to write "й", or the same word would be there twice.
    let phrase = ComposingNormalizerBorrowed::new_nfc()
        .normalize(&phrase)
        .into_owned();
    if phrase.chars().count() > MAX_CHARS {
        return Err("too-long".into());
    }
    // The engine refuses a whole dictation over a word like "<unk>".
    if phrase.contains(['<', '>', '[', ']']) || strip_invisible_chars(&phrase) != phrase {
        return Err("not-a-word".into());
    }
    Ok(phrase)
}

/// What can be used of `words` from a file, which may have been changed by hand.
pub fn usable(words: Vec<DictionaryWord>) -> Vec<DictionaryWord> {
    let mut usable = Vec::new();
    for DictionaryWord { word, heard } in words {
        usable.push(DictionaryWord {
            word: word.clone(),
            heard: Vec::new(),
        });
        // Each on its own, so that a bad one takes nothing else with it.
        let alone = heard.into_iter().map(|phrase| DictionaryWord {
            word: word.clone(),
            heard: vec![phrase],
        });
        usable.extend(alone.take(MAX_HEARD));
    }
    usable.retain(|entry| tidy(vec![entry.clone()]).is_ok());
    let mut usable = usable.into_iter().fold(
        (Vec::new(), HashMap::new()),
        |(mut words, mut places): (Vec<DictionaryWord>, HashMap<String, usize>), entry| {
            let at = *places.entry(entry.word.to_lowercase()).or_insert_with(|| {
                words.push(DictionaryWord {
                    word: entry.word.clone(),
                    heard: Vec::new(),
                });
                words.len() - 1
            });
            if words[at].heard.len() < MAX_HEARD {
                words[at].heard.extend(entry.heard);
            }
            (words, places)
        },
    );
    usable.0.truncate(MAX_WORDS);
    tidy(usable.0).unwrap_or_default()
}

/// Puts a word first, or adds to a known one what it's also heard as and writes it the
/// new way.
pub fn add(words: &mut Vec<DictionaryWord>, entry: DictionaryWord) -> Result<(), String> {
    let mut entry = tidy_one(entry)?;
    if let Some(at) = position(words, &entry.word) {
        let mut heard = words.remove(at).heard;
        heard.append(&mut entry.heard);
        entry.heard = heard;
    }
    words.insert(0, entry);
    Ok(())
}

/// As [`add`], but a known word keeps its spelling and its place. Returns where it is.
#[cfg(target_os = "macos")]
pub fn add_to(words: &mut Vec<DictionaryWord>, entry: DictionaryWord) -> Result<usize, String> {
    let entry = tidy_one(entry)?;
    match position(words, &entry.word) {
        // Those it has already are left out when the list is tidied.
        Some(at) => {
            words[at].heard.extend(entry.heard);
            Ok(at)
        }
        None => {
            words.insert(0, entry);
            Ok(0)
        }
    }
}

/// Makes the change from `before` to `after`, and leaves alone what was added to the
/// word meanwhile. If the word is gone, it's added again.
pub fn change(
    words: &mut Vec<DictionaryWord>,
    before: &DictionaryWord,
    after: DictionaryWord,
) -> Result<(), String> {
    let after = tidy_one(after)?;
    let Some(at) = position(words, &before.word) else {
        return add(words, after);
    };
    let entry = &mut words[at];
    entry
        .heard
        .retain(|phrase| after.heard.contains(phrase) || !before.heard.contains(phrase));
    for phrase in after.heard {
        if !before.heard.contains(&phrase) {
            entry.heard.push(phrase);
        }
    }
    entry.word = after.word;
    Ok(())
}

pub fn remove(words: &mut Vec<DictionaryWord>, word: &str) {
    if let Some(at) = position(words, word) {
        words.remove(at);
    }
}

/// Whether there is anything in it that could be said.
pub fn can_be_said(phrase: &str) -> bool {
    !tokens(phrase).is_empty()
}

pub fn position(words: &[DictionaryWord], word: &str) -> Option<usize> {
    let word = word.to_lowercase();
    words
        .iter()
        .position(|entry| entry.word.to_lowercase() == word)
}

fn tidy_one(entry: DictionaryWord) -> Result<DictionaryWord, String> {
    tidy(vec![entry])?.pop().ok_or("not-a-word".into())
}

/// Names that aren't the user's own. They take the place only of exactly what they are
/// heard as, never of what sounds like it, or ordinary speech would change.
#[derive(Debug, Default, PartialEq)]
pub struct ExactNames {
    /// The name for each thing heard, whose tokens have one space between them.
    names: HashMap<String, String>,
    /// The most tokens in a thing heard.
    longest: usize,
}

impl ExactNames {
    /// `None` if a name is there twice, or two things heard are the same or nothing.
    pub fn new(entries: &[DictionaryWord]) -> Option<Self> {
        let mut all = Self::default();
        let mut words = HashSet::new();
        for DictionaryWord { word, heard } in entries {
            if !can_be_said(word) || !words.insert(word.to_lowercase()) {
                return None;
            }
            for phrase in heard {
                let tokens = tokens(phrase);
                let phrase = all_of(&tokens);
                all.longest = all.longest.max(tokens.len());
                if tokens.is_empty() || all.names.insert(phrase, word.clone()).is_some() {
                    return None;
                }
            }
        }
        Some(all)
    }

    /// The name that the first of `tokens` begin, and how many of them it takes.
    fn first_in(&self, text: &str, tokens: &[Token]) -> Option<(usize, &str)> {
        (1..=self.longest.min(tokens.len()))
            .take_while(|&count| {
                count == 1 || joined(&text[tokens[count - 2].end..tokens[count - 1].start])
            })
            .filter(|&count| {
                place_in_address(text, tokens[0].start, tokens[count - 1].end) != Place::Part
            })
            .filter_map(|count| Some((count, self.names.get(&all_of(&tokens[..count]))?.as_str())))
            .last()
    }
}

fn all_of(tokens: &[Token]) -> String {
    let words: Vec<&str> = tokens.iter().map(|token| token.lower.as_str()).collect();
    words.join(" ")
}

/// `text` with everything that was meant as one of `words` written like it, and then
/// `names` in what is left.
pub fn apply(text: &str, words: &[DictionaryWord], names: &ExactNames) -> String {
    if words.is_empty() && names.names.is_empty() {
        return text.to_string();
    }
    let dictionary: Vec<Compiled> = words.iter().map(Compiled::new).collect();
    let longest = dictionary
        .iter()
        .flat_map(|entry| entry.spoken.iter().map(Vec::len))
        .fold(MAX_SPLIT, usize::max);
    let tokens = tokens(text);
    let keys: Vec<Vec<char>> = tokens
        .iter()
        .map(|token| sounds(&token.lower, Reading::default()))
        .collect();
    // A word said again sounds the same again.
    let mut known = HashMap::new();
    // The best word for the tokens from each one on.
    let found: Vec<Option<Match>> = (0..tokens.len())
        .map(|start| {
            best_from(
                text,
                &tokens,
                &keys,
                start,
                longest,
                &dictionary,
                &mut known,
            )
        })
        .collect();

    let mut result = String::with_capacity(text.len());
    let (mut written, mut at) = (0, 0);
    while at < tokens.len() {
        let Some(this) = &found[at] else {
            // Up to the next of the user's words, which come first.
            let next = found[at..].iter().take(names.longest);
            let free = next.take_while(|word| word.is_none()).count();
            let Some((count, name)) = names.first_in(text, &tokens[at..at + free]) else {
                at += 1;
                continue;
            };
            result.push_str(&text[written..tokens[at].start]);
            result.push_str(name);
            at += count;
            written = tokens[at - 1].end;
            continue;
        };
        // "и Interlink" sounds much like "Interlink": leave the "и" alone.
        let better_inside = found[at + 1..at + this.tokens]
            .iter()
            .flatten()
            .any(|inside| inside.cost < this.cost);
        if better_inside {
            at += 1;
            continue;
        }
        let start = tokens[at].start;
        result.push_str(&text[written..start]);
        if text[start..].starts_with(char::is_uppercase) && begins_sentence(&text[..start]) {
            result.push_str(&with_capital(&this.written));
        } else {
            result.push_str(&this.written);
        }
        at += this.tokens;
        written = tokens[at - 1].end;
        // "C++" is there already: don't write its "++" twice.
        written += this.already_after;
    }
    result.push_str(&text[written..]);
    result
}

/// Whether what follows `before` begins a sentence.
fn begins_sentence(before: &str) -> bool {
    let quote = |c: char| "\"'“”„‘’«»()[]".contains(c);
    let before = before.trim_end_matches(quote);
    let ended = before.trim_end();
    ended.is_empty()
        || before[ended.len()..].contains('\n')
        || (ended.len() < before.len()
            && ended
                .trim_end_matches(quote)
                .ends_with(['.', '!', '?', '…']))
}

/// `written` for the beginning of a sentence. A capital anywhere in it, or a
/// sign or a number first, is how the user wants it: "iPhone", ".NET".
fn with_capital(written: &str) -> String {
    let mut rest = written.chars();
    match rest.next() {
        Some(first) if first.is_lowercase() && !written.contains(char::is_uppercase) => {
            first.to_uppercase().chain(rest).collect()
        }
        _ => written.to_string(),
    }
}

struct Token {
    start: usize,
    end: usize,
    lower: String,
}

fn tokens(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (index, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (c.is_alphanumeric(), start) {
            (true, None) => start = Some(index),
            (false, Some(from)) => {
                tokens.push(Token {
                    start: from,
                    end: index,
                    lower: text[from..index].to_lowercase().replace('ё', "е"),
                });
                start = None;
            }
            _ => {}
        }
    }
    tokens
}

#[derive(Clone)]
struct Match {
    cost: u32,
    /// How many tokens of the text it takes.
    tokens: usize,
    written: String,
    already_after: usize,
}

struct Compiled<'a> {
    word: &'a str,
    /// The word itself and what it's heard as, in tokens.
    spoken: Vec<Vec<String>>,
    /// The word's letters without spaces and signs.
    letters: String,
    /// How it may sound.
    keys: Vec<Vec<char>>,
    /// The same without the last vowel, which Russian endings replace:
    /// "Кафка", "Кафку".
    stems: Vec<Vec<char>>,
    /// A word in Russian letters keeps the ending it was said with.
    russian: bool,
}

impl<'a> Compiled<'a> {
    fn new(entry: &'a DictionaryWord) -> Self {
        let word = entry.word.as_str();
        let own = tokens(word);
        let lower =
            |phrase: &str| -> Vec<String> { tokens(phrase).into_iter().map(|t| t.lower).collect() };
        let mut spoken: Vec<Vec<String>> = entry.heard.iter().map(|h| lower(h)).collect();
        let letters: String = own.iter().map(|t| t.lower.as_str()).collect();
        // In "C++" and ".NET" the signs matter: what sounds like the letters
        // alone is something else.
        let plain = own.first().is_some_and(|t| t.start == 0)
            && own.last().is_some_and(|t| t.end == word.len());
        let (mut keys, mut stems) = (Vec::new(), Vec::new());
        if plain {
            spoken.push(lower(word));
            // Two sounds are in too many words.
            keys = readings(&letters);
            keys.retain(|key| key.len() >= 3);
            if letters.ends_with(['a', 'o', 'а', 'о', 'я']) {
                stems = keys.clone();
                stems.iter_mut().for_each(|key| {
                    key.pop();
                });
                stems.retain(|key| key.len() >= 4);
            }
        }
        Self {
            word,
            spoken,
            letters: if plain { letters } else { String::new() },
            keys,
            stems,
            russian: word.chars().last().is_some_and(is_russian),
        }
    }

    /// The word with the ending it was said with.
    fn with_ending(&self, ending: &str, stem: bool) -> String {
        if !self.russian {
            return self.word.to_string();
        }
        let mut word = self.word.to_string();
        if stem {
            word.pop();
        }
        word + ending
    }
}

fn is_russian(c: char) -> bool {
    matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё')
}

/// Costs, in quarters of a sound. Letters that match come first, then what
/// sounds the same, then what sounds close.
const SOUNDS_SAME: u32 = 1;
const WITH_ENDING: u32 = 1;

fn best_from<'t>(
    text: &str,
    tokens: &'t [Token],
    keys: &[Vec<char>],
    start: usize,
    longest: usize,
    dictionary: &[Compiled],
    known: &mut HashMap<&'t str, Option<Match>>,
) -> Option<Match> {
    let mut best: Option<Match> = None;
    let mut offer = |candidate: Match| {
        if best.as_ref().is_none_or(|b| {
            candidate.cost < b.cost || (candidate.cost == b.cost && candidate.tokens > b.tokens)
        }) {
            best = Some(candidate);
        }
    };
    for count in 1..=longest.min(tokens.len() - start) {
        let window = &tokens[start..start + count];
        if count > 1 && !joined(&text[window[count - 2].end..window[count - 1].start]) {
            break;
        }
        let place = place_in_address(text, window[0].start, window[count - 1].end);
        if place == Place::Part {
            continue;
        }
        let letters: String = window.iter().map(|t| t.lower.as_str()).collect();
        let key: Vec<char> = keys[start..start + count].concat();
        for entry in dictionary {
            let exact = (letters == entry.letters && (count == 1 || key.len() >= 6))
                || entry
                    .spoken
                    .iter()
                    .any(|spoken| spoken.iter().eq(window.iter().map(|t| &t.lower)));
            if exact {
                let after = entry
                    .word
                    .trim_start_matches(|c: char| !c.is_alphanumeric())
                    .char_indices()
                    .rev()
                    .find(|(_, c)| c.is_alphanumeric())
                    .map_or("", |(at, c)| {
                        let bare = entry
                            .word
                            .trim_start_matches(|c: char| !c.is_alphanumeric());
                        &bare[at + c.len_utf8()..]
                    });
                let already_after =
                    if !after.is_empty() && text[window[count - 1].end..].starts_with(after) {
                        after.len()
                    } else {
                        0
                    };
                offer(Match {
                    cost: 0,
                    tokens: count,
                    written: entry.word.to_string(),
                    already_after,
                });
                continue;
            }
            // Short words side by side add up to anything: "да то".
            if (2..=MAX_SPLIT).contains(&count) && key.len() >= 6 && place == Place::Outside {
                let allowed = match key.len() {
                    ..=6 => 0,
                    7 => 1,
                    _ => 2,
                };
                if let Some(cost) = closest(&key, &entry.keys, |_| allowed) {
                    offer(Match {
                        cost: SOUNDS_SAME + cost,
                        tokens: count,
                        written: entry.word.to_string(),
                        already_after: 0,
                    });
                }
            }
        }
        if count == 1 {
            let heard = known
                .entry(&window[0].lower)
                .or_insert_with(|| sounds_like(&window[0].lower, &key, dictionary));
            if let Some(heard) = heard {
                offer(heard.clone());
            }
        }
    }
    best
}

/// The word that `heard`, a single one, sounds like most.
fn sounds_like(heard: &str, key: &[char], dictionary: &[Compiled]) -> Option<Match> {
    let mut best: Option<Match> = None;
    let mut offer = |cost: Option<u32>, written: &dyn Fn() -> String| {
        let Some(cost) = cost.map(|cost| SOUNDS_SAME + cost) else {
            return;
        };
        if best.as_ref().is_none_or(|best| cost < best.cost) {
            best = Some(Match {
                cost,
                tokens: 1,
                written: written(),
                already_after: 0,
            });
        }
    };
    let cut: Vec<(&str, Vec<char>)> = endings(heard)
        .map(|(stem, ending)| (ending, sounds(stem, Reading::default())))
        .filter(|(_, key)| key.len() >= 4)
        .collect();
    for entry in dictionary {
        offer(closest(key, &entry.keys, allowed), &|| {
            entry.word.to_string()
        });
        for (ending, key) in &cut {
            let with_ending = |cost: Option<u32>| cost.map(|cost| cost + WITH_ENDING);
            offer(with_ending(closest(key, &entry.keys, allowed)), &|| {
                entry.with_ending(ending, false)
            });
            offer(with_ending(closest(key, &entry.stems, allowed)), &|| {
                entry.with_ending(ending, true)
            });
        }
    }
    best
}

#[derive(PartialEq, Eq)]
enum Place {
    Outside,
    /// It looks like an address, and this is all of it: "Node.js".
    Whole,
    Part,
}

/// Where `start..end` stands to an address, a path or a file's name, in which
/// a letter in another case may lead elsewhere.
fn place_in_address(text: &str, start: usize, end: usize) -> Place {
    let from = text[..start].rfind(char::is_whitespace).map_or(0, |at| {
        at + text[at..].chars().next().map_or(0, char::len_utf8)
    });
    let to = text[end..]
        .find(char::is_whitespace)
        .map_or(text.len(), |at| end + at);
    let run = text[from..to].trim_matches(|c: char| !c.is_alphanumeric() && c != '/');
    let dotted = run.match_indices('.').any(|(at, _)| {
        run[..at].ends_with(char::is_alphanumeric) && run[at + 1..].starts_with(char::is_alphabetic)
    });
    if !dotted && !run.contains(['/', '\\', '@', '_']) {
        Place::Outside
    } else if run == &text[start..end] {
        Place::Whole
    } else {
        Place::Part
    }
}

/// Whether what stands between two tokens may be inside one name.
fn joined(between: &str) -> bool {
    between == " " || matches!(between, "-" | "&" | "." | "'" | "’" | "+" | "/")
}

const ENDINGS: &[&str] = &[
    "ами", "ями", "ой", "ей", "ом", "ем", "ов", "ев", "ам", "ям", "ах", "ях", "а", "я", "у", "ю",
    "ы", "и", "е", "о", "ami", "om", "ov", "am", "ah", "oy", "a", "u", "y", "i", "e", "o",
];

/// `word` cut where a Russian case ending may begin.
fn endings(word: &str) -> impl Iterator<Item = (&str, &str)> {
    ENDINGS
        .iter()
        .filter_map(move |ending| Some((word.strip_suffix(ending)?, *ending)))
}

/// How far a word of this many sounds may be from what was heard. In a short
/// one nearly any change makes another word.
fn allowed(sounds: usize) -> u32 {
    match sounds {
        0..=3 => 0,
        4 => 1,
        5 => 2,
        // Less than a consonant: "весело" isn't "Vercel".
        6 => 3,
        7 => 4,
        _ => 6,
    }
}

fn closest(heard: &[char], keys: &[Vec<char>], allowed: impl Fn(usize) -> u32) -> Option<u32> {
    keys.iter()
        .filter_map(|key| {
            let limit = allowed(key.len());
            // People get the beginning of a name right.
            let first = swap(*heard.first()?, *key.first()?);
            // Every sound more or less costs at least two.
            if first > 2 || heard.len().abs_diff(key.len()) as u32 * 2 > limit {
                return None;
            }
            Some(distance(heard, key)).filter(|cost| *cost <= limit)
        })
        .min()
}

fn swap(a: char, b: char) -> u32 {
    if a == b {
        return 0;
    }
    match (a.min(b), a.max(b)) {
        ('e', 'i') => 1,
        ('a', 'o')
        | ('b', 'p')
        | ('f', 'v')
        | ('g', 'k')
        | ('d', 't')
        | ('s', 'z')
        | ('j', 'w') => 2,
        ('a', 'e') => 4,
        (a, b) if a.is_numeric() || b.is_numeric() => 100,
        _ => 6,
    }
}

fn drop_cost(sound: char) -> u32 {
    match sound {
        // Said weakly, and written or not.
        'i' | 'h' => 2,
        _ if sound.is_numeric() => 100,
        _ => 4,
    }
}

/// The edit distance, where close sounds are cheap to change.
fn distance(a: &[char], b: &[char]) -> u32 {
    let mut row: Vec<u32> = std::iter::once(0)
        .chain(b.iter().scan(0, |sum, sound| {
            *sum += drop_cost(*sound);
            Some(*sum)
        }))
        .collect();
    for &x in a {
        let mut diagonal = row[0];
        row[0] += drop_cost(x);
        for (j, &y) in b.iter().enumerate() {
            let cost = (diagonal + swap(x, y))
                .min(row[j + 1] + drop_cost(x))
                .min(row[j] + drop_cost(y));
            diagonal = std::mem::replace(&mut row[j + 1], cost);
        }
    }
    row[b.len()]
}

/// The ways to read an English spelling aloud. The plain one says every letter.
#[derive(Clone, Copy, Default)]
struct Reading {
    /// "gen" as in "generic".
    soft_g: bool,
    /// The last e isn't said: "Stripe".
    silent_e: bool,
    /// And makes the vowel before it long.
    long_vowel: bool,
    /// "a" as in "Slack", which Russian writes with "э". Never in "ya".
    flat_a: bool,
    /// "u" as in "Hub".
    open_u: bool,
}

fn readings(word: &str) -> Vec<Vec<char>> {
    let bits = 0..32u8;
    let keys: HashSet<Vec<char>> = bits
        .map(|bit| {
            let on = |n: u8| bit & (1 << n) != 0;
            sounds(
                word,
                Reading {
                    soft_g: on(0),
                    silent_e: on(1),
                    long_vowel: on(2),
                    flat_a: on(3),
                    open_u: on(4),
                },
            )
        })
        .collect();
    keys.into_iter().collect()
}

const LATIN_VOWELS: &[char] = &['a', 'e', 'i', 'o', 'u', 'y'];
const RUSSIAN_VOWELS: &[char] = &['а', 'е', 'ё', 'и', 'о', 'у', 'ы', 'э', 'ю', 'я'];

/// `word`, in small letters, as sounds: a few Latin letters, with "w" for
/// "sh", "q" for "ch" and "j" for "zh". Empty if it's in another alphabet.
fn sounds(word: &str, reading: Reading) -> Vec<char> {
    let letters: Vec<char> = word.chars().collect();
    let mut sounds: Vec<char> = Vec::with_capacity(letters.len() + 2);
    let at = |i: usize| letters.get(i).copied().unwrap_or(' ');
    let last = letters.len().saturating_sub(1);
    let silent_e = reading.silent_e
        && last >= 3
        && at(last) == 'e'
        && at(last - 1).is_ascii_alphabetic()
        && !LATIN_VOWELS.contains(&at(last - 1));
    let mut i = 0;
    while i < letters.len() {
        let (this, next) = (at(i), at(i + 1));
        let long = silent_e && reading.long_vowel && i + 2 == last;
        let mut taken = 1;
        let said: &str = match this {
            'e' if silent_e && i == last => "",
            's' if next == 'h' => {
                taken = 2;
                "w"
            }
            't' if next == 'c' && at(i + 2) == 'h' => {
                taken = 3;
                "q"
            }
            'c' if next == 'h' => {
                taken = 2;
                "q"
            }
            'c' if next == 'k' => {
                taken = 2;
                "k"
            }
            'p' if next == 'h' => {
                taken = 2;
                "f"
            }
            't' if next == 'h' => {
                taken = 2;
                "t"
            }
            'k' if next == 'h' => {
                taken = 2;
                "h"
            }
            'z' if next == 'h' => {
                taken = 2;
                "j"
            }
            'q' if next == 'u' => {
                taken = 2;
                "kv"
            }
            'o' if next == 'o' => {
                taken = 2;
                "u"
            }
            'e' if next == 'e' => {
                taken = 2;
                "i"
            }
            'c' if matches!(next, 'e' | 'i' | 'y') => "s",
            'c' | 'q' => "k",
            'g' if reading.soft_g && matches!(next, 'e' | 'i' | 'y') => "dj",
            'j' => "dj",
            'w' => "v",
            'x' => "ks",
            'y' if LATIN_VOWELS.contains(&next) => "",
            'y' => "i",
            'a' if long => "ei",
            'i' if long => "ai",
            'o' if long => "ou",
            'a' if reading.flat_a && i != last && (i == 0 || at(i - 1) != 'y') => "e",
            'u' if reading.open_u => "a",
            'a'..='z' | '0'..='9' => {
                sounds.push(this);
                ""
            }
            'а' | 'я' => "a",
            'б' => "b",
            'в' => "v",
            'г' => "g",
            'д' => "d",
            'е' | 'э' => "e",
            'ё' | 'о' => "o",
            'ж' => "j",
            'з' => "z",
            'й' if RUSSIAN_VOWELS.contains(&next) => "",
            'и' | 'й' | 'ы' => "i",
            'к' => "k",
            'л' => "l",
            'м' => "m",
            'н' => "n",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'у' | 'ю' => "u",
            'ф' => "f",
            'х' => "h",
            'ц' => "ts",
            'ч' => "q",
            'ш' | 'щ' => "w",
            'ъ' | 'ь' => "",
            _ => return Vec::new(),
        };
        sounds.extend(said.chars());
        i += taken;
    }
    // Double letters sound like one; "11" isn't "1".
    sounds.dedup_by(|a, b| a == b && !a.is_numeric());
    sounds
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(text: &str, words: &[DictionaryWord]) -> String {
        super::apply(text, words, &ExactNames::default())
    }

    fn word(word: &str, heard: &[&str]) -> DictionaryWord {
        DictionaryWord {
            word: word.into(),
            heard: heard.iter().map(|h| h.to_string()).collect(),
        }
    }

    /// Checks `cases` against a dictionary of words with nothing added to them.
    fn check(words: &[&str], cases: &[(&str, &str)]) {
        let words: Vec<_> = words.iter().map(|w| word(w, &[])).collect();
        for (heard, written) in cases {
            assert_eq!(apply(heard, &words), *written, "{heard}");
        }
    }

    #[test]
    fn a_word_is_found_however_it_was_heard() {
        check(
            &["Voyk"],
            &[
                ("Voik", "Voyk"),
                ("Voyko", "Voyk"),
                ("Voyka", "Voyk"),
                ("войк", "Voyk"),
                ("Воик", "Voyk"),
                ("Войка", "Voyk"),
                ("открой войк, пожалуйста", "открой Voyk, пожалуйста"),
                ("в войке и под войком", "в Voyk и под Voyk"),
                ("VOYK", "Voyk"),
            ],
        );
    }

    #[test]
    fn longer_names_may_be_heard_less_exactly() {
        check(
            &["Revendler", "Orvaigen", "Kubernetes", "Stripe", "Slack"],
            &[
                ("ревендлер", "Revendler"),
                ("ривендлэр", "Revendler"),
                ("в ревендлере", "в Revendler"),
                ("ре вендлер", "Revendler"),
                ("орвайген", "Orvaigen"),
                ("орваиген", "Orvaigen"),
                ("орвайджен", "Orvaigen"),
                ("Orvajen", "Orvaigen"),
                ("в кубернетисе", "в Kubernetes"),
                ("кубернетес", "Kubernetes"),
                ("страйп", "Stripe"),
                ("слэк и слак", "Slack и Slack"),
            ],
        );
    }

    #[test]
    fn other_words_stay() {
        let text = "Мы войдём в войну, а фирма, индекс и редьки: Да, то есть заика.\n\
                    Send it to the team, then go.  Два пробела.";
        check(
            &[
                "Voyk", "Figma", "Yandex", "Redis", "Dato", "Zaik", "Go", "Vercel",
            ],
            &[
                (
                    "фирма, индекс, редьки, да то есть",
                    "фирма, индекс, редьки, да то есть",
                ),
                ("войдём в войну", "войдём в войну"),
                ("весело и веселье", "весело и веселье"),
            ],
        );
        assert_eq!(apply(text, &[word("Voyk", &[]), word("Figma", &[])]), text);
        assert_eq!(apply(text, &[]), text);
    }

    #[test]
    fn the_words_around_a_name_stay() {
        check(
            &["Interlink", "Voyk", "Avito"],
            &[
                ("и интерлинк", "и Interlink"),
                ("войк а потом войк к нам", "Voyk а потом Voyk к нам"),
                ("а авито", "а Avito"),
                ("войк.\nВойк", "Voyk.\nVoyk"),
            ],
        );
    }

    #[test]
    fn a_name_heard_as_several_words_is_one() {
        check(
            &["OpenAI", "Open", "MacBook Pro", "Node.js", "GPT-4"],
            &[
                ("the Open AI model", "the OpenAI model"),
                ("open it", "Open it"),
                ("my mac book pro.", "my MacBook Pro."),
                ("node js and Node.js", "Node.js and Node.js"),
                ("gpt 4", "GPT-4"),
                ("GPT-5 and gpt 44", "GPT-5 and gpt 44"),
                ("Open. AI", "Open. AI"),
                ("Это node.js.", "Это Node.js."),
            ],
        );
    }

    #[test]
    fn what_the_user_added_always_counts() {
        let words = [
            word("Voyk", &["воин", "вой к"]),
            word("R&D", &["эр энд ди"]),
            word("C++", &["си плюс плюс"]),
        ];
        for (heard, written) in [
            ("Воин пришёл", "Voyk пришёл"),
            ("это вой к", "это Voyk"),
            ("в эр энд ди", "в R&D"),
            ("на си плюс плюс", "на C++"),
            ("C, C++ и R&D", "C, C++ и R&D"),
        ] {
            assert_eq!(apply(heard, &words), written, "{heard}");
        }
    }

    #[test]
    fn a_sentence_keeps_its_capital() {
        let words = [
            word("as soon as possible", &["asap", "Эйсап"]),
            word("как можно скорее", &["кмс"]),
            word("npm", &["Эн пи эм"]),
            word("кафка", &[]),
            word("iPhone", &["айфон"]),
            word("C++", &["си плюс плюс"]),
            word(".NET", &["дотнет"]),
            word("1c", &["один эс"]),
        ];
        for (heard, written) in [
            (
                "As soon as possible, call me",
                "As soon as possible, call me",
            ),
            ("Asap, please", "As soon as possible, please"),
            ("Кмс позвони", "Как можно скорее позвони"),
            (
                "Да. Эйсап! Кмс? ASAP",
                "Да. As soon as possible! Как можно скорее? As soon as possible",
            ),
            ("Ну… Npm", "Ну… Npm"),
            ("Да\nЭн пи эм упал", "Да\nNpm упал"),
            ("Кафку подними", "Кафку подними"),
            (
                "«Кмс», (Кмс) и «Да.» Кмс",
                "«Как можно скорее», (как можно скорее) и «Да.» Как можно скорее",
            ),
            // Not at the beginning, or not heard with a capital.
            (
                "Do it ASAP, call Npm",
                "Do it as soon as possible, call npm",
            ),
            ("Да, Кмс", "Да, как можно скорее"),
            ("asap. кмс", "as soon as possible. как можно скорее"),
            // Written on purpose.
            ("Айфон упал. Айфон", "iPhone упал. iPhone"),
            ("Си плюс плюс", "C++"),
            ("Дотнет", ".NET"),
            ("Один эс", "1c"),
            // Addresses.
            ("Npm.io и Https://npm.io", "Npm.io и Https://npm.io"),
        ] {
            assert_eq!(apply(heard, &words), written, "{heard}");
        }
    }

    #[test]
    fn a_russian_word_keeps_its_ending() {
        check(
            &["Кафка", "Кубернетис"],
            &[
                ("в кафке", "в Кафке"),
                ("через Kafka", "через Кафка"),
                ("кафку и кафка", "Кафку и Кафка"),
                ("в кубернетесе", "в Кубернетисе"),
            ],
        );
        check(&["Kafka"], &[("в кафке", "в Kafka")]);
    }

    #[test]
    fn addresses_stay() {
        check(
            &["Voyk"],
            &[
                ("me@voik.io", "me@voik.io"),
                ("voik@mail.com", "voik@mail.com"),
                ("voik.io", "voik.io"),
                ("(voik.io).", "(voik.io)."),
                ("https://voik.io/a", "https://voik.io/a"),
                ("voik-app.io", "voik-app.io"),
                ("a/voik.txt", "a/voik.txt"),
                ("/voik", "/voik"),
                ("my_voik", "my_voik"),
                ("Открой войк.", "Открой Voyk."),
                ("войк... войк-2.0", "Voyk... Voyk-2.0"),
            ],
        );
    }

    #[test]
    fn other_alphabets_are_matched_by_letters_only() {
        check(
            &["東京", "Zoë"],
            &[("東京", "東京"), ("京都", "京都"), ("zoë", "Zoë")],
        );
    }

    #[test]
    fn the_list_is_saved_tidy() {
        let tidied = tidy(vec![
            word("  Voyk ", &["войк", " Войк", "", "!"]),
            word("", &["x"]),
            word("voyk", &["воин"]),
        ]);
        assert_eq!(tidied, Ok(vec![word("Voyk", &["войк", "воин"])]));
        assert!(tidy(vec![word(&"a".repeat(MAX_CHARS + 1), &[])]).is_err());
        assert!(tidy(vec![word("<unk>", &[])]).is_err());
        let many = (0..=MAX_WORDS)
            .map(|n| word(&format!("w{n}"), &[]))
            .collect();
        assert!(tidy(many).is_err());
    }

    #[test]
    fn hidden_characters_and_commas_are_refused() {
        assert_eq!(tidy(vec![word("Voyk", &["вои\u{306}к", "войк"])]), {
            Ok(vec![word("Voyk", &["войк"])])
        });
        for hidden in ["Vo\u{200b}yk", "Vo\u{202e}yk", "Voyk\u{feff}", "Vo\u{7}yk"] {
            assert_eq!(tidy(vec![word(hidden, &[])]), Err("not-a-word".into()));
        }
        assert!(tidy(vec![word("Voyk, Inc.", &["вой, инк"])]).is_err());
        assert!(tidy(vec![word("Voyk, Inc.", &["вой инк"])]).is_ok());
    }

    #[test]
    fn one_bad_word_in_a_file_takes_no_other_with_it() {
        let found = usable(vec![
            word("Voyk", &["воин", "<unk>", "вой, ка", "вой"]),
            word("<unk>", &["x"]),
            word("voyk", &["войка"]),
        ]);
        assert_eq!(found, [word("Voyk", &["воин", "вой", "войка"])]);
        let many: Vec<_> = (0..MAX_WORDS * 2)
            .map(|n| word(&format!("w{n}"), &[]))
            .collect();
        assert_eq!(usable(many).len(), MAX_WORDS);
    }

    #[test]
    fn a_change_leaves_alone_what_was_added_meanwhile() {
        let before = word("Voyk", &["воин", "вой"]);
        let after = word("VOYK", &["вой", "войка"]);
        let mut words = vec![
            word("Interlink", &[]),
            word("Voyk", &["воин", "вой", "бойк"]),
        ];
        change(&mut words, &before, after.clone()).unwrap();
        assert_eq!(
            words,
            [
                word("Interlink", &[]),
                word("VOYK", &["вой", "бойк", "войка"])
            ]
        );

        remove(&mut words, "voyk");
        assert_eq!(words, [word("Interlink", &[])]);
        change(&mut words, &before, after.clone()).unwrap();
        assert_eq!(words[0], after);
        assert!(change(&mut words, &before, word(" ", &[])).is_err());
    }

    #[test]
    fn a_known_word_keeps_what_it_is_heard_as() {
        let mut words = vec![word("Interlink", &[]), word("Voyk", &["воин"])];
        add(&mut words, word(" voyk ", &["вой"])).unwrap();
        assert_eq!(
            words,
            [word("voyk", &["воин", "вой"]), word("Interlink", &[])]
        );
        assert!(add(&mut words, word("!", &[])).is_err());
    }

    #[test]
    fn a_long_dictation_with_a_full_list_is_quick() {
        let words: Vec<_> = (0..MAX_WORDS)
            .map(|n| {
                let c = |k: usize| (b'a' + (n / 26usize.pow(k as u32) % 26) as u8) as char;
                word(&format!("{}rna{}ke{}", c(0), c(1), c(2)), &[])
            })
            .collect();
        let text = "мы обсудили новый план работы и решили вернуться к нему ".repeat(100);
        let started = std::time::Instant::now();
        apply(&text, &words);
        let took = started.elapsed();
        println!("{} words of text took {took:?}", text.split(' ').count());
        assert!(took.as_secs() < 5, "{took:?}");
    }

    fn names() -> ExactNames {
        ExactNames::new(&[
            word("GitHub", &["гитхаб", "гит хаб", "гитхабе", "github"]),
            word("n8n", &["эн эйт эн"]),
            word("Hub", &["хаб"]),
        ])
        .unwrap()
    }

    #[test]
    fn names_take_the_place_only_of_exactly_what_they_are_heard_as() {
        for (heard, written) in [
            ("Это на гитхабе.", "Это на GitHub."),
            ("Гит хаб, Гит-Хаб и хаб", "GitHub, GitHub и Hub"),
            ("Github: эн эйт эн", "GitHub: n8n"),
            // At the beginning too, as the name is written.
            ("Эн эйт эн упал", "n8n упал"),
            // What only sounds like it stays.
            ("гитхабы, гетхаб, гид хаб", "гитхабы, гетхаб, гид Hub"),
            ("гит, хаб", "гит, Hub"),
            // And so do addresses.
            (
                "github.com/a гитхаб@a.ru a/github",
                "github.com/a гитхаб@a.ru a/github",
            ),
        ] {
            assert_eq!(super::apply(heard, &[], &names()), written, "{heard}");
        }
    }

    #[test]
    fn the_users_words_come_before_the_names() {
        let words = [word("Гитхаб", &[]), word("Voyk", &["эн"])];
        assert_eq!(
            super::apply("гитхаб, эн эйт эн, хаб", &words, &names()),
            "Гитхаб, Voyk эйт Voyk, Hub"
        );
    }

    #[test]
    fn one_thing_heard_is_one_name() {
        let refused = [
            vec![word("A", &["а"]), word("B", &["А"])],
            vec![word("A", &["а б", "а-б"])],
            vec![word("A", &["а"]), word("a", &["б"])],
            vec![word("A", &["..."])],
            vec![word("...", &["а"])],
        ];
        for entries in refused {
            assert_eq!(ExactNames::new(&entries), None, "{entries:?}");
        }
    }
}
