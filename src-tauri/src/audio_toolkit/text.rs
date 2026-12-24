use natural::phonetics::soundex;
use once_cell::sync::Lazy;
use regex::{Match, Regex};
use std::ops::Range;
use strsim::levenshtein;

/// Builds an n-gram string by cleaning and concatenating words
///
/// Strips punctuation from each word, lowercases, and joins without spaces.
/// This allows matching "Charge B" against "ChargeBee".
fn build_ngram(words: &[&str]) -> String {
    words
        .iter()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .collect::<Vec<_>>()
        .concat()
}

/// Finds the best matching custom word for a candidate string
///
/// Uses Levenshtein distance and Soundex phonetic matching to find
/// the best match above the given threshold.
///
/// # Arguments
/// * `candidate` - The cleaned/lowercased candidate string to match
/// * `custom_words` - Original custom words (for returning the replacement)
/// * `custom_words_nospace` - Custom words with spaces removed, lowercased (for comparison)
/// * `threshold` - Maximum similarity score to accept
///
/// # Returns
/// The best matching custom word and its score, if any match was found
fn find_best_match<'a>(
    candidate: &str,
    custom_words: &'a [String],
    custom_words_nospace: &[String],
    threshold: f64,
) -> Option<(&'a String, f64)> {
    if candidate.is_empty() || candidate.len() > 50 {
        return None;
    }

    let mut best_match: Option<&String> = None;
    let mut best_score = f64::MAX;

    for (i, custom_word_nospace) in custom_words_nospace.iter().enumerate() {
        // Skip if lengths are too different (optimization + prevents over-matching)
        // Use percentage-based check: max 25% length difference (prevents n-grams from
        // matching significantly shorter custom words, e.g., "openaigpt" vs "openai")
        let len_diff = (candidate.len() as i32 - custom_word_nospace.len() as i32).abs() as f64;
        let max_len = candidate.len().max(custom_word_nospace.len()) as f64;
        let max_allowed_diff = (max_len * 0.25).max(2.0); // At least 2 chars difference allowed
        if len_diff > max_allowed_diff {
            continue;
        }

        // Calculate Levenshtein distance (normalized by length)
        let levenshtein_dist = levenshtein(candidate, custom_word_nospace);
        let max_len = candidate.len().max(custom_word_nospace.len()) as f64;
        let levenshtein_score = if max_len > 0.0 {
            levenshtein_dist as f64 / max_len
        } else {
            1.0
        };

        // Calculate phonetic similarity using Soundex
        let phonetic_match = soundex(candidate, custom_word_nospace);

        // Combine scores: favor phonetic matches, but also consider string similarity
        let combined_score = if phonetic_match {
            levenshtein_score * 0.3 // Give significant boost to phonetic matches
        } else {
            levenshtein_score
        };

        // Accept if the score is good enough (configurable threshold)
        if combined_score < threshold && combined_score < best_score {
            best_match = Some(&custom_words[i]);
            best_score = combined_score;
        }
    }

    best_match.map(|m| (m, best_score))
}

/// Applies custom word corrections to transcribed text using fuzzy matching
///
/// This function corrects words in the input text by finding the best matches
/// from a list of custom words using a combination of:
/// - Levenshtein distance for string similarity
/// - Soundex phonetic matching for pronunciation similarity
/// - N-gram matching for multi-word speech artifacts (e.g., "Charge B" -> "ChargeBee")
///
/// # Arguments
/// * `text` - The input text to correct
/// * `custom_words` - List of custom words to match against
/// * `threshold` - Maximum similarity score to accept (0.0 = exact match, 1.0 = any match)
///
/// # Returns
/// The corrected text with custom words applied
pub fn apply_custom_words(text: &str, custom_words: &[String], threshold: f64) -> String {
    if custom_words.is_empty() {
        return text.to_string();
    }

    // Pre-compute lowercase versions to avoid repeated allocations
    let custom_words_lower: Vec<String> = custom_words.iter().map(|w| w.to_lowercase()).collect();

    // Pre-compute versions with spaces removed for n-gram comparison
    let custom_words_nospace: Vec<String> = custom_words_lower
        .iter()
        .map(|w| w.replace(' ', ""))
        .collect();

    let words: Vec<&str> = text.split_whitespace().collect();
    let mut result = Vec::new();
    let mut i = 0;

    while i < words.len() {
        let mut matched = false;

        // Try n-grams from longest (3) to shortest (1) - greedy matching
        for n in (1..=3).rev() {
            if i + n > words.len() {
                continue;
            }

            let ngram_words = &words[i..i + n];
            let ngram = build_ngram(ngram_words);

            if let Some((replacement, _score)) =
                find_best_match(&ngram, custom_words, &custom_words_nospace, threshold)
            {
                // Extract punctuation from first and last words of the n-gram
                let (prefix, _) = extract_punctuation(ngram_words[0]);
                let (_, suffix) = extract_punctuation(ngram_words[n - 1]);

                // Preserve case from first word
                let corrected = preserve_case_pattern(ngram_words[0], replacement);

                result.push(format!("{}{}{}", prefix, corrected, suffix));
                i += n;
                matched = true;
                break;
            }
        }

        if !matched {
            result.push(words[i].to_string());
            i += 1;
        }
    }

    result.join(" ")
}

