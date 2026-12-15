//! Binary term frequency and local inverse document frequency for short blurbs.
//! Only index terms in the query titles. Memory is independent of catalog size.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

/// Maximum number of history titles compared to any candidate.
pub const MAX_ANCHORS: usize = 20;

/// A compact, shared set of distinct words. Bound both input scanning and storage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plot(Arc<[u64]>);

impl Plot {
    /// Extracts up to 48 useful words from the first 2 KiB of a synopsis.
    pub fn new(text: &str) -> Self {
        let mut words = Vec::new();
        let mut end = text.len().min(2048);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let text = &text[..end];
        for w in text.split(|c: char| !c.is_alphanumeric()) {
            if w.len() < 4 || w.len() > 40 {
                continue;
            }
            let word = w.to_lowercase();
            if matches!(
                word.as_str(),
                "that"
                    | "this"
                    | "with"
                    | "from"
                    | "their"
                    | "they"
                    | "them"
                    | "what"
                    | "when"
                    | "where"
                    | "while"
                    | "which"
                    | "will"
                    | "after"
                    | "into"
                    | "must"
                    | "before"
                    | "about"
                    | "through"
                    | "against"
                    | "between"
                    | "over"
                    | "only"
                    | "have"
                    | "finds"
                    | "himself"
                    | "herself"
                    | "young"
                    | "life"
                    | "story"
                    | "world"
                    | "becomes"
            ) {
                continue;
            }
            let mut h = DefaultHasher::new();
            word.hash(&mut h);
            words.push(h.finish());
            if words.len() == 48 {
                break;
            }
        }
        words.sort_unstable();
        words.dedup();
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
}

impl PlotIndex {
    /// Computes weights from the current pool, without retaining its descriptions.
    #[allow(clippy::cast_precision_loss)]
    pub fn new<'a>(
        anchors: impl IntoIterator<Item = &'a Plot>,
        pool: impl IntoIterator<Item = &'a Plot>,
    ) -> Self {
        let mut index = Self::default();
        for (i, p) in anchors.into_iter().take(MAX_ANCHORS).enumerate() {
            index.sizes[i] = p.0.len() as f32;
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
                if let Some(t) = index.terms.get_mut(token) {
                    t.documents += 1;
                }
            }
        }
        for t in index.terms.values_mut() {
            t.weight = 1.0
                + ((1.0 + n as f32) / (1.0 + t.documents as f32))
                    .ln()
                    .min(3.0);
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
        for token in &*plot.0 {
            if let Some(t) = self.terms.get(token) {
                let mut bits = t.anchors;
                matched |= bits;
                while bits != 0 {
                    let i = bits.trailing_zeros() as usize;
                    scores[i] += t.weight;
                    hits[i] += 1;
                    bits &= bits - 1;
                }
            }
        }
        while matched != 0 {
            let i = matched.trailing_zeros() as usize;
            scores[i] = if hits[i] < 2 {
                0.0
            } else {
                (scores[i] / (self.sizes[i] * plot.0.len() as f32).sqrt()).min(1.0)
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
    fn rare_pairs_win_and_repeated_words_do_not_count() {
        let seed = Plot::new("stolen jewels orbital colony");
        let rare = Plot::new("orbital colony");
        let common = Plot::new("stolen jewels");
        let idx = PlotIndex::new([&seed], [&rare, &common, &common, &common]);
        assert!(idx.scores(&rare)[0] > idx.scores(&common)[0]);
        assert_eq!(idx.scores(&Plot::new("colony colony Earth"))[0], 0.0);
        assert!(Plot::new(&"🌅é".repeat(1000)).0.len() <= 48);
    }
}
