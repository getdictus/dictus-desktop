//! Turns dictated punctuation cues ("virgule", "question mark", "à la ligne"...)
//! into the marks they name, for French and English transcripts.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Comma,
    Period,
    Question,
    Exclamation,
    Semicolon,
    LineBreak,
    Paragraph,
    PeriodLineBreak,
}

/// Punctuation Whisper may have put around a cue that a punctuation mark supersedes.
const SENTENCE_PUNCTUATION: &[char] = &[',', '.', ';', ':', '!', '?', '…'];
/// Punctuation dropped after a break: Whisper ends "retour à la ligne." with a period.
const BREAK_ABSORBED: &[char] = &[',', '.', ';', ':'];

impl Mark {
    fn glyph(self) -> &'static str {
        match self {
            Mark::Comma => ",",
            Mark::Period => ".",
            Mark::Question => "?",
            Mark::Exclamation => "!",
            Mark::Semicolon => ";",
            Mark::LineBreak => "\n",
            Mark::Paragraph => "\n\n",
            Mark::PeriodLineBreak => ".\n",
        }
    }

    /// A punctuation mark attaches to the previous word and replaces the
    /// punctuation around it; a break keeps the sentence end before it.
    fn is_punctuation(self) -> bool {
        !matches!(self, Mark::LineBreak | Mark::Paragraph)
    }

    fn capitalizes_next(self) -> bool {
        !matches!(self, Mark::Comma | Mark::Semicolon)
    }

    /// Marks that French typography separates from the previous word.
    fn is_high(self) -> bool {
        matches!(self, Mark::Question | Mark::Exclamation | Mark::Semicolon)
    }

    fn absorbs_after(self) -> &'static [char] {
        if self.is_punctuation() {
            SENTENCE_PUNCTUATION
        } else {
            BREAK_ABSORBED
        }
    }
}

/// Words are lowercase with ASCII apostrophes. A neighbour listed in
/// `blocked_prev` / `blocked_next` means the cue words are used as ordinary
/// words ("un point de vue"), so nothing converts.
struct Cue {
    words: &'static [&'static str],
    mark: Mark,
    blocked_prev: &'static [&'static str],
    blocked_next: &'static [&'static str],
    /// Whisper writes "À la ligne" as "A la ligne" at the start of a sentence;
    /// anywhere else "a la ligne" is the verb ("il a la ligne fixe").
    sentence_start_only: bool,
}

const fn cue(words: &'static [&'static str], mark: Mark) -> Cue {
    Cue {
        words,
        mark,
        blocked_prev: &[],
        blocked_next: &[],
        sentence_start_only: false,
    }
}

struct Language {
    cues: &'static [Cue],
    /// Previous words that make any cue of this language a noun.
    blocked_prev: &'static [&'static str],
    blocked_prev_suffixes: &'static [&'static str],
    space_before_high_marks: bool,
}

const FR_NOUN_MODIFIERS: &[&str] = &[
    "bon",
    "mauvais",
    "seul",
    "dernier",
    "dernière",
    "premier",
    "première",
    "petit",
    "grand",
    "gros",
    "vrai",
    "beau",
    "meilleur",
    "nouveau",
];
const FR_POINT_NEXT: &[&str] = &[
    "de",
    "du",
    "des",
    "d'",
    "par",
    "commun",
    "communs",
    "fort",
    "faible",
    "important",
    "importante",
    "essentiel",
    "clé",
    "mort",
    "culminant",
];
const FR_LINE_NEXT: &[&str] = &["de", "du", "des", "d'"];

