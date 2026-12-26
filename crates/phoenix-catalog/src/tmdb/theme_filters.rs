//! The Theme filter of Movies and Series (ADR 0077): subjects to browse by, each
//! with the TMDB keywords that stand for it. A theme shows on a page only where
//! it has enough titles.

use crate::concepts::CONCEPTS;
use phoenix_tmdb::Kind;

/// A subject to browse by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    /// [`crate::ListQuery::theme`] key. Themes without a caption
    /// ([`crate::has_caption`]) are for whoever searches for them, never for the
    /// app to bring up.
    pub key: String,
    /// There are movies about it.
    pub movies: bool,
    /// There are series about it.
    pub shows: bool,
    /// Lowercase English words that mean it ("bank robbery"), to search by.
    pub words: Vec<String>,
}

/// Where a theme has titles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum On {
    Both,
    Movies,
    Shows,
}
use On::{Both, Movies, Shows};

/// Where it has titles, theme key, TMDB keyword ids, and the words that also
/// mean it (none: those of the curated subject with this key; after a `+`: more
/// than those).
type Entry = (On, &'static str, &'static [u64], &'static str);

/// Checked on live TMDB, 2026-12-26: what the first titles are, and that a page
/// has at least seven with 100+ votes (then there are some twenty in all).
/// Without the Wild West and music, which are genres already, without cities and
/// countries, and without keywords that are mostly a detail ("train", "hotel").
const ENTRIES: &[Entry] = &[
    (
        Both,
        "addiction",
        &[6782, 7464],
        "drug addiction, addict, alcoholic, alcoholism, substance abuse, rehab, junkie, overdose",
    ),
    (
        Both,
        "adult-animation",
        &[161_919],
        "cartoons for adults, animated for adults",
    ),
    (
        Both,
        "afterlife",
        &[6155, 4116, 190_287, 10448, 199_686],
        "afterlife, life after death, heaven, purgatory, near death experience",
    ),
    (Both, "alien-invasion", &[14909], ""),
    (
        Both,
        "aliens",
        &[9951, 4862, 9739, 160_515, 163_252, 9738],
        "",
    ),
    (
        Both,
        "alternate-history",
        &[12026],
        "alternative history, what if",
    ),
    (
        Both,
        "american-football",
        &[579, 313_356, 11671],
        "nfl, quarterback, super bowl, football team",
    ),
    (
        Both,
        "ancient-world",
        &[5049, 1405, 157_894, 162_861, 14704, 317_728],
        "",
    ),
    (
        Both,
        "angel",
        &[290, 184_559, 12131, 328_140],
        "guardian angel, fallen angel, archangel",
    ),
    (
        Movies,
        "animal-attack",
        &[5160, 321_335, 223_059, 288_870, 209_092, 158_175, 3185],
        "killer animals, crocodile, bear attack, snake, natural horror",
    ),
    (
        Both,
        "animals",
        &[18165, 9902, 267_848, 11477],
        "talking animals, wildlife, pets, zoo",
    ),
    (
        Both,
        "anthology",
        &[9706],
        "anthology, short stories, anthologies",
    ),
    (
        Both,
        "anti-hero",
        &[2095],
        "anti hero, antihero, antiheroes, bad guy as the hero",
    ),
    (
        Both,
        "aristocracy",
        &[15060, 195_013, 208_570, 155_697, 165_282],
        "",
    ),
    (
        Movies,
        "artist",
        &[2679, 437, 173_245, 5918],
        "painter, painting, sculptor, art world",
    ),
    (Both, "autism", &[1646], "autistic, asperger s syndrome"),
    (
        Both,
        "aviation",
        &[3203, 2533, 249_530, 12617, 10184, 3779],
        "pilot, airplane, plane crash, air force, fighter jet, hijacking",
    ),
    (Both, "babysitter", &[2604, 2341], "nanny, au pair"),
    (
        Movies,
        "baseball",
        &[1480, 159_201, 260_639],
        "major league",
    ),
    (
        Both,
        "based-on-book",
        &[818, 246_466, 15101, 156_866],
        "book adaptation, novel, literary adaptation, bestseller",
    ),
    (
        Both,
        "based-on-comic",
        &[9717, 18712, 288_474, 13141],
        "comic book, graphic novel, manga, webtoon",
    ),
    (
        Both,
        "based-on-game",
        &[41645],
        "video game adaptation, game adaptation",
    ),
    (
        Both,
        "basketball",
        &[6496, 370_659, 176_746],
        "nba, slam dunk",
    ),
    (
        Both,
        "biography",
        &[5565, 360_939],
        "biography, biopic, biographical, life story",
    ),
    (Both, "body-horror", &[283_085], "mutilation"),
    (Both, "body-swap", &[33721], ""),
    (Both, "bodyguard", &[3088], "personal protection"),
    (Both, "bounty-hunter", &[801, 302_294], "bounty"),
    (Both, "boxing", &[209_476, 2792, 331_674, 11431, 5970], ""),
    (
        Both,
        "buddy-cop",
        &[167_316],
        "cop duo, mismatched partners, police partners",
    ),
    (
        Both,
        "business",
        &[10631, 5636, 177_493, 12094, 246_911],
        "wall street, stock market, stockbroker, finance, ceo, entrepreneur, tycoon, corporate",
    ),
    (Both, "cannibal", &[14895, 278_235], ""),
    (Both, "cat", &[977], "kitten"),
    (Movies, "chess", &[316], "chess player"),
    (Both, "chosen-one", &[530, 4238], "prophecy"),
    (Both, "christmas", &[207_317, 1991], ""),
    (
        Both,
        "circus",
        &[291, 207_545, 3473, 3199, 176_691, 191_327],
        "",
    ),
    (Both, "civil-war", &[179_585, 393], ""),
    (
        Both,
        "cloning",
        &[402, 11628, 163_561],
        "clone, genetic engineering",
    ),
    (Both, "cold-case", &[210_662], ""),
    (Both, "cold-war", &[2106, 292], ""),
    (Both, "college", &[3616, 13160, 207_844, 8039], ""),
    (Both, "coming-of-age", &[10683], "+childhood"),
    (Both, "con-artist", &[3202, 10453, 11454, 159_607], ""),
    (Both, "cooking", &[1918, 18293], "+restaurant"),
    (
        Both,
        "courtroom",
        &[33519, 11038, 3012, 222_517, 207_240],
        "+lawyer, attorney",
    ),
    (
        Both,
        "creature",
        &[1299, 158_126, 33696],
        "creature, creature feature, sea monster, bigfoot, beast",
    ),
    (Both, "cult", &[6158], "sect"),
    (Both, "curse", &[10541, 190_821, 234_753, 304_115], "cursed"),
    (Both, "cyberpunk", &[12190, 2157, 12361, 303_918], ""),
    (Both, "dance", &[1691, 246, 733, 10551, 10104], ""),
    (
        Both,
        "dark-comedy",
        &[10123, 4553],
        "black comedy, dark humor, black humor",
    ),
    (Both, "dark-fantasy", &[177_895], "grim fantasy"),
    (Both, "deadly-game", &[295_702, 220_572], ""),
    (
        Both,
        "detective",
        &[703, 1752, 11168, 155_790, 15167],
        "private investigator, private eye, sleuth, inspector, murder investigation",
    ),
    (Both, "dinosaur", &[12616, 1720], ""),
    (
        Both,
        "disaster",
        &[10617, 189_411, 5096, 3521, 3347, 2215, 2213, 6941],
        "",
    ),
    (Both, "divorce", &[15160], "separation, custody"),
    (Both, "dog", &[15162, 11478], "puppy, talking dog"),
    (Both, "dragon", &[12554], "dragon rider, dragon slayer"),
    (Both, "dreams", &[1566], ""),
    (
        Both,
        "drugs",
        &[2231, 2149, 2150, 18026, 10175, 2671, 3391, 11733, 14658],
        "+drugs",
    ),
    (
        Both,
        "dysfunctional-family",
        &[10041, 155_294, 156_195],
        "family conflict, family feud, family secrets, family drama",
    ),
    (Both, "dystopia", &[4565, 178_712], ""),
    (Both, "enemies-to-lovers", &[282_986], "hate to love"),
    (Both, "epic-fantasy", &[211_227, 234_213, 170_362, 603], ""),
    (
        Movies,
        "evil-doll",
        &[9707, 10603, 180_691, 249_694, 240_764],
        "evil doll, creepy doll, haunted doll, puppet",
    ),
    (
        Both,
        "expedition",
        &[6956, 1963, 1454, 11088, 157_155, 197_052],
        "",
    ),
    (
        Both,
        "experiment",
        &[10125, 386_317, 1706, 240_435],
        "mad scientist, human experimentation, secret laboratory, scientist",
    ),
    (Both, "fairy-tale", &[3205, 179_411], ""),
    (
        Both,
        "fake-relationship",
        &[391_558, 303_913, 227_964, 215_200, 297_722],
        "fake dating, fake marriage, contract marriage, pretend relationship",
    ),
    (Both, "fashion", &[15479, 7024, 236_197, 275_133], ""),
    (
        Both,
        "fbi",
        &[1812, 272_551],
        "federal agent, special agent",
    ),
    (
        Both,
        "female-lead",
        &[11322, 2660],
        "female lead, strong female lead, strong woman, heroine, female protagonist",
    ),
    (
        Both,
        "filmmaking",
        &[33490, 886, 12396, 235_736, 263_398],
        "+movie making",
    ),
    (
        Both,
        "firefighter",
        &[192_094, 272_692, 262_227],
        "fireman, fire department, first responder",
    ),
    (Both, "first-love", &[157_303], "young love, teenage love"),
    (Movies, "folk-horror", &[209_568], "pagan, pagan ritual"),
    (
        Both,
        "forbidden-love",
        &[3691],
        "star crossed lovers, impossible love",
    ),
    (Both, "forensics", &[11727, 6780, 156_179, 160_313], ""),
    (Both, "found-footage", &[163_053], ""),
    (
        Both,
        "friendship",
        &[6054, 12392, 3230, 5248, 155_939],
        "best friends, group of friends",
    ),
    (
        Both,
        "fugitive",
        &[10562, 10718, 226_499],
        "fugitive, manhunt, escaped convict, wanted",
    ),
    (
        Both,
        "gambling",
        &[395, 383, 585],
        "poker, casino, las vegas, blackjack",
    ),
    (Both, "ghost", &[162_846, 3358, 10224, 156_580, 3350], ""),
    (Both, "giant-robot", &[10046, 10891], "mecha, mech"),
    (Movies, "golf", &[2702], "golfer"),
    (Both, "gothic-horror", &[33505, 15032], "gothic"),
    (
        Both,
        "halloween",
        &[3335, 180_193],
        "trick or treat, pumpkin",
    ),
    (Both, "heist", &[10051, 642, 15363, 6168, 14789, 11728], ""),
    (
        Both,
        "high-school",
        &[6270, 33910, 10266, 8635],
        "high school student, prom, school",
    ),
    (Both, "hip-hop", &[898, 4562, 897], "rap, rapper"),
    (Both, "hitman", &[2708, 177_964, 166_571, 782], ""),
    (
        Movies,
        "holocaust",
        &[1631, 343_939],
        "concentration camp, auschwitz, shoah",
    ),
    (Movies, "home-invasion", &[14903], "intruder, burglars"),
    (
        Both,
        "hospital",
        &[208_788, 3262, 1279, 289_673, 41721, 177_127, 187_675],
        "medical drama, hospital, doctor, surgeon, nurse, emergency room, medicine",
    ),
    (Movies, "ice-hockey", &[6483, 289_584], "hockey, nhl"),
    (Movies, "ice-skating", &[10671, 157_168], "figure skating"),
    (
        Both,
        "immigrant",
        &[2356, 2173, 1900, 972],
        "immigrant, refugee, migrant",
    ),
    (
        Both,
        "immortality",
        &[4978, 232_533],
        "immortal, eternal life",
    ),
    (
        Both,
        "infidelity",
        &[1326, 34094, 596],
        "affair, adultery, cheating, mistress",
    ),
    (
        Both,
        "island",
        &[2041, 155_746],
        "desert island, deserted island, castaway",
    ),
    (Both, "journalism", &[917, 736, 12193, 195_240], ""),
    (
        Both,
        "jungle",
        &[10787, 5968, 180_550],
        "rainforest, amazon",
    ),
    (Both, "kaiju", &[161_791, 11100, 257_384], ""),
    (
        Both,
        "kidnapping",
        &[1930, 235_261, 18233, 1562, 1336],
        "kidnapped, abduction, hostage, ransom",
    ),
    (
        Both,
        "lgbt",
        &[158_718, 258_533, 250_606, 9833, 290_527, 1862],
        "gay, lesbian, queer, transgender, bisexual, coming out, lgbt",
    ),
    (Both, "love-triangle", &[128], "torn between two lovers"),
    (Both, "magic", &[2343, 177_912, 10821, 5147], ""),
    (Movies, "magician", &[236_458, 210_730, 2594], ""),
    (
        Both,
        "marriage",
        &[6038, 5809, 156_578],
        "married couple, newlywed, husband and wife",
    ),
    (
        Both,
        "martial-arts",
        &[779, 780, 10278, 184_656, 3436, 14941],
        "",
    ),
    (
        Both,
        "medieval-warfare",
        &[161_257, 10466, 10982, 2868, 326_020],
        "",
    ),
    (Both, "memory", &[1453, 11469], "amnesia, lost memory"),
    (
        Both,
        "mental-illness",
        &[41329, 222, 220_448, 10323, 11857],
        "schizophrenia, bipolar, depression, psychiatric hospital, asylum, mental health",
    ),
    (
        Both,
        "mercenary",
        &[3070],
        "mercenary, soldier of fortune, hired gun",
    ),
    (Movies, "mermaid", &[5938], "siren"),
    (
        Both,
        "mind-bending",
        &[157_171, 186_760, 275_311, 326_438, 174_089],
        "",
    ),
    (Shows, "miniseries", &[11162], "limited series, mini series"),
    (
        Both,
        "missing-person",
        &[156_091, 10941, 156_948, 197_430, 222_665],
        "",
    ),
    (
        Both,
        "mockumentary",
        &[11800],
        "mockumentary, fake documentary",
    ),
    (
        Movies,
        "mountain",
        &[159_212, 160_177, 192_779, 318_854],
        "everest, mountaineering, climber, mount everest, rock climbing",
    ),
    (
        Both,
        "musical",
        &[4344, 165_241, 286_529],
        "broadway, singing",
    ),
    (Both, "mutation", &[1852, 2766, 234_268], "mutation"),
    (
        Both,
        "mythology",
        &[2035, 2036, 179_101, 187_301, 180_548],
        "",
    ),
    (
        Both,
        "nature",
        &[221_355, 324_404],
        "nature documentary, wildlife documentary, planet earth",
    ),
    (Both, "ninja", &[10278], "ninjutsu, shinobi"),
    (Both, "noir", &[207_268, 9807, 178_657], ""),
    (
        Movies,
        "nuclear",
        &[677, 1815, 160_381, 156_767, 9830, 155_652, 10247],
        "nuclear war, atomic bomb, nuclear weapon, radiation",
    ),
    (Both, "occult", &[6158, 156_174, 209_568, 3099, 163_055], ""),
    (Movies, "olympics", &[2070], "olympics, olympic games"),
    (
        Both,
        "organized-crime",
        &[3149, 10291, 10391, 11578, 1794, 15011, 9730, 33421, 190_636],
        "",
    ),
    (Both, "orphan", &[13014, 6783], "orphanage"),
    (
        Both,
        "outbreak",
        &[188_957, 188_973, 17995, 9744, 188_959, 6898],
        "",
    ),
    (
        Both,
        "parallel-worlds",
        &[33465, 9820, 243_230, 336_874, 245_157, 12446],
        "",
    ),
    (Both, "parody", &[9755, 11931], "parody, spoof"),
    (Both, "pirate", &[12988, 185_200], ""),
    (
        Both,
        "police",
        &[268_067, 8015, 6149, 33699, 156_022, 167_377],
        "cop, cops, police procedural, police officer, nypd, lapd",
    ),
    (
        Both,
        "police-corruption",
        &[11734, 11719, 267_608, 11730],
        "",
    ),
    (
        Both,
        "political-conspiracy",
        &[10410, 298_532, 181_635, 162_300, 181_659, 215_664, 11208],
        "",
    ),
    (
        Both,
        "politics",
        &[6078, 6083, 15134],
        "politician, president, election, prime minister, senator, white house",
    ),
    (
        Both,
        "possession",
        &[2626, 161_261, 159_940, 10375],
        "+devil, hell, satan",
    ),
    (Both, "post-apocalyptic", &[4458, 359_337, 12332, 10150], ""),
    (
        Both,
        "prison",
        &[378, 9777, 2501, 207_445],
        "+prison break, jailbreak",
    ),
    (
        Both,
        "psychic",
        &[5086, 9815, 14742, 1475, 10170, 170_620],
        "",
    ),
    (Both, "psychological-thriller", &[12565, 295_907], ""),
    (Both, "racing", &[830, 10039, 14725], ""),
    (
        Both,
        "racism",
        &[12425, 162_701, 4098, 233_016],
        "civil rights, segregation, racial prejudice",
    ),
    (
        Both,
        "religion",
        &[11001, 186, 6150],
        "church, christianity, priest, bible, jesus",
    ),
    (Both, "revenge", &[9748, 232_766, 162_388], ""),
    (
        Both,
        "revolution",
        &[2020, 11196, 8862, 4319, 836],
        "uprising, rebellion, resistance, rebels",
    ),
    (Both, "road-trip", &[7312, 167_043], ""),
    (
        Both,
        "robots-ai",
        &[310, 14544, 803, 679, 1373, 220_903],
        "",
    ),
    (
        Both,
        "rock-band",
        &[18001, 2570, 578, 311_916],
        "rock star, rock music, rock n roll, band",
    ),
    (Both, "romcom", &[9799], "romcom, rom com, romantic comedy"),
    (
        Both,
        "royalty",
        &[3071, 2011, 9920, 7376, 215_634, 13084, 2471, 4833],
        "royalty, royal family, monarchy, king, queen, prince, princess, emperor",
    ),
    (Both, "samurai", &[1462, 155_198, 186_753], ""),
    (
        Both,
        "satire",
        &[8201, 11514, 169_086],
        "social satire, political satire",
    ),
    (
        Both,
        "sea",
        &[2580, 270, 41599, 3799, 3180],
        "ocean, ship, sailor, shipwreck, sailing, boat",
    ),
    (
        Both,
        "secret-society",
        &[2908, 3271, 4008, 5960],
        "secret society, secret organization, illuminati, freemason",
    ),
    (Both, "serial-killer", &[10714, 14676, 17987, 220_455], ""),
    (Movies, "shark", &[15097, 2988], ""),
    (
        Movies,
        "silent-film",
        &[154_802],
        "silent movie, silent era",
    ),
    (Both, "simulated-reality", &[4563, 238_719, 2423], ""),
    (
        Both,
        "single-parent",
        &[14768, 33479, 641],
        "single mother, single father, single mom, single dad",
    ),
    (Shows, "sitcom", &[193_171], "situation comedy"),
    (
        Shows,
        "sketch-comedy",
        &[156_203],
        "sketches, comedy sketches",
    ),
    (Both, "slapstick", &[9253, 386_752], "physical comedy"),
    (Both, "slasher", &[12339, 305_666], "+gore, splatter"),
    (Both, "small-town", &[1415, 301_206], "rural town, village"),
    (
        Both,
        "soccer",
        &[13042, 244_382, 2278],
        "football, world cup, premier league",
    ),
    (
        Both,
        "social-media",
        &[176_834, 357_090, 11615],
        "internet, influencer, online",
    ),
    (
        Both,
        "soldier",
        &[162_365, 15218, 4405, 158_780, 4595],
        "soldier, navy seals, soldier, army, special forces, navy seal, marines",
    ),
    (
        Both,
        "space",
        &[9882, 3801, 161_176, 14626, 252_937, 156_039, 252_634],
        "",
    ),
    (
        Both,
        "space-exploration",
        &[191_132, 4040, 1432, 839, 7422, 209_280],
        "+mars",
    ),
    (
        Both,
        "space-opera",
        &[161_176],
        "space battles, galactic empire",
    ),
    (
        Both,
        "sports",
        &[6075, 6496, 579, 1480, 2070, 8338, 6483, 2702, 1488],
        "",
    ),
    (
        Both,
        "spy",
        &[470, 4289, 5265, 3278, 14555, 332_774, 9846, 3037],
        "",
    ),
    (Both, "stalker", &[6844, 10333], "stalking, obsessed fan"),
    (
        Movies,
        "stand-up",
        &[9716, 276_162],
        "stand up comedian, comedian",
    ),
    (Both, "steampunk", &[10028], "victorian science fiction"),
    (
        Both,
        "stop-motion",
        &[10121, 197_065],
        "claymation, clay animation",
    ),
    (Both, "submarine", &[339, 365_581], "u boat"),
    (
        Both,
        "summer",
        &[14714, 13088, 5767],
        "summer vacation, summer camp, summer holiday",
    ),
    (
        Both,
        "superhero",
        &[9715, 155_030, 163_074, 194_404, 158_456],
        "",
    ),
    (
        Both,
        "supernatural",
        &[6152, 256_183, 9853, 172_808, 11627, 68646],
        "paranormal",
    ),
    (Movies, "surfing", &[5349, 1524], "surfer, big wave"),
    (Both, "surreal", &[9887], "surrealism, bizarre"),
    (
        Both,
        "survival",
        &[10349, 15354, 328_072, 155_746, 9743],
        "",
    ),
    (
        Both,
        "sword-fight",
        &[9725, 157_186, 14577, 1938],
        "swashbuckler, musketeers, fencing, duel",
    ),
    (
        Both,
        "teacher",
        &[10508, 161_266],
        "teaching, professor, inspirational teacher",
    ),
    (
        Both,
        "teen-drama",
        &[193_400, 188_237, 11870],
        "teenage romance, teen movie, teenagers",
    ),
    (Shows, "telenovela", &[199_262], "latin soap opera"),
    (Movies, "tennis", &[1488], "wimbledon, tennis player"),
    (
        Both,
        "terrorism",
        &[13015, 158_774],
        "terrorist, terrorist attack",
    ),
    (Movies, "thanksgiving", &[4543], "thanksgiving dinner"),
    (Movies, "theatre", &[10965, 156_028, 4333, 284_103], ""),
    (Both, "time-loop", &[10854], ""),
    (Both, "time-travel", &[4379, 5455, 208_757], ""),
    (
        Movies,
        "toys",
        &[265_589, 350_918, 187_065],
        "toy comes to life, living toys",
    ),
    (
        Both,
        "trapped",
        &[240_252, 18029, 193_110],
        "escape room, locked room, no way out",
    ),
    (
        Both,
        "treasure-hunt",
        &[6956, 1454, 41586, 10622, 208_278],
        "treasure, archaeologist, lost city, hidden treasure",
    ),
    (Both, "true-crime", &[33722], "real crime, real murder case"),
    (
        Both,
        "true-story",
        &[9672, 328_926],
        "true story, based on a true story, true events, real events, based on real events",
    ),
    (
        Both,
        "twins",
        &[15016, 7375, 1608, 204_353],
        "twin brother, twin sister, identical twins",
    ),
    (Both, "undercover", &[1568, 4654, 11199, 12347], ""),
    (Movies, "valentines-day", &[160_404], "valentine"),
    (Both, "vampire", &[3133, 261_274], ""),
    (Both, "video-game", &[282, 10439], ""),
    (Movies, "vietnam-war", &[2957], ""),
    (Both, "vigilante", &[7002, 266_013, 193_551], ""),
    (Both, "viking", &[5895], ""),
    (
        Movies,
        "wedding",
        &[3582, 2381, 225_984, 177_473],
        "bride, bachelor party, wedding planner, bridesmaid",
    ),
    (Both, "werewolf", &[12564, 228_001], ""),
    (
        Both,
        "whodunit",
        &[12570, 207_046],
        "whodunit, murder mystery, who did it, agatha christie",
    ),
    (Both, "witch", &[616, 40931, 157_667], ""),
    (
        Both,
        "workplace",
        &[210_605],
        "office, office comedy, coworkers",
    ),
    (
        Both,
        "writer",
        &[13028, 10818, 155_251, 5914],
        "novelist, author, poet, writer s block",
    ),
    (
        Movies,
        "ww1",
        &[2504, 230_915],
        "+ww1, wwi, world war 1, world war one, great war",
    ),
    (
        Both,
        "ww2",
        &[1956, 279_911, 9156, 3365, 9904, 161_246],
        "+ww2, wwii, world war 2, world war two",
    ),
    (Both, "zombie", &[12377, 186_565], ""),
];

fn entry(key: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|(_, k, ..)| *k == key)
}

