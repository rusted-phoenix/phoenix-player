//! Frozen synthetic catalog and histories for the offline recommendation
//! evaluation (`recommend_eval.rs`). Every title, person and id is invented.
//!
//! Frozen at the A1 checkpoint of the advanced recommendations work: change
//! titles, histories or judgments only by retiring the affected cases to
//! regression tests and adding fresh ones (never to make a ranking look better).
//!
//! Relevance judgments are written by hand per history (2 = what the user
//! actually watched next, 1 = a plausible good pick), never derived from the
//! scoring formula. Unjudged titles are unknown, not negative.
#![allow(dead_code)]

use phoenix_catalog::TitleProfile;
use phoenix_catalog::plot::Plot;
use phoenix_core::ContentKind;
use phoenix_recommend::{HistoryEntry, Signals};

pub mod fresh;
pub mod server;
pub mod tmdb_server;

/// The fixed UTC cutoff every history is replayed at (2026-11-27 00:00 UTC).
pub const NOW: i64 = 1_795_737_600;
const DAY: i64 = 86_400;

/// Which provider's metadata conventions a replay uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// TMDB: vote counts as familiarity, `kw:` keyword themes, ratings for all.
    Tmdb,
    /// Legacy (Cinemeta + Wikidata): small popularity scale, `Q` ids, small
    /// titles unrated.
    Legacy,
}

impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Self::Tmdb => "tmdb",
            Self::Legacy => "legacy",
        }
    }
}

/// One catalog title, provider-neutral.
#[derive(Debug, Clone)]
pub struct Title {
    pub id: &'static str,
    pub kind: ContentKind,
    pub title: String,
    pub year: u16,
    pub genres: &'static [&'static str],
    pub rating: f32,
    pub votes: u32,
    /// Directors (movies) or creators (shows).
    pub makers: &'static [&'static str],
    pub cast: &'static [&'static str],
    pub countries: &'static [&'static str],
    /// Curated concept keys (same in both shapes).
    pub concepts: &'static [&'static str],
    /// Niche subjects (`kw:` on TMDB, `Q` ids in Legacy).
    pub niche: &'static [&'static str],
    pub plot: &'static str,
}

const NICHE: &[&str] = &[
    "first-contact",
    "con-artist",
    "gothic",
    "nordic-noir",
    "true-crime",
    "serial-killer",
    "dragons",
    "medical",
    "workplace",
    "world-war-ii",
    "world-war-i",
];

impl Title {
    /// The profile a provider of `shape` would hand the ranker.
    pub fn profile(&self, shape: Shape) -> TitleProfile {
        let mut themes: Vec<String> = self.concepts.iter().map(|c| (*c).to_owned()).collect();
        for n in self.niche {
            themes.push(match shape {
                Shape::Tmdb => format!("kw:{n}"),
                Shape::Legacy => {
                    let i = NICHE.iter().position(|k| k == n).unwrap_or(99);
                    format!("Q{}", 90_000 + i)
                }
            });
        }
        themes.sort();
        themes.dedup();
        let (directors, writers) = match self.kind {
            ContentKind::Movie => (owned(self.makers), Vec::new()),
            ContentKind::Show => (Vec::new(), owned(self.makers)),
        };
        TitleProfile {
            imdb_id: self.id.to_owned(),
            title: self.title.clone(),
            plot: Plot::new(self.plot),
            year: Some(self.year),
            genres: owned(self.genres),
            rating: match shape {
                Shape::Legacy if self.votes < 3_000 => None,
                _ => Some(self.rating),
            },
            popularity: Some(match shape {
                Shape::Tmdb => f64::from(self.votes),
                Shape::Legacy => f64::from(self.votes).sqrt() / 20.0,
            }),
            directors,
            writers,
            cast: owned(self.cast),
            countries: owned(self.countries),
            themes,
        }
    }
}

fn owned(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[allow(clippy::too_many_arguments)]
const fn t(
    id: &'static str,
    kind: ContentKind,
    year: u16,
    genres: &'static [&'static str],
    rating: f32,
    votes: u32,
    makers: &'static [&'static str],
    cast: &'static [&'static str],
    concepts: &'static [&'static str],
    niche: &'static [&'static str],
    plot: &'static str,
) -> (&'static str, Title0) {
    (
        id,
        Title0 {
            kind,
            year,
            genres,
            rating,
            votes,
            makers,
            cast,
            concepts,
            niche,
            plot,
        },
    )
}

/// Everything but the title text and countries (kept `const`-friendly).
pub struct Title0 {
    kind: ContentKind,
    year: u16,
    genres: &'static [&'static str],
    rating: f32,
    votes: u32,
    makers: &'static [&'static str],
    cast: &'static [&'static str],
    concepts: &'static [&'static str],
    niche: &'static [&'static str],
    plot: &'static str,
}