/// Preserves the case pattern of the original word when applying a replacement
fn preserve_case_pattern(original: &str, replacement: &str) -> String {
    if original.chars().all(|c| c.is_uppercase()) {
        replacement.to_uppercase()
    } else if original.chars().next().is_some_and(|c| c.is_uppercase()) {
        let mut chars: Vec<char> = replacement.chars().collect();
        if let Some(first_char) = chars.get_mut(0) {
            *first_char = first_char.to_uppercase().next().unwrap_or(*first_char);
        }
        chars.into_iter().collect()
    } else {
        replacement.to_string()
    }
}

/// Extracts punctuation prefix and suffix from a word
fn extract_punctuation(word: &str) -> (&str, &str) {
    let prefix_end = word.chars().take_while(|c| !c.is_alphanumeric()).count();
    let suffix_start = word
        .char_indices()
        .rev()
        .take_while(|(_, c)| !c.is_alphanumeric())
        .count();

    let prefix = if prefix_end > 0 {
        &word[..prefix_end]
    } else {
        ""
    };

    let suffix = if suffix_start > 0 {
        &word[word.len() - suffix_start..]
    } else {
        ""
    };

    (prefix, suffix)
}

const FRENCH_HESITATIONS: &str = "e+u+h+|h+e+u+|h+u+m+|h+m+|m{2,}h+";
const ENGLISH_HESITATIONS: &str = "u+h+|u+m+|u+h+m+|e+r+m+|h+m+|m{2,}";

static FRENCH_PATTERN: Lazy<Regex> = Lazy::new(|| whole_words(FRENCH_HESITATIONS));
static ENGLISH_PATTERN: Lazy<Regex> = Lazy::new(|| whole_words(ENGLISH_HESITATIONS));
static FRENCH_AND_ENGLISH_PATTERN: Lazy<Regex> =
    Lazy::new(|| whole_words(&format!("{FRENCH_HESITATIONS}|{ENGLISH_HESITATIONS}")));

fn whole_words(alternatives: &str) -> Regex {
    Regex::new(&format!(r"(?i)\b(?:{alternatives})\b")).unwrap()
}

/// "pt" for "pt-BR".
pub fn base_language(lang: &str) -> &str {
    lang.split(['-', '_']).next().unwrap_or(lang)
}

/// The hesitation sounds of a dictation in `lang`, elongations included. The rule is
/// shared with iOS (getdictus/dictus-ios#1376). `None` for the languages that use the
/// word lists of [`get_filler_words_for_language`].
fn hesitation_pattern(lang: &str) -> Option<&'static Regex> {
    match base_language(lang) {
        "fr" => Some(&FRENCH_PATTERN),
        "en" => Some(&ENGLISH_PATTERN),
        "auto" | "" => Some(&FRENCH_AND_ENGLISH_PATTERN),
        _ => None,
    }
}

/// How much a punctuation mark separates. The stronger of the marks on both sides of a
/// removed sound stays.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Strength {
    None,
    Light,
    Medium,
    SentenceEnd,
}

fn is_light_mark(c: char) -> bool {
    matches!(c, ',' | '—' | '–')
}

fn is_mark(c: char) -> bool {
    is_light_mark(c) || matches!(c, '.' | ';' | ':' | '!' | '?' | '…')
}

fn is_closing(c: char) -> bool {
    matches!(c, '»' | '”' | '"' | ')' | ']')
}

/// Whether what follows `before` opens the text, a quote or a parenthesis.
fn is_opening(before: &str) -> bool {
    let before = before.trim_end();
    if before.ends_with(['«', '“', '(', '[']) || !before.contains(char::is_alphanumeric) {
        return true;
    }
    before
        .strip_suffix('"')
        .is_some_and(|b| b.ends_with(char::is_whitespace))
}