/// Every theme, by key.
pub(crate) fn theme_list() -> Vec<Theme> {
    let words = |key: &str, own: &'static str| {
        let more = own.strip_prefix('+');
        let concept = CONCEPTS.iter().find(|c| c.key == key);
        let concept = concept.filter(|_| own.is_empty() || more.is_some());
        let words = concept.map_or("", |c| c.words).split(',');
        let words = words.chain(more.unwrap_or(own).split(','));
        let words = words.map(|w| w.split_whitespace().collect::<Vec<_>>().join(" "));
        words.filter(|w| !w.is_empty()).collect()
    };
    ENTRIES
        .iter()
        .map(|(on, key, _, own)| Theme {
            key: (*key).to_owned(),
            movies: *on != Shows,
            shows: *on != Movies,
            words: words(key, own),
        })
        .collect()
}

/// The keywords behind a [`crate::ListQuery::theme`] key; `None` for a key with
/// nothing for `kind`.
pub(crate) fn theme_ids(kind: Kind, key: &str) -> Option<&'static [u64]> {
    let (on, _, ids, _) = entry(key.trim())?;
    let other = match kind {
        Kind::Movie => Shows,
        Kind::Tv => Movies,
    };
    (*on != other).then_some(*ids)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_theme_has_words_and_keywords() {
        let mut seen = HashSet::new();
        for theme in theme_list() {
            assert!(!theme.words.is_empty(), "{}", theme.key);
            assert!(seen.insert(theme.key.clone()), "{} twice", theme.key);
            assert!(theme.movies || theme.shows, "{}", theme.key);
            for (kind, has) in [(Kind::Movie, theme.movies), (Kind::Tv, theme.shows)] {
                assert_eq!(theme_ids(kind, &theme.key).is_some(), has, "{}", theme.key);
            }
            let ids = entry(&theme.key).unwrap().2;
            let once: HashSet<_> = ids.iter().collect();
            assert!(!ids.is_empty() && once.len() == ids.len(), "{}", theme.key);
        }
        assert!(seen.len() > 200);
        assert!(seen.contains("supernatural"));
    }

    #[test]
    fn a_theme_is_only_offered_where_it_has_titles() {
        let has = |kind, key| theme_ids(kind, key).is_some();
        assert!(has(Kind::Movie, "time-travel") && has(Kind::Tv, "time-travel"));
        assert!(has(Kind::Movie, "shark") && !has(Kind::Tv, "shark"));
        assert!(!has(Kind::Movie, "sitcom") && has(Kind::Tv, "sitcom"));
        assert!(!has(Kind::Movie, "no-such-theme"));
        let shark = theme_list().into_iter().find(|t| t.key == "shark").unwrap();
        assert!(shark.movies && !shark.shows);
    }

    #[test]
    fn themes_are_found_by_other_words_too() {
        let heist = theme_list().into_iter().find(|t| t.key == "heist").unwrap();
        assert!(heist.words.iter().any(|w| w == "bank robbery"));
        // The table breaks long lines; a word keeps single spaces.
        assert!(heist.words.iter().all(|w| !w.contains("  ")));
        // Its own words stand in for the subject's, which are broader: a dark
        // comedy is another theme.
        let satire = theme_list().into_iter().find(|t| t.key == "satire");
        let satire = satire.unwrap().words;
        assert!(satire.iter().any(|w| w == "social satire"));
        assert!(!satire.iter().any(|w| w == "dark comedy"));
        let prison = theme_list().into_iter().find(|t| t.key == "prison");
        let prison = prison.unwrap().words;
        for word in ["inmate", "prison break"] {
            assert!(prison.iter().any(|w| w == word), "{word}");
        }
    }
}