use ContentKind::{Movie as M, Show as S};

/// (id, title, countries, data) for the hand-made titles.
#[rustfmt::skip]
const HANDMADE: &[(&str, &[&str], (&str, Title0))] = &[
    // A: space science fiction.
    ("Starfall", &["United States"], t("tt9100001", M, 2016, &["Sci-Fi", "Adventure", "Drama"], 8.1, 42_000, &["Ava Lund"], &["Mara Quill", "Jon Pell"], &["space"], &["first-contact"], "A pilot answers a distress call from a derelict ship orbiting a dead star and meets the first alien voice humanity has heard")),
    ("Orbit of Silence", &["United States"], t("tt9100002", M, 2019, &["Sci-Fi", "Drama", "Mystery"], 7.8, 18_000, &["Ava Lund"], &["Theo Banks"], &["space"], &["first-contact"], "Astronauts on a research station decode a silent alien signal while their orbit slowly decays")),
    ("The Long Dark Between", &["United Kingdom"], t("tt9100003", M, 2021, &["Sci-Fi", "Thriller"], 7.5, 9_000, &["Ilse Varga"], &["Mara Quill"], &["space"], &[], "A cargo crew drifts between stars after the engine fails and someone aboard sabotages the oxygen")),
    ("Halo Drift", &["United Kingdom"], t("tt9100004", M, 2023, &["Sci-Fi", "Adventure"], 7.2, 5_000, &["Ilse Varga"], &["Ben Ortu"], &["space", "time travel"], &[], "A salvage pilot loops through the same hour near a ring station and must change the crash of her ship")),
    ("Signal Lost", &["Canada"], t("tt9100005", M, 2014, &["Sci-Fi", "Mystery", "Drama"], 7.9, 2_800, &["Rafe Collins"], &["Nia Holt"], &["space"], &["first-contact"], "A radio astronomer hears an alien signal repeat her own childhood words from a distant star")),
    ("Event Horizon Station", &["United States"], t("tt9100006", M, 2024, &["Sci-Fi", "Horror"], 6.4, 7_000, &["Kurt Mox"], &[], &["space"], &[], "Miners on a station near a black hole are hunted by something that came back through the dark")),
    ("Chronoline", &["Canada"], t("tt9100007", M, 2018, &["Sci-Fi", "Thriller"], 7.6, 25_000, &["Rafe Collins"], &["Theo Banks"], &["time travel"], &[], "A physicist sends messages one day into the past and watches her present unravel")),
    ("Starfall II", &["United States"], t("tt9100008", M, 2022, &["Sci-Fi", "Action", "Adventure"], 6.6, 30_000, &["Ben Kade"], &["Jon Pell"], &["space"], &[], "The crew returns to the dead star to fight an alien armada in a loud sequel")),
    // B: heist crime.
    ("Glass Vault", &["United States"], t("tt9100101", M, 2015, &["Crime", "Thriller"], 7.7, 30_000, &["Leo Marsh"], &["Dex Rowan", "Ana Petrov"], &["heist"], &[], "A crew of thieves plans to empty a glass vault under a casino during a blackout")),
    ("The Night Exchange", &["United States"], t("tt9100102", M, 2018, &["Crime", "Thriller", "Drama"], 7.4, 15_000, &["Leo Marsh"], &["Ana Petrov"], &["heist"], &[], "A safecracker robs the stock exchange at night to free her brother from a gang debt")),
    ("Six Locks", &["United Kingdom"], t("tt9100103", M, 2020, &["Crime", "Comedy"], 7.0, 20_000, &["Pia Sorel"], &["Dex Rowan"], &["heist"], &[], "Six amateur thieves try to rob a museum with six impossible locks and keep failing")),
    ("Copper Line", &["United Kingdom"], t("tt9100104", M, 2022, &["Crime", "Action"], 6.8, 12_000, &["Pia Sorel"], &[], &["heist"], &[], "A train heist crew hijacks a freight line carrying copper bars across the border")),
    ("Ledger", &["Sweden"], t("tt9100105", M, 2017, &["Crime", "Drama"], 7.9, 4_000, &["Tomas Ek"], &["Ana Petrov"], &[], &["con-artist"], "A con artist cooks the books of a bank and robs it from inside without a gun")),
    ("Glass Vault 2", &["United States"], t("tt9100106", M, 2019, &["Crime", "Thriller"], 6.1, 22_000, &["Leo Marsh"], &["Dex Rowan"], &["heist"], &[], "The thieves return for a second vault and a weaker plan")),
    // C: vampire and gothic horror.
    ("Pale Hours", &["Romania"], t("tt9100201", M, 2014, &["Horror", "Drama"], 7.3, 12_000, &["Edda Krane"], &["Lio Varn"], &["vampire"], &["gothic"], "A lonely nurse falls for a vampire who visits the hospital only in the pale hours before dawn")),
    ("Blood Orchard", &["Romania"], t("tt9100202", M, 2019, &["Horror", "Thriller"], 6.9, 8_000, &["Edda Krane"], &["Sun Hae"], &["vampire"], &[], "Apple pickers on a remote orchard discover their employer feeds on blood")),
    ("Nocturne Hill", &["United Kingdom"], t("tt9100203", M, 2022, &["Horror", "Mystery"], 6.7, 6_000, &["Mats Orel"], &["Lio Varn"], &["haunted house"], &["gothic"], "A family inherits a haunted house on a hill where the piano plays at night")),
    ("The Hollow Bride", &["United Kingdom"], t("tt9100204", M, 2017, &["Horror", "Fantasy"], 7.1, 3_500, &["Mats Orel"], &[], &["vampire"], &["gothic"], "A bride in a gothic castle learns her groom is a centuries old vampire")),
    ("Red Meridian", &["United States"], t("tt9100205", M, 2021, &["Horror", "Western"], 7.4, 2_500, &["Gus Tarr"], &[], &["vampire"], &[], "Settlers crossing the desert are stalked by vampires who ride at night")),
    ("Screamfest Weekend", &["United States"], t("tt9100206", M, 2023, &["Horror", "Comedy"], 5.6, 9_000, &["Ty Bale"], &[], &["slasher"], &[], "Teenagers at a music festival are picked off by a masked killer")),
    // D: romantic comedy and romance.
    ("Paper Hearts", &["United States"], t("tt9100301", M, 2016, &["Comedy", "Romance"], 7.0, 20_000, &["Lucy Fenn"], &["Clara Moss", "Ravi Dutt"], &[], &[], "Two rival stationery shop owners fall in love while trading insults by letter")),
    ("Second Spring", &["United States"], t("tt9100302", M, 2019, &["Romance", "Drama"], 7.2, 11_000, &["Lucy Fenn"], &["Clara Moss"], &[], &[], "A widow and a gardener find love again in a small town spring")),
    ("Summer in Lisbon", &["Portugal"], t("tt9100303", M, 2021, &["Comedy", "Romance"], 6.8, 9_000, &["Ines Valo"], &["Ravi Dutt"], &["travel"], &[], "A tour guide and a stranded tourist fall for each other over one summer in Lisbon")),
    ("The Wedding Plan", &["United States"], t("tt9100304", M, 2018, &["Comedy", "Romance"], 6.5, 14_000, &["Ines Valo"], &[], &["wedding"], &[], "A wedding planner falls for the best man while saving a disastrous wedding")),
    ("Notes for June", &["United States"], t("tt9100305", M, 2023, &["Romance", "Drama"], 7.5, 2_000, &["Kit Arlo"], &["Clara Moss"], &[], &[], "A music teacher leaves love notes for a stranger she meets on the morning train")),
    // E: war and history.
    ("Iron Winter", &["Germany"], t("tt9100401", M, 2017, &["War", "Drama", "History"], 8.0, 35_000, &["Henrik Saal"], &["Oskar Lind"], &[], &["world-war-ii"], "Soldiers trapped in a frozen city survive the last winter of the war")),
    ("The Last Garrison", &["Germany"], t("tt9100402", M, 2020, &["War", "Action", "History"], 7.3, 16_000, &["Henrik Saal"], &[], &[], &["world-war-ii"], "A garrison holds a bridge against a tank column in the final days of the war")),
    ("Embers of Verdun", &["France"], t("tt9100403", M, 2015, &["War", "Drama"], 7.8, 6_000, &["Celine Dore"], &["Oskar Lind"], &[], &["world-war-i"], "Two brothers fight on opposite sides of the trenches at Verdun")),
    ("Crown and Exile", &["France"], t("tt9100404", M, 2019, &["History", "Drama", "Biography"], 7.6, 9_000, &["Celine Dore"], &[], &["monarchy"], &[], "A deposed queen plots her return from exile across the channel")),
    ("Silent Front", &["Poland"], t("tt9100405", M, 2022, &["War", "Thriller"], 7.0, 4_000, &["Aleks Bern"], &[], &["spy"], &["world-war-ii"], "A spy radio operator hides in occupied Warsaw while the front moves closer")),
    // F: family animation.
    ("Pip and the Moon Kite", &["Japan"], t("tt9100501", M, 2018, &["Animation", "Family", "Adventure"], 7.9, 30_000, &["Nori Sato"], &[], &["family"], &[], "A girl and her kite fly to the moon to bring back her grandfather's lost song")),
    ("Paws of Thunder", &["Japan"], t("tt9100502", M, 2021, &["Animation", "Comedy", "Family"], 7.0, 22_000, &["Nori Sato"], &[], &["family"], &[], "A clumsy storm dog must learn to make thunder before the summer festival")),
    ("The Clockwork Fox", &["France"], t("tt9100503", M, 2016, &["Animation", "Fantasy", "Family"], 7.6, 12_000, &["Elin Barr"], &[], &["family"], &[], "A clockwork fox escapes a toy shop to find the boy who wound him")),
    ("Puddle Planet", &["France"], t("tt9100504", M, 2023, &["Animation", "Sci-Fi", "Family"], 6.9, 8_000, &["Elin Barr"], &[], &["family", "space"], &[], "Two frogs build a rocket to visit a planet made of puddles")),
    // G: documentaries.
    ("Cold Trail: Ohio", &["United States"], t("tt9100601", M, 2019, &["Documentary", "Crime"], 7.8, 5_000, &["Ray Dunn"], &[], &[], &["true-crime"], "Detectives reopen an unsolved murder from a small Ohio town")),
    ("The Cartel Accountant", &["United States"], t("tt9100602", M, 2021, &["Documentary", "Crime", "Biography"], 7.5, 3_500, &["Ray Dunn"], &[], &[], &["true-crime"], "The accountant of a drug cartel tells how he laundered billions")),
    ("Blue Deep", &["United Kingdom"], t("tt9100603", M, 2018, &["Documentary"], 8.6, 9_000, &["Ama Reyes"], &[], &["nature"], &[], "Cameras descend to the deepest ocean trenches and the creatures living there")),
    // H: blockbusters (very popular, broad).
    ("Titan Force", &["United States"], t("tt9100701", M, 2019, &["Action", "Adventure", "Sci-Fi"], 6.9, 400_000, &["Max Rourke"], &["Chad Steele"], &[], &[], "A team of armored heroes stops a giant robot from flattening the city")),
    ("Titan Force: Reckoning", &["United States"], t("tt9100702", M, 2022, &["Action", "Adventure", "Sci-Fi"], 6.5, 300_000, &["Max Rourke"], &["Chad Steele"], &[], &[], "The armored heroes face an even bigger robot")),
    ("Night Warden", &["United States"], t("tt9100703", M, 2021, &["Action", "Crime"], 7.1, 250_000, &["Dana Vey"], &["Chad Steele"], &[], &[], "A masked vigilante cleans up the docks of a corrupt city")),
    ("Megaquake", &["United States"], t("tt9100704", M, 2020, &["Action", "Thriller"], 5.9, 150_000, &["Max Rourke"], &[], &[], &[], "A geologist races across a collapsing coast during the largest earthquake ever")),
    ("Blaze Patrol", &["United States"], t("tt9100705", M, 2024, &["Action", "Comedy"], 6.2, 120_000, &["Dana Vey"], &["Chad Steele"], &[], &[], "Two mismatched firefighters chase an arsonist through the city")),
    // I: Korean thrillers.
    ("The Seventh Night", &["South Korea"], t("tt9100801", M, 2018, &["Thriller", "Mystery", "Crime"], 7.9, 15_000, &["Park Ji-ho"], &["Kim Seo-yun"], &[], &["serial-killer"], "A detective chases a killer who strikes every seventh night in the rain")),
    ("Rain on Mapo", &["South Korea"], t("tt9100802", M, 2021, &["Thriller", "Drama"], 7.6, 7_000, &["Park Ji-ho"], &[], &["police"], &[], "A disgraced police officer hunts the man who framed him through rainy Seoul")),
    ("Silent Witness Seoul", &["South Korea"], t("tt9100803", M, 2016, &["Crime", "Thriller"], 7.4, 5_000, &["Lee Dae-sung"], &["Kim Seo-yun"], &[], &["serial-killer"], "The only witness to a serial killer cannot speak and must be protected")),
    ("Ferry Point", &["South Korea"], t("tt9100804", M, 2023, &["Thriller", "Drama"], 7.2, 3_000, &["Lee Dae-sung"], &[], &["police"], &[], "A ferry captain hides evidence of a crime from the coast police")),
    // J: same-name and same-cast traps.
    ("Starfall", &["United States"], t("tt9100901", M, 1978, &["Western", "Drama"], 6.8, 1_200, &["Hal Brody"], &[], &[], &[], "A drifter rides into a mining town the night a meteor falls")),
    ("Glass Vault", &["United States"], t("tt9100902", M, 2024, &["Romance", "Drama"], 6.2, 3_000, &["Ines Valo"], &[], &[], &[], "A glassblower and a widowed architect slowly fall in love")),
    ("Seaside Diary", &["United States"], t("tt9100903", M, 2020, &["Romance", "Comedy"], 6.7, 8_000, &["Lucy Fenn"], &["Mara Quill"], &["travel"], &[], "A travel writer and a fisherman swap diaries for a summer by the sea")),
    // K: fantasy.
    ("The Ninth Crown", &["New Zealand"], t("tt9101001", M, 2017, &["Fantasy", "Adventure"], 7.5, 28_000, &["Orrin Hale"], &["Wren Talbot"], &[], &["dragons"], "A stable boy carries the ninth crown across a land ruled by dragons")),
    ("Ashen Throne", &["New Zealand"], t("tt9101002", M, 2020, &["Fantasy", "Action"], 7.0, 16_000, &["Orrin Hale"], &[], &[], &["dragons"], "A dragon rider claims an ashen throne after the old king burns")),
    ("The Wandering Spire", &["Ireland"], t("tt9101003", M, 2022, &["Fantasy", "Adventure", "Family"], 7.2, 6_000, &["Fia Moren"], &[], &["magic school"], &[], "Students of a walking magic school must steer it away from war")),
    // Shows.
    ("Precinct Nine", &["United States"], t("tt9200001", S, 2016, &["Crime", "Drama"], 8.3, 60_000, &["Hana Bell"], &["Ivo Marsh"], &["police"], &[], "Detectives of a city precinct work murders while fighting corruption in their own ranks")),
    ("Harbor Kings", &["United States"], t("tt9200002", S, 2019, &["Crime", "Drama", "Thriller"], 8.0, 40_000, &["Hana Bell"], &["Ivo Marsh"], &["organized crime"], &[], "A dock workers family runs smuggling through the harbor while police close in")),
    ("The Fixer's Ledger", &["Sweden"], t("tt9200003", S, 2021, &["Crime", "Drama"], 7.7, 15_000, &["Tomas Ek"], &[], &[], &["con-artist"], "A con artist accountant fixes the books for criminals until one client wants him dead")),
    ("Cold Coast", &["Sweden"], t("tt9200004", S, 2018, &["Crime", "Mystery", "Drama"], 7.9, 9_000, &["Sigrid Ahl"], &[], &[], &["nordic-noir"], "A detective returns to her frozen coastal hometown to investigate a drowned girl")),
    ("Frostmark", &["Sweden"], t("tt9200005", S, 2022, &["Crime", "Mystery"], 7.6, 4_000, &["Sigrid Ahl"], &[], &[], &["nordic-noir"], "Bodies marked with frost appear in a northern mining town during polar night")),
    ("Office Hours", &["United States"], t("tt9200006", S, 2014, &["Comedy"], 8.1, 90_000, &["Bob Linley"], &["Gil Farr"], &[], &["workplace"], "Employees of a paper company waste time in absurd ways")),
    ("Cul-de-sac", &["United States"], t("tt9200007", S, 2018, &["Comedy", "Family"], 7.4, 30_000, &["Bob Linley"], &["Gil Farr"], &["family"], &[], "Three families on one dead end street compete over everything")),
    ("Night Shift Diner", &["United States"], t("tt9200008", S, 2021, &["Comedy"], 7.0, 12_000, &["June Arno"], &[], &[], &["workplace"], "The night crew of a roadside diner deals with strange customers")),
    ("Dragonfall Chronicles", &["New Zealand"], t("tt9200009", S, 2017, &["Fantasy", "Drama", "Adventure"], 8.4, 150_000, &["Orrin Hale"], &["Wren Talbot"], &[], &["dragons"], "Noble houses fight over a kingdom as dragons return")),
    ("The Glass Kingdom", &["Ireland"], t("tt9200010", S, 2021, &["Fantasy", "Drama"], 7.5, 30_000, &["Fia Moren"], &[], &["monarchy"], &[], "A young queen rules a kingdom of glass where every lie cracks a wall")),
    ("Deep Orbit", &["United States"], t("tt9200011", S, 2020, &["Sci-Fi", "Drama"], 7.8, 25_000, &["Ava Lund"], &["Mara Quill"], &["space"], &[], "The crew of a generation ship discovers their orbit was never meant to end")),
    ("Signal Nine", &["Canada"], t("tt9200012", S, 2023, &["Sci-Fi", "Mystery"], 7.3, 8_000, &["Rafe Collins"], &[], &[], &["first-contact"], "Nine strangers each receive part of an alien message")),
    ("Bake Off Island", &["United Kingdom"], t("tt9200013", S, 2019, &["Reality-TV"], 6.8, 5_000, &["Mel Tam"], &[], &["cooking"], &[], "Amateur bakers compete on a remote island")),
    ("Island Challenge", &["United Kingdom"], t("tt9200014", S, 2021, &["Reality-TV", "Game-Show"], 6.5, 7_000, &["Mel Tam"], &[], &[], &[], "Contestants survive challenges on an island for a cash prize")),
    ("Cold Trail", &["United States"], t("tt9200015", S, 2020, &["Documentary", "Crime"], 7.9, 6_000, &["Ray Dunn"], &[], &[], &["true-crime"], "Each episode reopens an unsolved murder case")),
    ("Vampire Coast", &["Romania"], t("tt9200016", S, 2020, &["Horror", "Drama"], 7.2, 9_000, &["Edda Krane"], &["Lio Varn"], &["vampire"], &["gothic"], "A coastal town hides a family of vampires behind its tourism")),
    ("Precinct Nine: Origins", &["United States"], t("tt9200017", S, 2023, &["Crime", "Drama"], 7.0, 20_000, &["Hana Bell"], &[], &["police"], &[], "The founding detectives of the precinct in the corrupt eighties")),
    ("Seoul Files", &["South Korea"], t("tt9200018", S, 2022, &["Crime", "Thriller"], 7.8, 6_000, &["Park Ji-ho"], &["Kim Seo-yun"], &[], &["serial-killer"], "A profiler and a rookie hunt serial killers across Seoul")),
    ("City General", &["United States"], t("tt9200019", S, 2015, &["Drama"], 7.0, 50_000, &["Liv Pratt"], &[], &[], &["medical"], "Young surgeons at a city hospital juggle love and emergencies")),
    ("Hospital Nights", &["United States"], t("tt9200020", S, 2020, &["Drama", "Romance"], 6.9, 20_000, &["Liv Pratt"], &[], &[], &["medical"], "The night staff of a hospital fall in and out of love")),
    ("Kingdom of Ash", &["United Kingdom"], t("tt9200021", S, 2019, &["Action", "Drama", "History"], 8.0, 200_000, &["Gerd Vos"], &[], &["medieval"], &[], "Warlords battle for a medieval kingdom")),
];