static FRENCH: Language = Language {
    cues: &[
        Cue {
            blocked_prev: FR_NOUN_MODIFIERS,
            blocked_next: FR_POINT_NEXT,
            ..cue(&["point"], Mark::Period)
        },
        cue(&["virgule"], Mark::Comma),
        cue(&["point", "d'interrogation"], Mark::Question),
        cue(&["point", "d'exclamation"], Mark::Exclamation),
        cue(&["point-virgule"], Mark::Semicolon),
        cue(&["point", "virgule"], Mark::Semicolon),
        Cue {
            blocked_next: FR_LINE_NEXT,
            ..cue(&["retour", "à", "la", "ligne"], Mark::LineBreak)
        },
        Cue {
            blocked_next: FR_LINE_NEXT,
            ..cue(&["à", "la", "ligne"], Mark::LineBreak)
        },
        Cue {
            blocked_next: FR_LINE_NEXT,
            ..cue(&["nouvelle", "ligne"], Mark::LineBreak)
        },
        cue(&["nouveau", "paragraphe"], Mark::Paragraph),
        cue(&["point", "à", "la", "ligne"], Mark::PeriodLineBreak),
        Cue {
            blocked_next: FR_LINE_NEXT,
            sentence_start_only: true,
            ..cue(&["a", "la", "ligne"], Mark::LineBreak)
        },
        Cue {
            sentence_start_only: true,
            ..cue(&["point", "a", "la", "ligne"], Mark::PeriodLineBreak)
        },
    ],
    blocked_prev: &[
        "le",
        "la",
        "les",
        "l'",
        "un",
        "une",
        "des",
        "du",
        "de",
        "d'",
        "ce",
        "cet",
        "cette",
        "ces",
        "mon",
        "ton",
        "son",
        "ma",
        "ta",
        "sa",
        "mes",
        "tes",
        "ses",
        "notre",
        "votre",
        "nos",
        "vos",
        "leur",
        "leurs",
        "chaque",
        "quel",
        "quelle",
        "quels",
        "quelles",
        "tel",
        "telle",
        "aucun",
        "aucune",
        "tout",
        "toute",
        "certain",
        "certaine",
        "même",
        "autre",
        "à",
        "au",
        "aux",
        "zéro",
        "deux",
        "trois",
        "quatre",
        "cinq",
        "six",
        "sept",
        "huit",
        "neuf",
        "dix",
        "onze",
        "douze",
        "treize",
        "quatorze",
        "quinze",
        "seize",
        "vingt",
        "trente",
        "quarante",
        "cinquante",
        "soixante",
        "cent",
        "cents",
        "mille",
    ],
    blocked_prev_suffixes: &["ième"],
    space_before_high_marks: true,
};

const EN_NOUN_MODIFIERS: &[&str] = &[
    "first", "last", "next", "same", "whole", "entire", "long", "short", "given", "certain",
    "good", "key", "main",
];
const EN_OF: &[&str] = &["of"];

static ENGLISH: Language = Language {
    cues: &[
        cue(&["comma"], Mark::Comma),
        Cue {
            blocked_prev: EN_NOUN_MODIFIERS,
            blocked_next: EN_OF,
            ..cue(&["period"], Mark::Period)
        },
        Cue {
            blocked_prev: EN_NOUN_MODIFIERS,
            ..cue(&["full", "stop"], Mark::Period)
        },
        cue(&["question", "mark"], Mark::Question),
        cue(&["exclamation", "mark"], Mark::Exclamation),
        cue(&["exclamation", "point"], Mark::Exclamation),
        cue(&["semicolon"], Mark::Semicolon),
        cue(&["semi-colon"], Mark::Semicolon),
        Cue {
            blocked_prev: EN_NOUN_MODIFIERS,
            blocked_next: EN_OF,
            ..cue(&["new", "line"], Mark::LineBreak)
        },
        cue(&["newline"], Mark::LineBreak),
        Cue {
            blocked_prev: EN_NOUN_MODIFIERS,
            blocked_next: EN_OF,
            ..cue(&["new", "paragraph"], Mark::Paragraph)
        },
    ],
    blocked_prev: &[
        "the", "a", "an", "this", "that", "these", "those", "my", "your", "his", "her", "its",
        "our", "their", "each", "every", "any", "some", "no", "zero", "two", "three", "four",
        "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "twenty", "thirty",
        "forty", "fifty", "sixty", "seventy", "eighty", "ninety", "hundred", "thousand", "million",
    ],
    blocked_prev_suffixes: &[],
    space_before_high_marks: false,
};

/// Cues dropped when the language is unknown: French "point" is also the
/// English word "point" ("good point").
const AMBIGUOUS_WITHOUT_LANGUAGE: &[&[&str]] = &[&["point"]];

const FRENCH_MARKERS: &[&str] = &[
    "le", "la", "les", "de", "des", "du", "et", "est", "un", "une", "je", "tu", "il", "elle",
    "nous", "vous", "que", "qui", "pas", "ne", "ce", "pour", "dans", "avec", "mais", "sur", "au",
    "aux", "très", "virgule",
];
const ENGLISH_MARKERS: &[&str] = &[
    "the", "an", "and", "is", "are", "of", "to", "it", "you", "he", "she", "we", "they", "that",
    "this", "not", "for", "with", "but", "was", "be", "have", "i'm", "don't", "comma", "period",
];

