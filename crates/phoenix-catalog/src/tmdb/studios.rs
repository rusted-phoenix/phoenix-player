//! The Studio filter of Movies and Series (ADR 0057): a fixed list of big names,
//! each with the TMDB companies (movies) and networks or companies (series)
//! behind it. A name shows on a page only where it has ids: TMDB lists who
//! *made* a film, so streamers have few films, and some studios few series.

use crate::Studio;
use phoenix_tmdb::Kind;

/// One entry of the Studio menu.
struct Entry {
    /// [`crate::ListQuery::studio`] key.
    key: &'static str,
    /// Brand name (not translated).
    name: &'static str,
    /// Movies: production companies.
    movie_companies: &'static [u64],
    /// Series: networks.
    tv_networks: &'static [u64],
    /// Series: production companies.
    tv_companies: &'static [u64],
}

/// Ids checked on live TMDB, 2026-12-20; an id list is empty where fewer than
/// about 15 titles with 100+ votes were found (see ADR 0057 for the counts).
const ENTRIES: &[Entry] = &[
    Entry {
        key: "hbo",
        name: "HBO",
        movie_companies: &[7429, 3268],
        tv_networks: &[49],
        tv_companies: &[],
    },
    Entry {
        key: "netflix",
        name: "Netflix",
        movie_companies: &[178_464, 323_969, 185_004, 198_834],
        tv_networks: &[213],
        tv_companies: &[],
    },
    Entry {
        key: "apple",
        name: "Apple TV+",
        movie_companies: &[194_232],
        tv_networks: &[2552],
        tv_companies: &[],
    },
    Entry {
        key: "disney-plus",
        name: "Disney+",
        movie_companies: &[],
        tv_networks: &[2739],
        tv_companies: &[],
    },
    Entry {
        key: "prime-video",
        name: "Prime Video",
        movie_companies: &[210_099, 20580],
        tv_networks: &[1024],
        tv_companies: &[],
    },
    Entry {
        key: "fx",
        name: "FX",
        movie_companies: &[],
        tv_networks: &[88],
        tv_companies: &[],
    },
    Entry {
        key: "amc",
        name: "AMC",
        movie_companies: &[],
        tv_networks: &[174],
        tv_companies: &[],
    },
    Entry {
        key: "bbc",
        name: "BBC",
        movie_companies: &[288],
        tv_networks: &[4, 332, 3, 100],
        tv_companies: &[],
    },
    Entry {
        key: "disney",
        name: "Disney",
        movie_companies: &[2],
        // Disney Channel: as a company Disney has hardly any series.
        tv_networks: &[54],
        tv_companies: &[],
    },
    Entry {
        key: "disney-animation",
        name: "Disney Animation",
        movie_companies: &[6125],
        tv_networks: &[],
        tv_companies: &[],
    },
    Entry {
        key: "pixar",
        name: "Pixar",
        movie_companies: &[3],
        tv_networks: &[],
        tv_companies: &[],
    },
    Entry {
        key: "marvel",
        name: "Marvel",
        movie_companies: &[420],
        tv_networks: &[],
        tv_companies: &[420, 38679],
    },
    Entry {
        key: "lucasfilm",
        name: "Lucasfilm",
        movie_companies: &[1],
        tv_networks: &[],
        tv_companies: &[1],
    },
];

impl Entry {
    /// Its `(companies, networks)` for `kind`.
    fn ids(&self, kind: Kind) -> (&'static [u64], &'static [u64]) {
        match kind {
            Kind::Movie => (self.movie_companies, &[]),
            Kind::Tv => (self.tv_companies, self.tv_networks),
        }
    }
}

/// What a studio filter asks TMDB for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct StudioIds {
    /// Made by any of these companies.
    pub(crate) companies: Vec<u64>,
    /// Aired on any of these networks (series).
    pub(crate) networks: Vec<u64>,
}

/// The Studio menu for `kind`, in list order (names without titles there left out).
pub(crate) fn studio_list(kind: Kind) -> Vec<Studio> {
    ENTRIES
        .iter()
        .filter(|e| {
            let (c, n) = e.ids(kind);
            !c.is_empty() || !n.is_empty()
        })
        .map(|e| Studio {
            key: e.key.to_owned(),
            name: e.name.to_owned(),
        })
        .collect()
}

/// The ids behind a [`crate::ListQuery::studio`] key; `None` for no filter or
/// a key with nothing for `kind`.
pub(crate) fn studio_ids(kind: Kind, key: &str) -> Option<StudioIds> {
    let key = key.trim();
    let (companies, networks) = ENTRIES.iter().find(|e| e.key == key)?.ids(kind);
    (!companies.is_empty() || !networks.is_empty()).then(|| StudioIds {
        companies: companies.to_vec(),
        networks: networks.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(kind: Kind) -> Vec<String> {
        studio_list(kind).into_iter().map(|s| s.key).collect()
    }

    #[test]
    fn each_page_lists_only_names_with_titles_there() {
        let movies = keys(Kind::Movie);
        let series = keys(Kind::Tv);
        for both in [
            "hbo",
            "netflix",
            "apple",
            "prime-video",
            "bbc",
            "disney",
            "marvel",
        ] {
            assert!(movies.iter().any(|k| k == both), "{both} on Movies");
            assert!(series.iter().any(|k| k == both), "{both} on Series");
        }
        for series_only in ["disney-plus", "fx", "amc"] {
            assert!(
                !movies.iter().any(|k| k == series_only),
                "{series_only} off Movies"
            );
            assert!(series.iter().any(|k| k == series_only));
        }
        for movies_only in ["disney-animation", "pixar"] {
            assert!(movies.iter().any(|k| k == movies_only));
            assert!(
                !series.iter().any(|k| k == movies_only),
                "{movies_only} off Series"
            );
        }
        assert_eq!(series[0], "hbo", "the user's order");
    }

    #[test]
    fn keys_map_to_companies_or_networks() {
        assert_eq!(
            studio_ids(Kind::Tv, "bbc"),
            Some(StudioIds {
                companies: vec![],
                networks: vec![4, 332, 3, 100]
            })
        );
        assert_eq!(
            studio_ids(Kind::Tv, "marvel").map(|s| s.companies),
            Some(vec![420, 38679])
        );
        assert_eq!(studio_ids(Kind::Movie, "fx"), None, "no FX films");
        assert_eq!(studio_ids(Kind::Movie, "nope"), None);
    }
}