const FILLER_ADJ: &[&str] = &[
    "Amber", "Bitter", "Crooked", "Distant", "Empty", "Faded", "Golden", "Hidden", "Idle", "Jagged",
];
const FILLER_NOUN: &[&str] = &["Road", "Harbor", "Garden", "Letter", "Window", "Summer"];
const FILLER_GENRES: &[&[&str]] = &[
    &["Drama"],
    &["Comedy"],
    &["Thriller", "Drama"],
    &["Action"],
    &["Comedy", "Drama"],
    &["Romance"],
    &["Crime", "Drama"],
];
const FILLER_DIRS: &[&str] = &[
    "Ann Vale",
    "Bo Krell",
    "Cid Ruiz",
    "Dot Mayer",
    "Eli Strand",
    "Fay Ngo",
    "Gus Pike",
    "Hal Ito",
    "Ivy Rhee",
    "Jan Duro",
    "Kai Mott",
    "Lia Benn",
    "Moe Sark",
];
const FILLER_CAST: &[&str] = &[
    "Ada Rook",
    "Ben Sallow",
    "Cora Vint",
    "Dale Hume",
    "Edie Fane",
    "Finn Lowe",
    "Gwen Tarn",
    "Hugo Pryce",
    "Isla Crane",
    "Joel Marr",
    "Kara Wynn",
    "Luca Penn",
    "Mira Stone",
    "Nils Ober",
    "Opal Reed",
    "Paul Hart",
    "Quinn Lake",
];
/// Number of generated filler movies (`tt93000NN`).
pub const FILLERS: usize = 60;

