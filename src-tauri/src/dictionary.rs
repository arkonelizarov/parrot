//! The user's own words. Whatever a word was heard as, the text gets it the
//! way the user writes it.
//!
//! Recognition writes a name it doesn't know by ear, in either alphabet, so
//! words are compared by their sounds, which are the same for "Voyk" and
//! "Войк". What still comes out wrong can be added to a word as heard.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use specta::Type;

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
    if phrase.chars().count() > MAX_CHARS {
        return Err("too-long".into());
    }
    // The engine refuses a whole dictation over a word like "<unk>".
    if phrase.contains(['<', '>', '[', ']']) || phrase.chars().any(char::is_control) {
        return Err("not-a-word".into());
    }
    Ok(phrase)
}

/// `text` with everything that was meant as one of `words` written like it.
pub fn apply(text: &str, words: &[DictionaryWord]) -> String {
    if words.is_empty() {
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
    // The best word for the tokens from each one on.
    let found: Vec<Option<Match>> = (0..tokens.len())
        .map(|start| best_from(text, &tokens, &keys, start, longest, &dictionary))
        .collect();

    let mut result = String::with_capacity(text.len());
    let (mut written, mut at) = (0, 0);
    while at < tokens.len() {
        let Some(this) = &found[at] else {
            at += 1;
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
        result.push_str(&text[written..tokens[at].start]);
        result.push_str(&this.written);
        at += this.tokens;
        written = tokens[at - 1].end;
        // "C++" is there already: don't write its "++" twice.
        written += this.already_after;
    }
    result.push_str(&text[written..]);
    result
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

fn best_from(
    text: &str,
    tokens: &[Token],
    keys: &[Vec<char>],
    start: usize,
    longest: usize,
    dictionary: &[Compiled],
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
        // Part of an address.
        if text[..window[0].start].ends_with(['@', '.', '_'])
            || text[window[count - 1].end..].starts_with(['@', '_'])
        {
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
            let mut heard = |cost: Option<u32>, extra: u32, written: String| {
                if let Some(cost) = cost {
                    offer(Match {
                        cost: SOUNDS_SAME + cost + extra,
                        tokens: count,
                        written,
                        already_after: 0,
                    });
                }
            };
            if count > 1 {
                // Short words side by side add up to anything: "да то".
                if count <= MAX_SPLIT && key.len() >= 6 {
                    let allowed = match key.len() {
                        ..=6 => 0,
                        7 => 1,
                        _ => 2,
                    };
                    let cost = closest(&key, &entry.keys, |_| allowed);
                    heard(cost, 0, entry.word.to_string());
                }
                continue;
            }
            heard(
                closest(&key, &entry.keys, allowed),
                0,
                entry.word.to_string(),
            );
            for (stem, ending) in endings(&window[0].lower) {
                let key = sounds(stem, Reading::default());
                if key.len() < 4 {
                    continue;
                }
                let cost = closest(&key, &entry.keys, allowed);
                heard(cost, WITH_ENDING, entry.with_ending(ending, false));
                let cost = closest(&key, &entry.stems, allowed);
                heard(cost, WITH_ENDING, entry.with_ending(ending, true));
            }
        }
    }
    best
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
            if first > 2 || heard.len().abs_diff(key.len()) > 3 {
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
}