fn strength_before(before: &str) -> Strength {
    let before = before.trim_end();
    match before.trim_end_matches(is_closing).chars().next_back() {
        Some('.' | '!' | '?' | '…') => Strength::SentenceEnd,
        _ => match before.chars().next_back() {
            Some(';' | ':') => Strength::Medium,
            Some(c) if is_light_mark(c) => Strength::Light,
            _ => Strength::None,
        },
    }
}

/// `marks` follow the removed sound, `next` follows them. "euh... peut-être" trails off
/// inside a sentence, so that ellipsis belongs to the sound.
fn strength_after(marks: &str, next: &str) -> Strength {
    let ellipsis = marks.contains('…') || marks.contains("..");
    if marks.is_empty() {
        Strength::None
    } else if marks.contains(['!', '?']) {
        Strength::SentenceEnd
    } else if ellipsis && next.starts_with(char::is_lowercase) {
        Strength::Light
    } else if ellipsis || marks.contains('.') {
        Strength::SentenceEnd
    } else if marks.contains([';', ':']) {
        Strength::Medium
    } else {
        Strength::Light
    }
}

/// Whether the match is a piece of a longer token: "uh-huh", "l'euh", "www.uh.edu".
fn is_inside_token(text: &str, start: usize, end: usize) -> bool {
    let joins = |c: char| matches!(c, '-' | '‑' | '\'' | '’' | '.' | '@' | '/');
    let mut before = text[..start].chars().rev();
    let mut after = text[end..].chars();
    let joined_before = match (before.next(), before.next()) {
        // "bon.Euh" is two sentences with a missing space.
        (Some('.'), Some(c)) => {
            c.is_alphanumeric() && !text[start..].starts_with(char::is_uppercase)
        }
        (Some(mark), Some(c)) => joins(mark) && c.is_alphanumeric(),
        _ => false,
    };
    let joined_after = match (after.next(), after.next()) {
        (Some('.'), Some(c)) => c.is_alphanumeric() && !c.is_uppercase(),
        (Some(mark), Some(c)) => joins(mark) && c.is_alphanumeric(),
        _ => false,
    };
    joined_before || joined_after
}

/// In capitals these are names, not sounds: "HM Treasury", "UM Montpellier".
const NAMES_IN_CAPITALS: &[&str] = &["HM", "MM", "UH", "UM"];

/// Whether the match is a unit, as in "5 mm".
fn is_unit(text: &str, sound: &Match) -> bool {
    matches!(sound.as_str(), "mm" | "hm")
        && text[..sound.start()].trim_end().ends_with(char::is_numeric)
}