/// The whole frozen catalog, deterministic order.
pub fn catalog() -> Vec<Title> {
    let mut out: Vec<Title> = HANDMADE
        .iter()
        .map(|(title, countries, (id, d))| Title {
            id,
            kind: d.kind,
            title: (*title).to_owned(),
            year: d.year,
            genres: d.genres,
            rating: d.rating,
            votes: d.votes,
            makers: d.makers,
            cast: d.cast,
            countries,
            concepts: d.concepts,
            niche: d.niche,
            plot: d.plot,
        })
        .collect();
    for i in 0..FILLERS {
        let id: &'static str = Box::leak(format!("tt93{i:05}").into_boxed_str());
        let cast: &'static [&'static str] = Box::leak(
            vec![
                FILLER_CAST[i % FILLER_CAST.len()],
                FILLER_CAST[(i * 7 + 3) % FILLER_CAST.len()],
            ]
            .into_boxed_slice(),
        );
        #[allow(clippy::cast_possible_truncation)]
        out.push(Title {
            id,
            kind: M,
            title: format!(
                "{} {}",
                FILLER_ADJ[i % FILLER_ADJ.len()],
                FILLER_NOUN[i / FILLER_ADJ.len()]
            ),
            year: 1995 + (i as u16 * 7) % 31,
            genres: FILLER_GENRES[i % FILLER_GENRES.len()],
            rating: 5.8 + ((i * 11) % 21) as f32 * 0.1,
            votes: 2_000 + (i as u32 * 7_919) % 60_000,
            makers: std::slice::from_ref(&FILLER_DIRS[i % FILLER_DIRS.len()]),
            cast,
            countries: &["United States"],
            concepts: &[],
            niche: &[],
            plot: "Ordinary people face a turning point in their lives over one long year",
        });
    }
    out
}

