//! How typed text matches a title: from its first letters, by its words, or
//! with a small typo. No I/O.

/// Words a title is also found without ("Matrix" for The Matrix). Only English
/// ones: with "la" and "el", "ros" finds La rosa de Guadalupe before Roseanne.
const ARTICLES: [&str; 3] = ["the", "a", "an"];

/// From this many letters on, one typo is forgiven.
const ONE_TYPO_FROM: usize = 4;
/// From this many letters on, two are.
const TWO_TYPOS_FROM: usize = 8;

/// How well a text fits a title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Match {
    /// Typed as it is written: 3 for the whole title, 2 for its beginning, 1
    /// for words of it (the last may be unfinished).
    Clean(u8),
    /// Nearly the beginning of the title.
    Typo,
    /// Something else.
    No,
}

/// The letter without its accent, for the letters of the app's languages and
/// their neighbors. `None` for a letter that stays, `Some("")` for a mark.
fn plain(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => "c",
        'ď' | 'đ' | 'ð' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' | 'ı' => "i",
        'ķ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ł' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'ŕ' | 'ř' => "r",
        'ś' | 'ş' | 'š' | 'ș' => "s",
        'ţ' | 'ť' | 'ț' | 'þ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' | 'ų' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        '&' => " and ",
        // Marks that follow their letter, and apostrophes ("Schindler's").
        '\u{300}'..='\u{36f}' | '\'' | '’' | '‘' | '`' | '´' => "",
        _ => return None,
    })
}