/// Where the user's custom words stand in `text`.
fn custom_word_ranges(text: &str, custom_words: &[String]) -> Vec<Range<usize>> {
    custom_words
        .iter()
        .map(|word| word.trim())
        .filter(|word| !word.is_empty())
        .filter_map(|word| {
            // "Hum!" ends on its own boundary.
            let edge = |c: Option<char>| match c {
                Some(c) if c.is_alphanumeric() => r"\b",
                _ => "",
            };
            let (start, end) = (edge(word.chars().next()), edge(word.chars().next_back()));
            Regex::new(&format!("(?i){start}{}{end}", regex::escape(word))).ok()
        })
        .flat_map(|pattern| {
            pattern
                .find_iter(text)
                .map(|m| m.range())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Removes the sounds `pattern` finds and repairs the punctuation and the capital around
/// them. A text with nothing but such sounds becomes empty.
fn remove_hesitations(text: &str, pattern: &Regex, custom_words: &[String]) -> String {
    let custom_ranges = custom_word_ranges(text, custom_words);
    let is_custom = |at: usize| custom_ranges.iter().any(|range| range.contains(&at));

    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    // The removed sound carried the capital of its sentence: the next word takes it.
    let mut capitalize = false;

    let copy = |out: &mut String, capitalize: &mut bool, from: usize, to: usize| {
        let segment = &text[from..to];
        let word = segment.find(char::is_alphanumeric).map(|i| from + i);
        if let (true, Some(at)) = (*capitalize, word) {
            *capitalize = false;
            let rest = &text[at..];
            let word_len = rest
                .find(|c: char| !c.is_alphanumeric())
                .unwrap_or(rest.len());
            // "iPhone" keeps its own capitals.
            if !is_custom(at) && !rest[..word_len].contains(char::is_uppercase) {
                let first_len = rest.chars().next().map_or(0, char::len_utf8);
                out.push_str(&text[from..at]);
                out.push_str(&rest[..first_len].to_uppercase());
                out.push_str(&text[at + first_len..to]);
                return;
            }
        }
        out.push_str(segment);
    };

    for sound in pattern.find_iter(text) {
        if is_custom(sound.start())
            || NAMES_IN_CAPITALS.contains(&sound.as_str())
            || is_unit(text, &sound)
            || is_inside_token(text, sound.start(), sound.end())
        {
            continue;
        }
        copy(&mut out, &mut capitalize, copied, sound.start());

        let after = &text[sound.end()..];
        let unspaced = after.trim_start();
        let mut marks = &unspaced[..unspaced.find(|c| !is_mark(c)).unwrap_or(unspaced.len())];
        // The period of " .NET" or " .5" belongs to the next word.
        if marks == "."
            && unspaced.len() < after.len()
            && unspaced[1..].starts_with(char::is_alphanumeric)
        {
            marks = "";
        }
        let tail = if marks.is_empty() {
            after
        } else {
            &unspaced[marks.len()..]
        };
        let next = tail.trim_start();
        copied = text.len() - next.len();

        let opening = is_opening(&out);
        let before = strength_before(&out);
        if sound.as_str().starts_with(char::is_uppercase)
            && (opening || before == Strength::SentenceEnd)
        {
            capitalize = true;
        }
        if opening {
            continue;
        }

        let closes_next = next.starts_with(is_closing) && next.len() == tail.len();
        let at_end = next.is_empty() || next.starts_with(['»', '”', ')', ']']) || closes_next;
        let following = strength_after(marks, next);
        out.truncate(out.trim_end().len());
        if following > before && following > Strength::Light {
            let kept = out
                .trim_end_matches(|c: char| {
                    is_light_mark(c) || matches!(c, ';' | ':') || c.is_whitespace()
                })
                .len();
            out.truncate(kept);
            // French typography: "tu viens, euh ?" keeps its space.
            if unspaced.len() < after.len() && marks.starts_with(['?', '!', ':', ';']) {
                out.push(' ');
            }
            out.push_str(marks);
        } else if at_end && before == Strength::Light {
            let kept = out
                .trim_end_matches(|c: char| is_light_mark(c) || c.is_whitespace())
                .len();
            out.truncate(kept);
        }
        if !next.is_empty() && !closes_next {
            out.push(' ');
        }
    }

    if copied == 0 {
        return text.to_string();
    }
    copy(&mut out, &mut capitalize, copied, text.len());
    if out.contains(char::is_alphanumeric) {
        out
    } else {
        String::new()
    }
}

/// Removes every word of a list, with the comma or period right after it.
fn remove_listed_words<'a>(text: &str, words: impl Iterator<Item = &'a str>) -> String {
    words
        .filter_map(|word| Regex::new(&format!(r"(?i)\b{}\b[,.]?", regex::escape(word))).ok())
        .fold(text.to_string(), |text, pattern| {
            pattern.replace_all(&text, "").into_owned()
        })
}

/// Returns the filler words of the languages that [`hesitation_pattern`] does not cover.
///
/// Some words like "um" and "ha" are real words in certain languages
/// (e.g., Portuguese "um" = "a/an", Spanish "ha" = "has"), so we only
/// include them as fillers for languages where they are truly fillers.
fn get_filler_words_for_language(lang: &str) -> &'static [&'static str] {
    match base_language(lang) {
        "es" => &["ehm", "mmm", "hmm", "hm"],
        "pt" => &["ahm", "hmm", "mmm", "hm"],
        "de" => &["äh", "ähm", "hmm", "hm", "mmm"],
        "it" => &["ehm", "hmm", "mmm", "hm"],
        "cs" => &["ehm", "hmm", "mmm", "hm"],
        "pl" => &["hmm", "mmm", "hm"],
        "tr" => &["hmm", "mmm", "hm"],
        "ru" => &["хм", "ммм", "hmm", "mmm"],
        "uk" => &["хм", "ммм", "hmm", "mmm"],
        "ar" => &["hmm", "mmm"],
        "ja" => &["hmm", "mmm"],
        "ko" => &["hmm", "mmm"],
        "vi" => &["hmm", "mmm", "hm"],
        "zh" => &["hmm", "mmm"],
        // Conservative universal fallback (no "um", "eh", "ha")
        _ => &[
            "uh", "uhm", "umm", "uhh", "uhhh", "ah", "hmm", "hm", "mmm", "mm", "mh", "ehh",
        ],
    }
}

static MULTI_SPACE_PATTERN: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s{2,}").unwrap());

/// Collapses repeated words (3+ repetitions) to a single instance.
/// E.g., "wh wh wh wh" -> "wh", "I I I I" -> "I"
fn collapse_stutters(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return text.to_string();
    }

    let mut result: Vec<&str> = Vec::new();
    let mut i = 0;

    while i < words.len() {
        let word = words[i];
        let word_lower = word.to_lowercase();

        if word_lower.chars().all(|c| c.is_alphabetic()) {
            // Count consecutive repetitions (case-insensitive)
            let mut count = 1;
            while i + count < words.len() && words[i + count].to_lowercase() == word_lower {
                count += 1;
            }

            // If 3+ repetitions, collapse to single instance
            if count >= 3 {
                result.push(word);
                i += count;
            } else {
                result.push(word);
                i += 1;
            }
        } else {
            result.push(word);
            i += 1;
        }
    }

    result.join(" ")
}

