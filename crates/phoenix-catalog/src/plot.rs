//! Binary term frequency and local inverse document frequency for short blurbs.
//! Index anchors first and cap the local vocabulary independent of catalog size.

use crate::themes::singular;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// Maximum number of history titles compared to any candidate.
pub const MAX_ANCHORS: usize = 20;

/// Most words kept of one title.
const MAX_WORDS: usize = 64;

/// Words that say nothing about a story, sorted.
#[rustfmt::skip]
const STOP: &[&str] = &[
    "about", "across", "after", "against", "all", "along", "also", "among", "and", "another",
    "any", "are", "around", "back", "based", "because", "become", "becomes", "been", "before",
    "begin", "begins", "being", "between", "both", "but", "called", "can", "come", "comes",
    "coming", "could", "day", "days", "did", "does", "doing", "down", "during", "each", "even",
    "ever", "every", "few", "film", "find", "finds", "first", "five", "following", "follows",
    "for", "four", "from", "get", "gets", "getting", "goes", "going", "had", "has", "have",
    "help", "helps", "her", "hers", "herself", "him", "himself", "his", "how", "however", "into",
    "its", "itself", "just", "life", "like", "lives", "living", "long", "make", "makes",
    "making", "man", "many", "men", "more", "most", "movie", "much", "must", "named", "new",
    "nor", "not", "now", "off", "old", "one", "only", "other", "our", "ours", "out", "over",
    "own", "people", "same", "season", "series", "set", "sets", "she", "should", "show", "some",
    "soon", "still", "story", "such", "take", "takes", "taking", "tells", "than", "that", "the",
    "their", "them", "themselves", "then", "there", "these", "they", "thing", "things", "this",
    "those", "three", "through", "time", "too", "tries", "try", "trying", "turn", "turns", "two",
    "under", "until", "upon", "very", "was", "way", "were", "what", "when", "where", "which",
    "while", "who", "whom", "whose", "why", "will", "with", "within", "without", "woman",
    "women", "world", "would", "year", "years", "you", "young", "your",
];

/// A word without its most common endings, so "robots" and "robot" or
/// "haunted" and "haunting" are the same.
fn stem(word: &str) -> String {
    let mut w = singular(word).into_owned();
    if w.len() > 6 && w.ends_with("ing") {
        w.truncate(w.len() - 3);
    } else if w.len() > 5 && w.ends_with("ed") {
        w.truncate(w.len() - 2);
    }
    w
}

/// A compact, shared set of distinct words. Bound both input scanning and storage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plot(Arc<[u64]>);

impl Plot {
    /// The first [`MAX_WORDS`] telling words in the first 2 KiB of `text`: a
    /// title's name, what the catalog tags it with and its synopsis.
    pub fn new(text: &str) -> Self {
        let mut words = Vec::new();
        let mut end = text.len().min(2048);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let text = &text[..end];
        for w in text.split(|c: char| !c.is_alphanumeric()) {
            if w.len() < 3 || w.len() > 40 {
                continue;
            }
            let word = w.to_lowercase();
            if STOP.binary_search(&word.as_str()).is_ok() {
                continue;
            }
            let mut h = DefaultHasher::new();
            stem(&word).hash(&mut h);
            let token = h.finish();
            if !words.contains(&token) {
                words.push(token);
            }
            if words.len() == MAX_WORDS {
                break;
            }
        }
        words.sort_unstable();
        Self(words.into())
    }

    /// The hashed words, sorted. The hash may differ between app builds.
    pub fn words(&self) -> &[u64] {
        &self.0
    }

    /// Rebuilds what [`Self::words`] returned.
    pub fn from_words(mut words: Vec<u64>) -> Self {
        words.sort_unstable();
        words.dedup();
        words.truncate(MAX_WORDS);
        Self(words.into())
    }
}

#[derive(Default)]
struct Term {
    anchors: u32,
    documents: u32,
    weight: f32,
}

/// Inverted index over at most 20 anchors, built once per ranking pass.
#[derive(Default)]
pub struct PlotIndex {
    terms: HashMap<u64, Term>,
    sizes: [f32; MAX_ANCHORS],
    unseen: f32,
}