/// French words that elide before a vowel: "l'eau", "qu'il", "jusqu'au".
const ELIDED_HEADS: &[&str] = &[
    "c", "d", "j", "l", "m", "n", "qu", "s", "t", "jusqu", "lorsqu", "puisqu",
];

/// Rewrites the punctuation cues dictated in `text`. `language` is the
/// transcription language ("fr", "en-US", "auto"...); Whisper's translation
/// mode always outputs English. Text without a converted cue is returned as is.
pub fn apply(text: &str, language: &str, translate_to_english: bool) -> String {
    let words = tokenize(text);
    let rules = rules_for(language, translate_to_english, &words);
    if rules.is_empty() {
        return text.to_string();
    }
    Rewriter::new(text).run(&words, &rules)
}

struct Word {
    start: usize,
    end: usize,
    norm: String,
}

impl Word {
    fn elision(&self) -> Option<(&str, &str)> {
        let idx = self.norm.find('\'')?;
        let head = &self.norm[..idx];
        ELIDED_HEADS
            .contains(&head)
            .then(|| self.norm.split_at(idx + 1))
    }

    /// The word nearest to what precedes it: "abord" in "d'abord".
    fn first_part(&self) -> &str {
        self.elision().map_or(&self.norm, |(head, _)| head)
    }

    /// The word nearest to what follows it: "un" in "qu'un", "l'" in "l'".
    fn last_part(&self) -> &str {
        match self.elision() {
            Some((_, rest)) if !rest.is_empty() => rest,
            _ => &self.norm,
        }
    }

    fn starts_with_digit(word: &str) -> bool {
        word.chars().next().is_some_and(|c| c.is_ascii_digit())
    }
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '’'
}

fn normalize(word: &str) -> String {
    word.to_lowercase().replace('’', "'")
}

fn tokenize(text: &str) -> Vec<Word> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let byte_at = |i: usize| chars.get(i).map_or(text.len(), |&(b, _)| b);
    let mut words = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].1.is_alphanumeric() {
            i += 1;
            continue;
        }
        let start = chars[i].0;
        let mut j = i + 1;
        while j < chars.len() {
            let c = chars[j].1;
            if c.is_alphanumeric() {
                j += 1;
                continue;
            }
            let joins = is_apostrophe(c) || c == '-';
            let followed_by_word = chars.get(j + 1).is_some_and(|&(_, n)| n.is_alphanumeric());
            if joins && followed_by_word {
                j += 2;
                continue;
            }
            // "l' point" keeps its apostrophe so the article is recognised.
            if is_apostrophe(c)
                && ELIDED_HEADS.contains(&normalize(&text[start..chars[j].0]).as_str())
            {
                j += 1;
            }
            break;
        }
        let end = byte_at(j);
        words.push(Word {
            start,
            end,
            norm: normalize(&text[start..end]),
        });
        i = j;
    }
    words
}

/// "(hello period)" gives "(hello.)". French « » keeps its inner space.
fn starts_with_closing_delimiter(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(')' | ']' | '}' | '”' | '’') => true,
        Some('"' | '\'') => chars
            .next()
            .is_none_or(|c| c.is_whitespace() || c.is_ascii_punctuation()),
        _ => false,
    }
}

fn is_inline_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\u{a0}' | '\u{202f}')
}

fn adjacent(text: &str, end: usize, start: usize) -> bool {
    text[end..start].chars().all(is_inline_space)
}

#[derive(Clone, Copy)]
struct Rule {
    cue: &'static Cue,
    language: &'static Language,
}

impl Rule {
    fn blocks_prev(&self, word: &str) -> bool {
        Word::starts_with_digit(word)
            || self.language.blocked_prev.contains(&word)
            || self.cue.blocked_prev.contains(&word)
            || self
                .language
                .blocked_prev_suffixes
                .iter()
                .any(|s| word.ends_with(s))
    }

    fn blocks_next(&self, word: &str) -> bool {
        Word::starts_with_digit(word) || self.cue.blocked_next.contains(&word)
    }
}

enum Guess {
    French,
    English,
    Unknown,
}