/// Filters transcription output by removing filler words and stutter artifacts.
///
/// This function cleans up raw transcription text by:
/// 1. Removing hesitations of the dictation language (or the words of the custom list)
/// 2. Collapsing repeated word stutters (e.g., "wh wh wh" -> "wh")
/// 3. Cleaning up excess whitespace
///
/// # Arguments
/// * `text` - The raw transcription text to filter
/// * `lang` - The language of the transcript (e.g., "en", "pt-BR"), not of the app. `"auto"`
///   when it is unknown: French and English hesitations are both removed.
/// * `custom_filler_words` - Optional user-provided filler word list. `Some(vec)` overrides
///   language defaults; `Some(empty vec)` disables filtering; `None` uses language defaults.
/// * `custom_words` - The user's vocabulary. A hesitation of the French and English defaults
///   that is also one of these words stays.
///
/// # Returns
/// The filtered text with filler words and stutters removed
pub fn filter_transcription_output(
    text: &str,
    lang: &str,
    custom_filler_words: &Option<Vec<String>>,
    custom_words: &[String],
) -> String {
    let without_fillers = match (custom_filler_words, hesitation_pattern(lang)) {
        (Some(words), _) => remove_listed_words(text, words.iter().map(String::as_str)),
        (None, Some(pattern)) => remove_hesitations(text, pattern, custom_words),
        (None, None) => {
            remove_listed_words(text, get_filler_words_for_language(lang).iter().copied())
        }
    };

    // Collapse repeated 1-2 letter words (stutter artifacts like "wh wh wh wh")
    let mut filtered = collapse_stutters(&without_fillers);

    // Clean up multiple spaces to single space
    filtered = MULTI_SPACE_PATTERN.replace_all(&filtered, " ").to_string();

    // Trim leading/trailing whitespace
    filtered.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_apply_custom_words_exact_match() {
        let text = "hello world";
        let custom_words = vec!["Hello".to_string(), "World".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "Hello World");
    }

    #[test]
    fn test_apply_custom_words_fuzzy_match() {
        let text = "helo wrold";
        let custom_words = vec!["hello".to_string(), "world".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "hello world");
    }

    #[test]
    fn test_preserve_case_pattern() {
        assert_eq!(preserve_case_pattern("HELLO", "world"), "WORLD");
        assert_eq!(preserve_case_pattern("Hello", "world"), "World");
        assert_eq!(preserve_case_pattern("hello", "WORLD"), "WORLD");
    }

    #[test]
    fn test_extract_punctuation() {
        assert_eq!(extract_punctuation("hello"), ("", ""));
        assert_eq!(extract_punctuation("!hello?"), ("!", "?"));
        assert_eq!(extract_punctuation("...hello..."), ("...", "..."));
    }

    #[test]
    fn test_empty_custom_words() {
        let text = "hello world";
        let custom_words = vec![];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "hello world");
    }

    #[test]
    fn test_filter_filler_words() {
        let text = "So uhm I was thinking uh about this";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "So I was thinking about this");
    }

    #[test]
    fn test_filter_filler_words_case_insensitive() {
        let text = "UHM this is Uh a test";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "This is a test");
    }

    #[test]
    fn test_filter_filler_words_with_punctuation() {
        let text = "Well, uhm, I think, uh. that's right";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "Well, I think. that's right");
    }

    #[test]
    fn test_filter_cleans_whitespace() {
        let text = "Hello    world   test";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "Hello world test");
    }

    #[test]
    fn test_filter_trims() {
        let text = "  Hello world  ";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "Hello world");
    }

    #[test]
    fn test_filter_combined() {
        let text = "  Uhm, so I was, uh, thinking about this  ";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "So I was, thinking about this");
    }

    #[test]
    fn test_filter_preserves_valid_text() {
        let text = "This is a completely normal sentence.";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "This is a completely normal sentence.");
    }

    #[test]
    fn test_filter_stutter_collapse() {
        let text = "w wh wh wh wh wh wh wh wh wh why";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "w wh why");
    }

    #[test]
    fn test_filter_stutter_short_words() {
        let text = "I I I I think so so so so";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "I think so");
    }

    #[test]
    fn test_filter_stutter_longer_words() {
        let text = "Check data doc doc doc doc documentation.";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "Check data doc documentation.");
    }

    #[test]
    fn test_filter_stutter_mixed_case() {
        let text = "No NO no NO no";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "No");
    }

    #[test]
    fn test_filter_stutter_preserves_two_repetitions() {
        let text = "no no is fine";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "no no is fine");
    }

    #[test]
    fn test_filter_english_removes_um() {
        let text = "um I think um this is good";
        let result = filter_transcription_output(text, "en", &None, &[]);
        assert_eq!(result, "I think this is good");
    }

    #[test]
    fn test_filter_portuguese_preserves_um() {
        // "um" means "a/an" in Portuguese
        let text = "um gato bonito";
        let result = filter_transcription_output(text, "pt", &None, &[]);
        assert_eq!(result, "um gato bonito");
    }

    #[test]
    fn test_filter_spanish_preserves_ha() {
        // "ha" means "has" in Spanish
        let text = "ha sido un buen día";
        let result = filter_transcription_output(text, "es", &None, &[]);
        assert_eq!(result, "ha sido un buen día");
    }

    #[test]
    fn test_filter_language_code_with_region() {
        // "pt-BR" should normalize to "pt"
        let text = "um gato bonito";
        let result = filter_transcription_output(text, "pt-BR", &None, &[]);
        assert_eq!(result, "um gato bonito");
    }

    #[test]
    fn test_filter_custom_filler_words_override() {
        let custom = Some(vec!["okay".to_string(), "right".to_string()]);
        let text = "okay so I think right this works";
        let result = filter_transcription_output(text, "en", &custom, &[]);
        assert_eq!(result, "so I think this works");
    }

    #[test]
    fn test_filter_custom_filler_words_empty_disables() {
        let custom = Some(vec![]);
        let text = "So uhm I was thinking uh about this";
        let result = filter_transcription_output(text, "en", &custom, &[]);
        // No filler words removed since custom list is empty
        assert_eq!(result, "So uhm I was thinking uh about this");
    }

    #[test]
    fn test_filter_unknown_language_uses_fallback() {
        let text = "uh I think uhm this works";
        let result = filter_transcription_output(text, "xx", &None, &[]);
        assert_eq!(result, "I think this works");
    }

    #[test]
    fn test_filter_fallback_does_not_remove_um() {
        // Fallback (unknown language) should not remove "um" since it's a real word in some languages
        let text = "um I think this works";
        let result = filter_transcription_output(text, "xx", &None, &[]);
        assert_eq!(result, "um I think this works");
    }

    /// Filters with the default list of `lang` and no custom word.
    fn filter(text: &str, lang: &str) -> String {
        filter_transcription_output(text, lang, &None, &[])
    }

    #[test]
    fn hesitations_french_each_sound_and_elongation() {
        for sound in [
            "euh", "euhh", "euuuh", "Euh", "EUH", "heu", "heuuu", "hum", "hummm", "huum", "hm",
            "hmm", "hmmm", "mmh", "mmhh", "mmmh",
        ] {
            for lang in ["fr", "fr-CA", "auto"] {
                assert_eq!(
                    filter(&format!("je {sound} pense"), lang),
                    "je pense",
                    "{sound} in {lang}"
                );
            }
        }
    }

    #[test]
    fn hesitations_english_each_sound_and_elongation() {
        for sound in [
            "uh", "uhhh", "uuuh", "Uh", "UHH", "um", "ummm", "uuum", "erm", "ermm", "errrm",
            "eeerm", "uhm", "uhmm", "hm", "hmm", "hmmm", "Hmm", "mm", "mmm", "mmmm",
        ] {
            for lang in ["en", "en-US", "auto"] {
                assert_eq!(
                    filter(&format!("I {sound} think"), lang),
                    "I think",
                    "{sound} in {lang}"
                );
            }
        }
    }

    #[test]
    fn hesitations_follow_the_known_language() {
        assert_eq!(filter("je um pense", "fr"), "je um pense");
        assert_eq!(filter("je mm pense", "fr"), "je mm pense");
        assert_eq!(filter("I euh think", "en"), "I euh think");
        assert_eq!(filter("tenho um gato", "pt"), "tenho um gato");
    }

    macro_rules! never_removed {
        ($($name:ident: $word:literal),* $(,)?) => {$(
            #[test]
            fn $name() {
                for lang in ["fr", "en", "auto"] {
                    for text in [
                        format!("{} c'est ok", $word),
                        format!("c'est, {}, ok", $word),
                        format!("c'est ok {}.", $word),
                    ] {
                        assert_eq!(filter(&text, lang), text, "in {lang}");
                    }
                }
            }
        )*};
    }

    never_removed! {
        hesitations_keep_ben: "ben",
        hesitations_keep_bah: "bah",
        hesitations_keep_hein: "hein",
        hesitations_keep_bon: "bon",
        hesitations_keep_voila: "voilà",
        hesitations_keep_tu_vois: "tu vois",
        hesitations_keep_en_fait: "en fait",
        hesitations_keep_like: "like",
        hesitations_keep_you_know: "you know",
        // Removed from English dictations before #146.
        hesitations_keep_ah: "ah",
        hesitations_keep_eh: "eh",
        hesitations_keep_ha: "ha",
        hesitations_keep_ehh: "ehh",
        hesitations_keep_mh: "mh",
    }

    #[test]
    fn hesitations_only_whole_words() {
        for text in [
            "l'humain est heureux",
            "un humus humide",
            "the umbrella and the album",
            "uh-huh, that is it",
            "visit www.uh.edu today",
        ] {
            assert_eq!(filter(text, "auto"), text);
        }
    }

    #[test]
    fn hesitations_keep_names_in_capitals() {
        for name in ["HM", "MM", "UH", "UM"] {
            for lang in ["fr", "en", "auto"] {
                for text in [format!("{name} Treasury"), format!("the {name}, ok")] {
                    assert_eq!(filter(&text, lang), text, "in {lang}");
                }
            }
        }
    }

    #[test]
    fn hesitations_keep_units() {
        for lang in ["fr", "en", "auto"] {
            assert_eq!(
                filter("5 mm, or 5mm, or 3 hm", lang),
                "5 mm, or 5mm, or 3 hm",
                "in {lang}"
            );
        }
        assert_eq!(filter("5, mm, or 6", "en"), "5, or 6");
    }

    #[test]
    fn hesitations_punctuation_and_capitals() {
        for (text, expected) in [
            // Start
            ("Euh, je pense", "Je pense"),
            ("Euh je pense", "Je pense"),
            ("Euh... je pense", "Je pense"),
            ("Euh, hum, je pense", "Je pense"),
            ("Euh, écoute", "Écoute"),
            ("euh je pense", "je pense"),
            ("Euh, 3 pommes", "3 pommes"),
            ("Euh, iPhone ou Mac", "iPhone ou Mac"),
            ("C'est bon. Euh, je pense", "C'est bon. Je pense"),
            ("Tu viens ? Euh, je pense", "Tu viens ? Je pense"),
            ("Il dit « Euh, je pense »", "Il dit « Je pense »"),
            // Middle
            ("un petit, euh, peut-être", "un petit, peut-être"),
            ("un petit euh, peut-être", "un petit peut-être"),
            ("un petit, euh peut-être", "un petit, peut-être"),
            ("un petit, euh, hum, peut-être", "un petit, peut-être"),
            ("un petit euh... peut-être", "un petit peut-être"),
            ("un petit… euh… peut-être", "un petit… peut-être"),
            ("un petit — euh — peut-être", "un petit — peut-être"),
            ("un petit, Euh, peut-être", "un petit, peut-être"),
            ("il dit euh : voilà", "il dit : voilà"),
            ("un mot (euh, rare) ici", "un mot (rare) ici"),
            // End
            ("bon euh.", "bon."),
            ("bon, euh.", "bon."),
            ("bon euh", "bon"),
            ("bon, euh", "bon"),
            ("bon, euh,", "bon"),
            ("bon, euh...", "bon..."),
            ("bon. Euh.", "bon."),
            ("tu viens, euh ?", "tu viens ?"),
            ("tu viens euh?", "tu viens?"),
            ("bon euh. Hum, je pense", "bon. Je pense"),
            ("Bon.Euh je pense", "Bon. Je pense"),
            // The mark belongs to the next word
            ("Euh .NET fonctionne", ".NET fonctionne"),
            ("la valeur est euh .5", "la valeur est .5"),
            // Nothing else
            ("Euh.Euh", ""),
            ("Euh... hum.", ""),
            ("Euh.", ""),
            ("Hmm, euh", ""),
            ("...", "..."),
        ] {
            for lang in ["fr", "auto"] {
                assert_eq!(filter(text, lang), expected, "{text:?} in {lang}");
            }
        }
    }

    #[test]
    fn hesitations_leave_the_other_words_and_clean_punctuation() {
        let tokens = [
            "je", "Bon,", "oui.", "quoi ?", "été…", "—", "euh", "Euh,", "hum.", "euh...", "Um ?",
        ];
        let words = |text: &str| -> Vec<String> {
            text.split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(str::to_lowercase)
                .collect()
        };
        let n = tokens.len();
        for code in 0..n.pow(4) {
            let picks = [code, code / n, code / n.pow(2), code / n.pow(3)].map(|c| c % n);
            // Three times the same word is a stutter, which has its own filter.
            if (1..4).any(|i| picks[..i].contains(&picks[i])) {
                continue;
            }
            let text = picks.map(|i| tokens[i]).join(" ");
            let expected: Vec<String> = words(&text)
                .into_iter()
                .filter(|w| !["euh", "hum", "um"].contains(&w.as_str()))
                .collect();

            let result = filter(&text, "auto");
            assert_eq!(words(&result), expected, "{text:?} -> {result:?}");
            for orphan in ["  ", " ,", " .", ",.", ", ?", ",,"] {
                assert!(!result.contains(orphan), "{text:?} -> {result:?}");
            }
        }
    }

    #[test]
    fn hesitations_custom_words_stay() {
        let custom_words = ["Hum", "Um Bongo", "Mmh!"].map(String::from);
        for (text, expected) in [
            ("ouvre Hum, euh, maintenant", "ouvre Hum, maintenant"),
            ("um I like um bongo", "I like um bongo"),
            ("Euh, hum est ouvert", "hum est ouvert"),
            ("Euh, Mmh! est ouvert", "Mmh! est ouvert"),
        ] {
            assert_eq!(
                filter_transcription_output(text, "auto", &None, &custom_words),
                expected
            );
        }
    }

    #[test]
    fn hesitations_custom_filler_list_replaces_the_default_rule() {
        let custom = Some(vec!["genre".to_string()]);
        // The list alone decides, without the capital repair of the default rule.
        assert_eq!(
            filter_transcription_output("Genre, je pense euh que oui", "fr", &custom, &[]),
            "je pense euh que oui"
        );
        assert_eq!(
            filter_transcription_output("Euh, je pense", "fr", &Some(vec![]), &[]),
            "Euh, je pense"
        );
    }

    #[test]
    fn test_apply_custom_words_ngram_two_words() {
        let text = "il cui nome è Charge B, che permette";
        let custom_words = vec!["ChargeBee".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert!(result.contains("ChargeBee,"));
        assert!(!result.contains("Charge B"));
    }

    #[test]
    fn test_apply_custom_words_ngram_three_words() {
        let text = "use Chat G P T for this";
        let custom_words = vec!["ChatGPT".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert!(result.contains("ChatGPT"));
    }

    #[test]
    fn test_apply_custom_words_prefers_longer_ngram() {
        let text = "Open AI GPT model";
        let custom_words = vec!["OpenAI".to_string(), "GPT".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "OpenAI GPT model");
    }

    #[test]
    fn test_apply_custom_words_ngram_preserves_case() {
        let text = "CHARGE B is great";
        let custom_words = vec!["ChargeBee".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert!(result.contains("CHARGEBEE"));
    }

    #[test]
    fn test_apply_custom_words_ngram_with_spaces_in_custom() {
        // Custom word with space should also match against split words
        let text = "using Mac Book Pro";
        let custom_words = vec!["MacBook Pro".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert!(result.contains("MacBook"));
    }

    #[test]
    fn test_apply_custom_words_trailing_number_not_doubled() {
        // Verify that trailing non-alpha chars (like numbers) aren't double-counted
        // between build_ngram stripping them and extract_punctuation capturing them
        let text = "use GPT4 for this";
        let custom_words = vec!["GPT-4".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        // Should NOT produce "GPT-44" (double-counting the trailing 4)
        assert!(
            !result.contains("GPT-44"),
            "got double-counted result: {}",
            result
        );
    }
}