/// A filler id, for long-library histories.
pub fn filler(i: usize) -> &'static str {
    Box::leak(format!("tt93{i:05}").into_boxed_str())
}

/// Evaluation split, fixed before any tuning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    Dev,
    /// Locked: never look at these while tuning; run once at E1.
    Test,
}

/// One replayed user.
pub struct Case {
    pub name: &'static str,
    pub split: Split,
    pub kind: ContentKind,
    pub history: Vec<HistoryEntry>,
    /// (id, grade): 2 = watched next (held out), 1 = plausible good pick.
    pub judged: Vec<(&'static str, u8)>,
    /// Pick activity (id, impression days, open days).
    pub activity: Vec<(String, u32, u32)>,
}

fn entry(id: &str, kind: ContentKind, s: Signals) -> HistoryEntry {
    let title = catalog()
        .into_iter()
        .find(|t| t.id == id)
        .map_or_else(|| id.to_owned(), |t| t.title);
    HistoryEntry {
        imdb_id: id.to_owned(),
        kind,
        title,
        signals: s,
    }
}

fn kind_of(id: &str) -> ContentKind {
    if id.starts_with("tt92") { S } else { M }
}

/// Marked watched `days` ago.
pub fn w(id: &str, days: i64) -> HistoryEntry {
    entry(
        id,
        kind_of(id),
        Signals {
            watched: true,
            last_activity: NOW - days * DAY,
            ..Signals::default()
        },
    )
}

/// Favorited (not watched) `days` ago.
pub fn f(id: &str, days: i64) -> HistoryEntry {
    entry(
        id,
        kind_of(id),
        Signals {
            favorite: true,
            last_activity: NOW - days * DAY,
            ..Signals::default()
        },
    )
}

/// `n` episodes watched, latest `days` ago (`days < 0` = undated).
pub fn e(id: &str, n: u32, days: i64) -> HistoryEntry {
    entry(
        id,
        kind_of(id),
        Signals {
            episodes_watched: n,
            last_activity: if days < 0 { 0 } else { NOW - days * DAY },
            ..Signals::default()
        },
    )
}

/// Playback progress `frac` reached `days` ago.
pub fn p(id: &str, frac: f32, days: i64) -> HistoryEntry {
    entry(
        id,
        kind_of(id),
        Signals {
            progress: Some(frac),
            last_activity: NOW - days * DAY,
            ..Signals::default()
        },
    )
}

/// Every replayed user. Judgments were written before any scoring was run.
pub fn cases() -> Vec<Case> {
    use Split::{Dev, Test};
    let c = |name, split, kind, history, judged: &[(&'static str, u8)]| Case {
        name,
        split,
        kind,
        history,
        judged: judged.to_vec(),
        activity: Vec::new(),
    };
    let mut long_import: Vec<HistoryEntry> =
        (0..45).map(|i| w(filler(i), 200 + i as i64)).collect();
    long_import.extend([w("tt9100401", 700), w("tt9100403", 720)]);
    vec![
        // ---- development ----
        c(
            "space-fan",
            Dev,
            M,
            vec![
                w("tt9100001", 10),
                w("tt9100002", 30),
                w("tt9100007", 60),
                f("tt9100003", 5),
            ],
            &[
                ("tt9100005", 2),
                ("tt9100004", 2),
                ("tt9100006", 1),
                ("tt9100901", 0),
                ("tt9100903", 0),
                ("tt9100701", 0),
            ],
        ),
        c(
            "heist-fan",
            Dev,
            M,
            vec![
                w("tt9100101", 12),
                w("tt9100102", 40),
                p("tt9100103", 0.6, 3),
            ],
            &[
                ("tt9100104", 2),
                ("tt9100105", 2),
                ("tt9100106", 1),
                ("tt9100902", 0),
                ("tt9100703", 0),
            ],
        ),
        c(
            "vampire-fan",
            Dev,
            M,
            vec![w("tt9100201", 20), w("tt9100202", 8), f("tt9100204", 2)],
            &[("tt9100205", 2), ("tt9100203", 1), ("tt9100206", 0)],
        ),
        c(
            "romcom-fan",
            Dev,
            M,
            vec![w("tt9100301", 15), w("tt9100302", 25), w("tt9100303", 5)],
            &[("tt9100305", 2), ("tt9100304", 2), ("tt9100903", 1)],
        ),
        c(
            "war-history",
            Dev,
            M,
            vec![w("tt9100401", 30), w("tt9100403", 50), w("tt9100404", 9)],
            &[("tt9100402", 2), ("tt9100405", 1), ("tt9100704", 0)],
        ),
        c(
            "family-animation",
            Dev,
            M,
            vec![w("tt9100501", 4), w("tt9100502", 11), w("tt9100503", 30)],
            &[("tt9100504", 2), ("tt9101003", 1)],
        ),
        c(
            "crime-series-binge",
            Dev,
            S,
            vec![e("tt9200001", 40, 3), e("tt9200002", 20, 20)],
            &[
                ("tt9200003", 2),
                ("tt9200017", 2),
                ("tt9200004", 1),
                ("tt9200018", 1),
            ],
        ),
        c(
            "nordic-noir",
            Dev,
            S,
            vec![e("tt9200004", 10, 6), f("tt9200001", 100)],
            &[("tt9200005", 2), ("tt9200018", 1)],
        ),
        c(
            "sitcom",
            Dev,
            S,
            vec![e("tt9200006", 50, 2), e("tt9200007", 10, 40)],
            &[("tt9200008", 2)],
        ),
        c(
            "fantasy-series",
            Dev,
            S,
            vec![e("tt9200009", 30, 7), w("tt9101001", 90)],
            &[("tt9200010", 2)],
        ),
        c(
            "mixed-space-romance",
            Dev,
            M,
            vec![
                w("tt9100001", 20),
                w("tt9100002", 35),
                w("tt9100301", 3),
                w("tt9100302", 9),
            ],
            &[
                ("tt9100005", 2),
                ("tt9100305", 2),
                ("tt9100003", 1),
                ("tt9100304", 1),
                ("tt9100701", 0),
            ],
        ),
        c(
            "niche-amid-blockbusters",
            Dev,
            M,
            vec![
                w("tt9100701", 2),
                w("tt9100702", 4),
                w("tt9100703", 6),
                w("tt9100705", 8),
                w("tt9100801", 150),
                w("tt9100803", 200),
            ],
            &[("tt9100802", 2), ("tt9100804", 2), ("tt9100704", 1)],
        ),
        c(
            "brand-new",
            Dev,
            M,
            vec![w("tt9100001", 1)],
            &[
                ("tt9100002", 2),
                ("tt9100005", 1),
                ("tt9100007", 1),
                ("tt9100901", 0),
                ("tt9100903", 0),
            ],
        ),
        c(
            "favorites-only",
            Dev,
            M,
            vec![f("tt9100201", 3), f("tt9100204", 10)],
            &[("tt9100202", 2), ("tt9100205", 2)],
        ),
        c(
            "abandoned-blockbusters",
            Dev,
            M,
            vec![
                p("tt9100701", 0.04, 40),
                p("tt9100702", 0.05, 60),
                w("tt9100101", 10),
                w("tt9100102", 20),
            ],
            &[("tt9100103", 2), ("tt9100105", 1)],
        ),
        c(
            "series-to-movies",
            Dev,
            M,
            vec![e("tt9200011", 12, 5), e("tt9200012", 8, 15)],
            &[("tt9100002", 2), ("tt9100005", 2), ("tt9100001", 1)],
        ),
        // ---- locked test (run once at E1) ----
        c(
            "t-time-travel",
            Test,
            M,
            vec![w("tt9100007", 6), w("tt9100004", 14), w("tt9100001", 50)],
            &[("tt9100002", 2), ("tt9100005", 1)],
        ),
        c(
            "t-heist-korean",
            Test,
            M,
            vec![
                w("tt9100101", 8),
                w("tt9100801", 18),
                w("tt9100803", 30),
                w("tt9100105", 60),
            ],
            &[("tt9100102", 2), ("tt9100802", 1)],
        ),
        c(
            "t-long-import",
            Test,
            M,
            long_import,
            &[("tt9100404", 2), ("tt9100402", 1)],
        ),
        c(
            "t-horror-cross",
            Test,
            M,
            vec![e("tt9200016", 8, 4), w("tt9100201", 30)],
            &[("tt9100202", 2), ("tt9100205", 1)],
        ),
        c(
            "t-comedy-shows",
            Test,
            S,
            vec![e("tt9200008", 6, 3), e("tt9200007", 12, 25)],
            &[("tt9200006", 2)],
        ),
        c(
            "t-sparse-undated",
            Test,
            S,
            vec![e("tt9200001", 2, -1)],
            &[("tt9200002", 2), ("tt9200017", 1)],
        ),
        c(
            "t-romance-war",
            Test,
            M,
            vec![
                w("tt9100301", 10),
                w("tt9100303", 22),
                w("tt9100401", 5),
                w("tt9100403", 40),
            ],
            &[("tt9100302", 2), ("tt9100402", 2)],
        ),
        c(
            "t-fantasy",
            Test,
            M,
            vec![
                w("tt9101001", 9),
                w("tt9101003", 30),
                e("tt9200009", 20, 60),
            ],
            &[("tt9101002", 2)],
        ),
    ]
}