fn guess(words: &[Word]) -> Guess {
    let french = words
        .iter()
        .filter(|w| FRENCH_MARKERS.contains(&w.norm.as_str()) || w.elision().is_some())
        .count();
    let english = words
        .iter()
        .filter(|w| ENGLISH_MARKERS.contains(&w.norm.as_str()))
        .count();
    match french.cmp(&english) {
        std::cmp::Ordering::Greater => Guess::French,
        std::cmp::Ordering::Less => Guess::English,
        std::cmp::Ordering::Equal => Guess::Unknown,
    }
}

fn rules_for(language: &str, translate_to_english: bool, words: &[Word]) -> Vec<Rule> {
    let primary = language
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let (languages, ambiguous): (&[&'static Language], &[&[&str]]) = if translate_to_english {
        (&[&ENGLISH], &[])
    } else {
        match primary.as_str() {
            "fr" => (&[&FRENCH], &[]),
            "en" => (&[&ENGLISH], &[]),
            "auto" => match guess(words) {
                Guess::French => (&[&FRENCH], &[]),
                Guess::English => (&[&ENGLISH], &[]),
                Guess::Unknown => (&[&FRENCH, &ENGLISH], AMBIGUOUS_WITHOUT_LANGUAGE),
            },
            _ => (&[], &[]),
        }
    };
    let mut rules: Vec<Rule> = languages
        .iter()
        .flat_map(|&language| language.cues.iter().map(move |cue| Rule { cue, language }))
        .filter(|rule| !ambiguous.contains(&rule.cue.words))
        .collect();
    rules.sort_by_key(|rule| std::cmp::Reverse(rule.cue.words.len()));
    rules
}

fn longest_match(
    text: &str,
    words: &[Word],
    i: usize,
    rules: &[Rule],
    at_sentence_start: bool,
) -> Option<Rule> {
    rules.iter().copied().find(|rule| {
        if rule.cue.sentence_start_only && !at_sentence_start {
            return false;
        }
        let candidate = match words.get(i..i + rule.cue.words.len()) {
            Some(candidate) => candidate,
            None => return false,
        };
        candidate
            .iter()
            .zip(rule.cue.words)
            .all(|(word, cue_word)| word.norm == *cue_word)
            && candidate
                .windows(2)
                .all(|pair| adjacent(text, pair[0].end, pair[1].start))
    })
}

/// Whisper punctuation between a neighbour and the cue marks a pause, so only
/// a neighbour separated by spaces can turn the cue into an ordinary word.
fn blocked(text: &str, words: &[Word], i: usize, rule: &Rule) -> bool {
    let last = i + rule.cue.words.len() - 1;
    let prev = i
        .checked_sub(1)
        .map(|p| &words[p])
        .filter(|w| adjacent(text, w.end, words[i].start));
    let next = words
        .get(last + 1)
        .filter(|w| adjacent(text, words[last].end, w.start));
    prev.is_some_and(|w| rule.blocks_prev(w.last_part()))
        || next.is_some_and(|w| rule.blocks_next(w.first_part()))
}

struct EmittedMark {
    start: usize,
    mark: Mark,
    /// "point à la ligne": a mark that replaces this one keeps the line break.
    line_break_after: bool,
}

struct Rewriter<'a> {
    text: &'a str,
    out: String,
    copied_to: usize,
    /// The last emitted mark, while nothing has been written after it.
    last_mark: Option<EmittedMark>,
    separator_pending: bool,
    capitalize_at: Option<usize>,
    converted: bool,
}

impl<'a> Rewriter<'a> {
    fn new(text: &'a str) -> Self {
        Rewriter {
            text,
            out: String::with_capacity(text.len()),
            copied_to: 0,
            last_mark: None,
            separator_pending: false,
            capitalize_at: None,
            converted: false,
        }
    }

    fn run(mut self, words: &[Word], rules: &[Rule]) -> String {
        let mut i = 0;
        while i < words.len() {
            let at_sentence_start = self.capitalize_at == Some(words[i].start)
                || self.text[..words[i].start]
                    .trim_end_matches(is_inline_space)
                    .chars()
                    .next_back()
                    .is_none_or(|c| matches!(c, '.' | '?' | '!' | '…' | '\n'));
            match longest_match(self.text, words, i, rules, at_sentence_start) {
                None => i += 1,
                Some(rule) => {
                    if !blocked(self.text, words, i, &rule) {
                        self.convert(words, i, rule);
                    }
                    i += rule.cue.words.len();
                }
            }
        }
        self.flush(self.text.len());
        if self.converted {
            self.out
        } else {
            self.text.to_string()
        }
    }