impl PlotIndex {
    /// Computes weights from the current pool, without retaining its descriptions.
    #[allow(clippy::cast_precision_loss)]
    pub fn new<'a>(
        anchors: impl IntoIterator<Item = &'a Plot>,
        pool: impl IntoIterator<Item = &'a Plot>,
    ) -> Self {
        let mut index = Self::default();
        let anchors: Vec<_> = anchors.into_iter().take(MAX_ANCHORS).collect();
        for (i, p) in anchors.iter().enumerate() {
            for token in &*p.0 {
                index.terms.entry(*token).or_default().anchors |= 1 << i;
            }
        }
        if index.terms.is_empty() {
            return index;
        }
        let mut n = 0u32;
        for p in pool {
            if p.0.is_empty() {
                continue;
            }
            n += 1;
            for token in &*p.0 {
                if index.terms.len() < 8192 {
                    index.terms.entry(*token).or_default().documents += 1;
                } else if let Some(t) = index.terms.get_mut(token) {
                    t.documents += 1;
                }
            }
        }
        // Binary TF. The same IDF squared belongs in both norms and the dot product.
        let squared =
            |df: u32| (1.0 + ((1.0 + n as f32) / (1.0 + df as f32)).ln().min(3.0)).powi(2);
        index.unseen = squared(0);
        for t in index.terms.values_mut() {
            t.weight = squared(t.documents);
        }
        for (i, p) in anchors.iter().enumerate() {
            index.sizes[i] = p.0.iter().map(|k| index.terms[k].weight).sum();
        }
        index
    }

    /// Length-normalized TF-IDF overlap. One shared word alone is too noisy.
    #[allow(clippy::cast_precision_loss)]
    pub fn scores(&self, plot: &Plot) -> [f32; MAX_ANCHORS] {
        let mut scores = [0.0; MAX_ANCHORS];
        if self.terms.is_empty() || plot.0.len() < 2 {
            return scores;
        }
        let mut hits = [0u8; MAX_ANCHORS];
        let mut matched = 0;
        let mut norm = 0.0;
        for token in &*plot.0 {
            if let Some(t) = self.terms.get(token) {
                norm += t.weight;
                let mut bits = t.anchors;
                matched |= bits;
                while bits != 0 {
                    let i = bits.trailing_zeros() as usize;
                    scores[i] += t.weight;
                    hits[i] += 1;
                    bits &= bits - 1;
                }
            } else {
                norm += self.unseen;
            }
        }
        while matched != 0 {
            let i = matched.trailing_zeros() as usize;
            scores[i] = if hits[i] < 2 {
                0.0
            } else {
                // Two incidental words should not independently qualify a title.
                let confidence = if hits[i] == 2 { 0.4 } else { 1.0 };
                confidence * (scores[i] / (self.sizes[i] * norm).sqrt()).min(1.0)
            };
            matched &= matched - 1;
        }
        scores
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_incidental_overlap_cannot_link_two_plots() {
        let seed = Plot::new("Berlin summer wedding reunion");
        let other = Plot::new("Berlin summer murder detective");
        let rest = Plot::new("Rocket launch rescue mission");
        let idx = PlotIndex::new(
            [&seed],
            std::iter::once(&other).chain(std::iter::repeat_n(&rest, 99)),
        );
        assert!(idx.scores(&other)[0] < 0.45);
        assert!(idx.scores(&seed)[0] > 0.99);
        assert_eq!(Plot::new(&("winter ".repeat(60) + "storm")).0.len(), 2);
    }

    #[test]
    fn forms_of_a_word_are_the_same_and_filler_is_left_out() {
        assert!(STOP.is_sorted(), "found by binary search");
        let a = Plot::new("Haunted robots and their stories");
        assert_eq!(a, Plot::new("The haunting of a robot: a story, stories"));
        assert_eq!(a.words().len(), 3);
        assert_ne!(Plot::new("ring"), Plot::new("r"));
    }

    #[test]
    fn rare_pairs_win_and_repeated_words_do_not_count() {
        let seed = Plot::new("stolen jewels orbital colony");
        let rare = Plot::new("orbital colony");
        let common = Plot::new("stolen jewels");
        let idx = PlotIndex::new([&seed], [&rare, &common, &common, &common]);
        assert!(idx.scores(&rare)[0] > idx.scores(&common)[0]);
        assert_eq!(idx.scores(&Plot::new("colony colony Earth"))[0], 0.0);
        assert!(Plot::new(&"🌅é".repeat(1000)).0.len() <= MAX_WORDS);
    }
}