/// Text as it is compared: lowercase, without accents, apostrophes and
/// punctuation, one space between words.
#[must_use]
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut push = |c: char| {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    };
    for c in text.chars().flat_map(char::to_lowercase) {
        match plain(c) {
            Some(s) => s.chars().for_each(&mut push),
            None => push(c),
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// The title without a leading article, if it has one.
fn without_article(folded: &str) -> Option<&str> {
    let (first, rest) = folded.split_once(' ')?;
    ARTICLES.contains(&first).then_some(rest)
}

/// Typed text, ready to be compared with many titles.
#[derive(Debug, Clone)]
pub(crate) struct Query {
    text: String,
    letters: Vec<char>,
    typos: usize,
}

impl Query {
    /// `None` when there is no letter or digit in `text`.
    pub(crate) fn new(text: &str) -> Option<Self> {
        let text = fold(text);
        let letters: Vec<char> = text.chars().collect();
        let typos = match letters.len() {
            0 => return None,
            n if n >= TWO_TYPOS_FROM => 2,
            n if n >= ONE_TYPO_FROM => 1,
            _ => 0,
        };
        Some(Self {
            text,
            letters,
            typos,
        })
    }

    /// How a title ([`fold`]ed) is matched without a typo, 0 for not at all.
    pub(crate) fn clean(&self, title: &str) -> u8 {
        let q = self.text.as_str();
        let bare = without_article(title);
        if title == q || bare == Some(q) {
            return 3;
        }
        if title.starts_with(q) || bare.is_some_and(|b| b.starts_with(q)) {
            return 2;
        }
        let (whole, last) = q.rsplit_once(' ').unwrap_or(("", q));
        let mut whole = whole.split(' ').filter(|w| !w.is_empty());
        let found = whole.all(|w| title.split(' ').any(|t| t == w))
            && title.split(' ').any(|t| t.starts_with(last));
        u8::from(found)
    }

    /// Whether a title ([`fold`]ed) begins nearly like this: with one wrong,
    /// missing, extra or swapped letter, two in longer text.
    pub(crate) fn nearly(&self, title: &str) -> bool {
        self.typos > 0
            && (self.near_start(title)
                || without_article(title).is_some_and(|b| self.near_start(b)))
    }

    /// [`Self::clean`] and [`Self::nearly`] in one.
    pub(crate) fn rate(&self, title: &str) -> Match {
        match self.clean(title) {
            0 if self.nearly(title) => Match::Typo,
            0 => Match::No,
            n => Match::Clean(n),
        }
    }

    /// Edits (Damerau-Levenshtein) between the text and the closest beginning
    /// of `title`, compared with what is forgiven.
    fn near_start(&self, title: &str) -> bool {
        let title: Vec<char> = title
            .chars()
            .take(self.letters.len() + self.typos)
            .collect();
        let width = title.len() + 1;
        let mut before = vec![0_usize; width];
        let mut above: Vec<usize> = (0..width).collect();
        let mut row = vec![0_usize; width];
        let mut last: Option<char> = None;
        for (i, &letter) in self.letters.iter().enumerate() {
            let mut left = i + 1;
            row[0] = left;
            let mut best = left;
            for j in 1..width {
                let here = title[j - 1];
                let mut cost = (above[j] + 1)
                    .min(left + 1)
                    .min(above[j - 1] + usize::from(letter != here));
                if j > 1 && letter == title[j - 2] && last == Some(here) {
                    cost = cost.min(before[j - 2] + 1);
                }
                row[j] = cost;
                left = cost;
                best = best.min(cost);
            }
            if best > self.typos {
                return false;
            }
            last = Some(letter);
            // `row` becomes `above`, `above` becomes `before`.
            std::mem::swap(&mut before, &mut above);
            std::mem::swap(&mut above, &mut row);
        }
        above.iter().min().is_some_and(|d| *d <= self.typos)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn rate(typed: &str, title: &str) -> Match {
        Query::new(typed).map_or(Match::No, |q| q.rate(&fold(title)))
    }

    #[test]
    fn text_is_compared_without_case_accents_and_punctuation() {
        assert_eq!(fold("  Amélie: Le   Fabuleux… "), "amelie le fabuleux");
        assert_eq!(fold("Schindler's List"), "schindlers list");
        assert_eq!(fold("Fast & Furious"), "fast and furious");
        assert_eq!(fold("Die Straße"), "die strasse");
        assert_eq!(fold("WALL·E"), "wall e");
        assert_eq!(fold("e\u{301}t\u{e9}"), "ete", "a mark after its letter");
        assert_eq!(fold("千と千尋"), "千と千尋");
        assert_eq!(fold(" -- ! "), "");
    }

    #[test]
    fn better_matches_rate_higher() {
        assert_eq!(rate("heat", "Heat"), Match::Clean(3));
        assert_eq!(rate("matrix", "The Matrix"), Match::Clean(3));
        assert_eq!(rate("sev", "Severance"), Match::Clean(2));
        assert_eq!(rate("mat", "The Matrix"), Match::Clean(2));
        assert_eq!(rate("the mat", "The Matrix"), Match::Clean(2));
        assert_eq!(
            rate("wife trav", "The Time Traveler's Wife"),
            Match::Clean(1)
        );
        assert_eq!(rate("rings", "The Lord of the Rings"), Match::Clean(1));
        assert_eq!(rate("wi travelers", "The Time Traveler's Wife"), Match::No);
    }

    #[test]
    fn a_typo_is_forgiven_in_longer_text_only() {
        assert_eq!(rate("sevrance", "Severance"), Match::Typo, "missing");
        assert_eq!(rate("seveerance", "Severance"), Match::Typo, "extra");
        assert_eq!(rate("sevarence", "Severance"), Match::Typo, "two wrong");
        assert_eq!(rate("goldess", "Godless"), Match::Typo, "swapped");
        assert_eq!(rate("spiderman", "Spider-Man"), Match::Typo);
        assert_eq!(rate("matrx rel", "The Matrix Reloaded"), Match::Typo);
        assert_eq!(rate("sve", "Severance"), Match::No, "three letters");
        assert_eq!(rate("saverence", "Westworld"), Match::No);
        assert_eq!(rate("hxxt", "Heat"), Match::No, "two typos in a short text");
    }

    #[test]
    fn text_without_letters_is_no_search() {
        for text in ["", "   ", "?!", "🍿", "'"] {
            assert!(Query::new(text).is_none(), "{text:?}");
        }
        assert!(Query::new("9").is_some());
    }
}