    fn convert(&mut self, words: &[Word], i: usize, rule: Rule) {
        let mark = rule.cue.mark;
        let next = i + rule.cue.words.len();
        let cue_start = words[i].start;
        let cue_end = words[next - 1].end;
        let gap_start = match i.checked_sub(1) {
            Some(p) => words[p].end.max(self.copied_to),
            None => self.copied_to,
        };
        self.flush(gap_start);
        let gap = &self.text[gap_start..cue_start];
        let mut line_break_after = mark == Mark::PeriodLineBreak;

        if mark.is_punctuation() {
            let kept: String = gap
                .chars()
                .filter(|c| !SENTENCE_PUNCTUATION.contains(c))
                .collect();
            let kept = kept.trim_end();
            if kept.is_empty() {
                if let Some(prev) = self.last_mark.take() {
                    if prev.mark.is_punctuation() {
                        self.out.truncate(prev.start);
                        line_break_after = prev.line_break_after;
                    }
                }
            } else {
                self.push(kept);
            }
        } else {
            self.push(gap.trim_end_matches(is_inline_space));
        }

        self.emit(mark, rule.language, line_break_after);
        self.copied_to = self.text[cue_end..]
            .char_indices()
            .find(|&(_, c)| !is_inline_space(c) && !mark.absorbs_after().contains(&c))
            .map_or(self.text.len(), |(offset, _)| cue_end + offset);
        self.capitalize_at = words
            .get(next)
            .filter(|_| mark.capitalizes_next() || line_break_after)
            .map(|w| w.start);
        self.converted = true;
    }

    fn emit(&mut self, mark: Mark, language: &Language, line_break_after: bool) {
        let start = self.out.len();
        let at_line_start = self.out.is_empty() || self.out.ends_with('\n');
        if mark.is_high() && language.space_before_high_marks && !at_line_start {
            self.out.push(' ');
        }
        self.out.push_str(mark.glyph());
        if line_break_after && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        self.last_mark = Some(EmittedMark {
            start,
            mark,
            line_break_after,
        });
        self.separator_pending = !self.out.ends_with('\n');
    }

    fn flush(&mut self, to: usize) {
        if to <= self.copied_to {
            return;
        }
        let from = self.copied_to;
        self.copied_to = to;
        match self.capitalize_at.filter(|&at| (from..to).contains(&at)) {
            Some(at) => {
                self.capitalize_at = None;
                let mut rest = self.text[at..to].chars();
                let mut chunk = self.text[from..at].to_string();
                if let Some(first) = rest.next() {
                    chunk.extend(first.to_uppercase());
                }
                chunk.push_str(rest.as_str());
                self.push(&chunk);
            }
            None => self.push(&self.text[from..to]),
        }
    }

    fn push(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let at_line_start = self.out.is_empty() || self.out.ends_with('\n');
        if self.separator_pending
            && !at_line_start
            && !s.starts_with('\n')
            && !starts_with_closing_delimiter(s)
        {
            self.out.push(' ');
        }
        self.out.push_str(s);
        self.separator_pending = false;
        self.last_mark = None;
    }
}

#[cfg(test)]
mod tests {
    use super::apply;

    /// (language, translate_to_english, input, expected, why)
    type Row = (&'static str, bool, &'static str, &'static str, &'static str);

    const ROWS: &[Row] = &[
        // French
        (
            "fr",
            false,
            "Bonjour virgule comment ça va point d'interrogation",
            "Bonjour, comment ça va ?",
            "comma and question mark; French space before ?",
        ),
        (
            "fr",
            false,
            "c'est fini point on continue",
            "c'est fini. On continue",
            "period capitalizes the next word",
        ),
        (
            "fr",
            false,
            "attention point d'exclamation",
            "attention !",
            "French space before !",
        ),
        (
            "fr",
            false,
            "d'abord point-virgule ensuite",
            "d'abord ; ensuite",
            "hyphenated semicolon; d'abord is not the article d'",
        ),
        (
            "fr",
            false,
            "d'abord point virgule ensuite",
            "d'abord ; ensuite",
            "two-word semicolon wins over point + virgule",
        ),
        (
            "fr",
            false,
            "première ligne retour à la ligne deuxième ligne",
            "première ligne\nDeuxième ligne",
            "line break capitalizes",
        ),
        (
            "fr",
            false,
            "fin à la ligne suite",
            "fin\nSuite",
            "short line-break cue",
        ),
        (
            "fr",
            false,
            "fin nouvelle ligne suite",
            "fin\nSuite",
            "nouvelle ligne",
        ),
        (
            "fr",
            false,
            "fin nouveau paragraphe suite",
            "fin\n\nSuite",
            "paragraph is two newlines",
        ),
        (
            "fr",
            false,
            "c'est fini point à la ligne la suite",
            "c'est fini.\nLa suite",
            "period then line break",
        ),
        (
            "fr",
            false,
            "C'est fini, point.",
            "C'est fini.",
            "spoken period replaces Whisper's comma and period",
        ),
        (
            "fr",
            false,
            "Bonjour. Virgule, ça va",
            "Bonjour, ça va",
            "spoken comma replaces Whisper's period and comma",
        ),
        (
            "fr",
            false,
            "Vraiment, point d'interrogation ?",
            "Vraiment ?",
            "Whisper's ? after the cue is absorbed",
        ),
        (
            "fr",
            false,
            "Fin. Retour à la ligne. Suite",
            "Fin.\nSuite",
            "a break keeps the sentence end before it, drops the period after",
        ),
        (
            "fr",
            false,
            "oui point évidemment",
            "oui. Évidemment",
            "capitalization is Unicode-aware",
        ),
        (
            "fr",
            false,
            "fin virgule point suite",
            "fin. Suite",
            "a mark right after another mark replaces it",
        ),
        (
            "fr",
            false,
            "Point à la ligne",
            ".\n",
            "a leading cue still emits its mark; trailing newline kept",
        ),
        (
            "fr",
            false,
            "fin à la ligne",
            "fin\n",
            "trailing newline kept",
        ),
        (
            "fr",
            false,
            "virgule suite",
            ", suite",
            "leading mark has no space before it",
        ),
        (
            "fr-FR",
            false,
            "fin point suite",
            "fin. Suite",
            "region subtag is ignored",
        ),
        (
            "fr",
            false,
            "Point d’interrogation",
            "?",
            "curly apostrophe matches",
        ),
        (
            "fr",
            false,
            "c'est un point de vue intéressant",
            "c'est un point de vue intéressant",
            "article before point",
        ),
        (
            "fr",
            false,
            "le point important est là",
            "le point important est là",
            "article before, adjective after",
        ),
        (
            "fr",
            false,
            "à ce point",
            "à ce point",
            "demonstrative before point",
        ),
        (
            "fr",
            false,
            "il faut mettre une virgule ici",
            "il faut mettre une virgule ici",
            "article before virgule",
        ),
        (
            "fr",
            false,
            "il y a deux points",
            "il y a deux points",
            "plural is never a cue",
        ),
        (
            "fr",
            false,
            "trois virgule cinq",
            "trois virgule cinq",
            "number word before virgule",
        ),
        (
            "fr",
            false,
            "version 2 point 0",
            "version 2 point 0",
            "digits around point",
        ),
        (
            "fr",
            false,
            "point de vue",
            "point de vue",
            "de after point",
        ),
        (
            "fr",
            false,
            "un point d'interrogation",
            "un point d'interrogation",
            "article before the longest cue",
        ),
        (
            "fr",
            false,
            "un point à la ligne",
            "un point à la ligne",
            "a blocked cue's words are not rescanned as à la ligne",
        ),
        (
            "fr",
            false,
            "le point d'eau",
            "le point d'eau",
            "elided article after point",
        ),
        (
            "fr",
            false,
            "je suis à la ligne de départ",
            "je suis à la ligne de départ",
            "de after à la ligne",
        ),
        (
            "fr",
            false,
            "cuit à point",
            "cuit à point",
            "à before point",
        ),
        (
            "fr",
            false,
            "faire le point",
            "faire le point",
            "article before point",
        ),
        (
            "fr",
            false,
            "le dernier point",
            "le dernier point",
            "prenominal adjective before point",
        ),
        (
            "fr",
            false,
            "la deuxième virgule",
            "la deuxième virgule",
            "ordinal in -ième before any cue",
        ),
        // English
        (
            "en",
            false,
            "hello comma how are you question mark",
            "hello, how are you?",
            "no space before ? in English",
        ),
        ("en", false, "done period next", "done. Next", "period"),
        (
            "en",
            false,
            "done full stop next",
            "done. Next",
            "full stop",
        ),
        (
            "en",
            false,
            "wow exclamation mark",
            "wow!",
            "exclamation mark",
        ),
        (
            "en",
            false,
            "wow exclamation point",
            "wow!",
            "exclamation point",
        ),
        (
            "en",
            false,
            "first semicolon second",
            "first; second",
            "noun modifiers only block cues that are also everyday nouns",
        ),
        (
            "en",
            false,
            "line one new line line two",
            "line one\nLine two",
            "'one' is not a blocker",
        ),
        (
            "en",
            false,
            "end new paragraph start",
            "end\n\nStart",
            "paragraph",
        ),
        (
            "en",
            false,
            "It's done, period.",
            "It's done.",
            "spoken period replaces Whisper punctuation",
        ),
        (
            "en-US",
            false,
            "yes newline no",
            "yes\nNo",
            "single-word newline",
        ),
        (
            "en",
            false,
            "a period of time",
            "a period of time",
            "article before, of after",
        ),
        (
            "en",
            false,
            "the period was long",
            "the period was long",
            "article before period",
        ),
        (
            "en",
            false,
            "the first period was long",
            "the first period was long",
            "adjective before period",
        ),
        (
            "en",
            false,
            "add a comma here",
            "add a comma here",
            "article before comma",
        ),
        (
            "en",
            false,
            "the new line of products",
            "the new line of products",
            "article before new line",
        ),
        (
            "en",
            false,
            "a full stop",
            "a full stop",
            "article before full stop",
        ),
        (
            "en",
            false,
            "version 3 period",
            "version 3 period",
            "digit before period",
        ),
        // Auto
        (
            "auto",
            false,
            "je pense que c'est fini point on continue",
            "je pense que c'est fini. On continue",
            "French markers win",
        ),
        (
            "auto",
            false,
            "that is a good point and we agree",
            "that is a good point and we agree",
            "English: point is no English cue",
        ),
        (
            "auto",
            false,
            "I think it is done period next",
            "I think it is done. Next",
            "English markers win",
        ),
        (
            "auto",
            false,
            "bonjour point",
            "bonjour point",
            "no evidence: bare point is excluded",
        ),
        (
            "auto",
            false,
            "bonjour virgule",
            "bonjour,",
            "virgule is French evidence",
        ),
        (
            "auto",
            false,
            "hello question mark",
            "hello?",
            "no evidence: other cues apply in their own language",
        ),
        // Demo sentences for the in-app proof: bare, then as Whisper punctuates them
        (
            "fr",
            false,
            "Bonjour virgule je teste la dictée point à la ligne c'est un point de vue intéressant point est-ce que ça marche point d'interrogation",
            "Bonjour, je teste la dictée.\nC'est un point de vue intéressant. Est-ce que ça marche ?",
            "FR demo",
        ),
        (
            "fr",
            false,
            "Bonjour virgule, je teste la dictée, point à la ligne. C'est un point de vue intéressant, point. Est-ce que ça marche, point d'interrogation ?",
            "Bonjour, je teste la dictée.\nC'est un point de vue intéressant. Est-ce que ça marche ?",
            "FR demo with Whisper punctuation",
        ),
        (
            "en",
            false,
            "Hello comma this is a test period new line we need a period of time to decide question mark",
            "Hello, this is a test.\nWe need a period of time to decide?",
            "EN demo",
        ),
        (
            "en",
            false,
            "Hello, comma, this is a test. Period. New line. We need a period of time to decide, question mark?",
            "Hello, this is a test.\nWe need a period of time to decide?",
            "EN demo with Whisper punctuation",
        ),
        // Review fixes
        (
            "fr",
            false,
            "fin point à la ligne virgule suite",
            "fin,\nSuite",
            "a mark replacing point à la ligne keeps its line break",
        ),
        (
            "fr",
            false,
            "fin point à la ligne virgule point suite",
            "fin.\nSuite",
            "the line break survives a second replacement",
        ),
        (
            "en",
            false,
            "(hello period)",
            "(hello.)",
            "no space before a closing parenthesis",
        ),
        (
            "en",
            false,
            "she said \"done period\" and left",
            "she said \"done.\" And left",
            "no space before a closing quote",
        ),
        (
            "en",
            false,
            "it was “over period” then",
            "it was “over.” Then",
            "no space before a curly closing quote",
        ),
        (
            "fr",
            false,
            "il a dit « c'est fini point » puis",
            "il a dit « c'est fini. » Puis",
            "French guillemets keep their inner space",
        ),
        // Unaccented "A la ligne" at the start of a sentence
        (
            "fr",
            false,
            "Bonjour, je teste la dictée. A la ligne c'est un point de vue intéressant. Est-ce que ça marche ?",
            "Bonjour, je teste la dictée.\nC'est un point de vue intéressant. Est-ce que ça marche ?",
            "Whisper Turbo output of the FR demo: its own period stays, no double period",
        ),
        (
            "fr",
            false,
            "la dictée. A la ligne, c'est fini",
            "la dictée.\nC'est fini",
            "comma after the cue is absorbed",
        ),
        (
            "fr",
            false,
            "fin. a la ligne suite",
            "fin.\nSuite",
            "lowercase unaccented cue after a period",
        ),
        (
            "fr",
            false,
            "fin ? A la ligne suite",
            "fin ?\nSuite",
            "after a question mark",
        ),
        (
            "fr",
            false,
            "fin\nA la ligne suite",
            "fin\n\nSuite",
            "after a line break",
        ),
        (
            "fr",
            false,
            "A la ligne suite",
            "\nSuite",
            "at the start of the text",
        ),
        (
            "fr",
            false,
            "fin. Point a la ligne suite",
            "fin.\nSuite",
            "unaccented point à la ligne at a sentence start replaces Whisper's period",
        ),
        (
            "fr",
            false,
            "fin point a la ligne suite",
            "fin.\nSuite",
            "a period emitted by a cue starts a sentence too",
        ),
        (
            "fr",
            false,
            "il a la ligne fixe",
            "il a la ligne fixe",
            "mid-sentence a la ligne is the verb avoir",
        ),
        (
            "fr",
            false,
            "Il a la ligne. A la ligne de départ",
            "Il a la ligne. A la ligne de départ",
            "verb mid-sentence; de after the cue at a sentence start",
        ),
        (
            "fr",
            false,
            "le point a la ligne suivante",
            "le point a la ligne suivante",
            "unaccented point a la ligne mid-sentence is not a cue",
        ),
        (
            "auto",
            false,
            "Bonjour, je teste la dictée. A la ligne, c'est un point de vue intéressant. Est-ce que ça marche ?",
            "Bonjour, je teste la dictée.\nC'est un point de vue intéressant. Est-ce que ça marche ?",
            "Whisper Turbo auto output of the FR demo",
        ),
        // Other
        (
            "de",
            false,
            "hallo virgule comma",
            "hallo virgule comma",
            "unsupported language",
        ),
        ("zh-Hans", false, "comma", "comma", "unsupported language"),
        (
            "fr",
            true,
            "done period next",
            "done. Next",
            "translation outputs English",
        ),
        (
            "fr",
            true,
            "fini virgule",
            "fini virgule",
            "translation ignores French cues",
        ),
    ];

    #[test]
    fn converts_dictated_cues_and_leaves_ordinary_words() {
        let failures: Vec<String> = ROWS
            .iter()
            .filter_map(|&(language, translate, input, expected, why)| {
                let actual = apply(input, language, translate);
                (actual != expected).then(|| {
                    format!("[{language}] {input:?}: expected {expected:?}, got {actual:?} ({why})")
                })
            })
            .collect();
        assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    }

    #[test]
    fn no_output_line_ends_with_a_space() {
        for &(language, translate, input, _, _) in ROWS {
            let actual = apply(input, language, translate);
            assert!(
                actual.lines().all(|line| !line.ends_with(' ')),
                "{input:?} -> {actual:?}"
            );
        }
    }

    #[test]
    fn text_without_cue_is_returned_byte_identical() {
        let input = "  hello ,  world  \n\tbonjour   ";
        for language in ["fr", "en", "auto"] {
            assert_eq!(apply(input, language, false), input);
        }
    }
}
