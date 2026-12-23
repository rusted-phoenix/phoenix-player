//! The curated subjects: what a film or series can be about, the words that
//! give it away and the Wikidata ids that mean it.
//!
//! Written by hand from general knowledge. A subject belongs to a family of
//! close ones (a heist and a con are both about thieves), and weighs less when
//! it is more often a detail of a story than its point (a dog, the police).

/// One curated subject.
pub(crate) struct Concept {
    /// Stable key ("vampire"), also saved with the viewer's library.
    pub key: &'static str,
    /// Subjects of the same family are close to each other.
    pub family: &'static str,
    /// How much sharing it says, 0.4 to 1.
    pub weight: f32,
    /// Wikidata ids (fine genres for films and series, and subjects). A
    /// subject without any never causes a Wikidata request.
    pub qids: &'static [&'static str],
    /// Lowercase words and phrases, separated by commas and matched as whole
    /// words. One in the singular also stands for its plural.
    pub words: &'static str,
    /// Words that mean the subject only as a whole catalog keyword: in a plot
    /// "a dream" is mostly a wish and "a knight" often Batman.
    pub tags: &'static str,
}

/// The curated subjects. Wikidata ids were checked against live data: each is
/// used as `P136` or `P921` on titles with an IMDb id.
pub(crate) const CONCEPTS: &[Concept] = &[
    Concept {
        key: "heist",
        family: "theft",
        weight: 1.0,
        qids: &["Q496523", "Q806824", "Q53706"],
        words: "heist, robbery, robber, bank robber, bank robbery, jewel thief, art theft, \
            art thief, master thief, thief, thieves, safecracker, burglar, burglary, \
            stolen painting, stolen diamonds, stolen money",
        tags: "",
    },
    Concept {
        key: "con-artist",
        family: "theft",
        weight: 1.0,
        qids: &[],
        words: "con artist, con man, con men, conman, swindler, swindle, grifter, scam, \
            scammer, fraudster, hustler, confidence trick, impostor, imposter, forgery, \
            fraud, counterfeit",
        tags: "",
    },
    Concept {
        key: "serial-killer",
        family: "killer",
        weight: 1.0,
        qids: &["Q484188", "Q2273331"],
        words: "serial killer, serial murderer, killing spree, strangler, ripper, \
            copycat killer, string of murders, series of murders",
        tags: "",
    },
    Concept {
        key: "slasher",
        family: "killer",
        weight: 1.0,
        qids: &["Q853630"],
        words: "slasher, masked killer, masked murderer, knife wielding",
        tags: "",
    },
    Concept {
        key: "psychopath",
        family: "killer",
        weight: 0.8,
        qids: &[],
        words: "psychopath, psychopathic, sociopath, homicidal maniac, maniac, deranged",
        tags: "",
    },
    Concept {
        key: "stalker",
        family: "killer",
        weight: 1.0,
        qids: &[],
        words: "stalker, stalking, stalked, stalks, obsessed fan",
        tags: "",
    },
    Concept {
        key: "home-invasion",
        family: "killer",
        weight: 1.0,
        qids: &[],
        words: "home invasion, intruder",
        tags: "break in",
    },
    Concept {
        key: "detective",
        family: "investigation",
        weight: 0.6,
        qids: &[],
        words: "detective, private investigator, private eye, sleuth, murder investigation, \
            investigator, inspector, whodunit, murder mystery, amateur detective, \
            homicide, solve the case, solve crimes, solving crimes",
        tags: "",
    },
    Concept {
        key: "police",
        family: "investigation",
        weight: 0.4,
        qids: &[],
        words: "police, police officer, cop, policeman, policewoman, lapd, nypd, \
            police department, precinct, buddy cop, sheriff",
        tags: "",
    },
    Concept {
        key: "police-corruption",
        family: "investigation",
        weight: 1.0,
        qids: &[],
        words: "corrupt cop, dirty cop, police corruption, internal affairs, \
            police brutality, corrupt police",
        tags: "",
    },
    Concept {
        key: "forensics",
        family: "investigation",
        weight: 1.0,
        qids: &[],
        words: "forensic, profiler, criminal profiler, medical examiner, crime scene, \
            crime scene investigation, fbi profiler, coroner",
        tags: "",
    },
    Concept {
        key: "fbi",
        family: "investigation",
        weight: 0.7,
        qids: &[],
        words: "fbi, fbi agent, federal agent, us marshal",
        tags: "",
    },
    Concept {
        key: "cold-case",
        family: "investigation",
        weight: 1.0,
        qids: &[],
        words: "cold case, unsolved murder, unsolved crime",
        tags: "",
    },
    Concept {
        key: "missing-person",
        family: "abduction",
        weight: 0.8,
        qids: &[],
        words: "disappearance, goes missing, missing child, missing daughter, missing girl, \
            missing boy, missing person, missing wife, vanishes, \
            mysteriously disappears, went missing",
        tags: "",
    },
    Concept {
        key: "kidnapping",
        family: "abduction",
        weight: 0.7,
        qids: &[],
        words: "kidnapping, kidnapped, kidnap, kidnapper, abducted, abduction, hostage, \
            hostage situation, held captive, captive, captivity, ransom",
        tags: "",
    },
    Concept {
        key: "organized-crime",
        family: "underworld",
        weight: 1.0,
        qids: &["Q7444356", "Q33130924", "Q46952", "Q18550", "Q1458155"],
        words: "mafia, mob boss, mobster, gangster, crime family, crime boss, \
            organized crime, yakuza, crime syndicate, crime lord, gang war, gangland, \
            criminal empire, crime world, the mob, loan shark",
        tags: "mob, underworld, triad",
    },
    Concept {
        key: "gangs",
        family: "underworld",
        weight: 0.7,
        qids: &[],
        words: "street gang, gang violence, gang member, ghetto, turf war, gang leader, \
            gang warfare, rival gangs",
        tags: "gang, hood",
    },
    Concept {
        key: "drugs",
        family: "underworld",
        weight: 1.0,
        qids: &["Q844924", "Q1260006"],
        words: "drug lord, drug dealer, drug cartel, cartel, cocaine, heroin, meth, \
            methamphetamine, narcotics, drug trafficking, drug trade, drug smuggling, \
            drug dealing, drug trafficker, dea",
        tags: "",
    },
    Concept {
        key: "addiction",
        family: "addiction",
        weight: 1.0,
        qids: &[],
        words: "drug addiction, addiction, addict, drug addict, alcoholic, alcoholism, \
            substance abuse, rehab, junkie, drug use, drug abuse, drugs, \
            recovering addict, overdose",
        tags: "",
    },
    Concept {
        key: "prison",
        family: "confinement",
        weight: 1.0,
        qids: &["Q586250", "Q40357", "Q598041"],
        words: "prison, prisoner, inmate, penitentiary, prison escape, jail, death row, \
            convict, ex convict, incarcerated, prison life",
        tags: "",
    },
    Concept {
        key: "hitman",
        family: "assassin",
        weight: 1.0,
        qids: &[],
        words: "hitman, hit man, assassin, contract killer, hired killer, assassination, \
            assassinate, professional killer, hired assassin",
        tags: "",
    },
    Concept {
        key: "revenge",
        family: "revenge",
        weight: 0.6,
        qids: &[],
        words: "revenge, vengeance, avenge, avenging, vendetta, retribution",
        tags: "",
    },
    Concept {
        key: "vigilante",
        family: "revenge",
        weight: 1.0,
        qids: &[],
        words: "vigilante, vigilantism, vigilante justice, takes the law into",
        tags: "",
    },
    Concept {
        key: "courtroom",
        family: "law",
        weight: 1.0,
        qids: &[],
        words: "courtroom, murder trial, jury, defense attorney, defence lawyer, \
            jury trial, wrongful conviction, wrongly convicted, miscarriage of justice, \
            legal drama, court case, lawsuit, death penalty, on trial, stands trial",
        tags: "trial, prosecutor",
    },
    Concept {
        key: "lawyer",
        family: "law",
        weight: 0.8,
        qids: &[],
        words: "lawyer, attorney, law firm, legal thriller, law student",
        tags: "",
    },
    Concept {
        key: "undercover",
        family: "espionage",
        weight: 1.0,
        qids: &[],
        words: "undercover, infiltrate, double agent, deep cover, infiltration, \
            undercover cop, undercover agent",
        tags: "",
    },
    Concept {
        key: "spy",
        family: "espionage",
        weight: 1.0,
        qids: &["Q2297927", "Q165950"],
        words: "spy, espionage, secret agent, cia, mi6, kgb, intelligence agency, \
            intelligence officer, secret service, cia agent, covert operation, \
            sleeper agent, mossad, secret mission",
        tags: "mole",
    },
    Concept {
        key: "terrorism",
        family: "threat",
        weight: 1.0,
        qids: &[],
        words: "terrorist, terrorism, hijacking, hijacked, terrorist attack, \
            suicide bomber, bomb threat, bombing, terrorist plot",
        tags: "",
    },
    Concept {
        key: "cold-war",
        family: "cold-war",
        weight: 1.0,
        qids: &[],
        words: "cold war, soviet union, iron curtain, berlin wall, east germany, communism, \
            communist, stasi, soviet",
        tags: "",
    },
    Concept {
        key: "political-conspiracy",
        family: "politics",
        weight: 1.0,
        qids: &[],
        words: "political conspiracy, government conspiracy, conspiracy, cover up, \
            political scandal, presidential assassination, political corruption, \
            whistleblower, conspiracy theory, corruption, government cover up",
        tags: "",
    },
    Concept {
        key: "politics",
        family: "politics",
        weight: 0.7,
        qids: &[],
        words: "politician, president, presidential, senator, election, white house, \
            political campaign, prime minister, congressman, politics, political, \
            u s president, parliament, mayor",
        tags: "",
    },
    Concept {
        key: "revolution",
        family: "politics",
        weight: 0.9,
        qids: &[],
        words: "revolution, uprising, rebellion, guerrilla, dictator, dictatorship, coup, \
            freedom fighter, revolutionary, resistance, rebels",
        tags: "",
    },
    Concept {
        key: "journalism",
        family: "media",
        weight: 1.0,
        qids: &[],
        words: "journalist, reporter, newspaper, journalism, news anchor, \
            investigative journalism, news reporter, television news, magazine, \
            tabloid, war correspondent",
        tags: "",
    },
    Concept {
        key: "ww2",
        family: "war",
        weight: 1.0,
        qids: &[],
        words: "world war ii, second world war, nazi, nazis, nazi germany, hitler, \
            adolf hitler, gestapo, d day, pearl harbor, french resistance, \
            german occupation, third reich, pacific theater",
        tags: "",
    },
    Concept {
        key: "holocaust",
        family: "war",
        weight: 1.0,
        qids: &[],
        words: "holocaust, concentration camp, auschwitz, warsaw ghetto, genocide, \
            holocaust shoah, ss officer",
        tags: "",
    },
    Concept {
        key: "ww1",
        family: "war",
        weight: 1.0,
        qids: &[],
        words: "world war i, first world war, trench warfare, trenches",
        tags: "",
    },
    Concept {
        key: "vietnam-war",
        family: "war",
        weight: 1.0,
        qids: &[],
        words: "vietnam war, vietnam, vietnam veteran",
        tags: "",
    },
    Concept {
        key: "soldier",
        family: "war",
        weight: 0.7,
        qids: &[],
        words: "soldier, battlefield, sniper, us marine, us army, special forces, \
            navy seal, iraq war, afghanistan, gulf war, army, military, war veteran, \
            troops, regiment, anti war, mercenary, commando, suicide mission, \
            prisoner of war",
        tags: "marine, combat, veteran, platoon",
    },
    Concept {
        key: "civil-war",
        family: "war",
        weight: 1.0,
        qids: &[],
        words: "civil war, confederate, american civil war, union army",
        tags: "",
    },
    Concept {
        key: "samurai",
        family: "martial",
        weight: 1.0,
        qids: &[],
        words: "samurai, ronin, feudal japan, shogun, katana, edo period, jidaigeki, \
            swordsman, wuxia",
        tags: "",
    },
    Concept {
        key: "martial-arts",
        family: "martial",
        weight: 1.0,
        qids: &["Q1033891", "Q3072042", "Q11417"],
        words: "kung fu, martial arts, martial artist, karate, ninja, dojo, taekwondo, \
            shaolin, judo, hand to hand combat",
        tags: "",
    },
    Concept {
        key: "medieval-warfare",
        family: "old-world",
        weight: 1.0,
        qids: &[],
        words: "medieval, middle ages, crusader, king arthur, medieval battle, \
            warring kingdoms, arthurian, camelot, medieval war, medieval siege, \
            knights in battle, medieval knight, the crusades",
        tags: "knight, crusade",
    },
    Concept {
        key: "ancient-world",
        family: "old-world",
        weight: 1.0,
        qids: &[],
        words: "ancient rome, roman empire, gladiator, ancient greece, ancient egypt, \
            pharaoh, sparta, spartan, centurion, julius caesar, cleopatra, \
            ancient world, sword and sandal",
        tags: "roman",
    },
    Concept {
        key: "mythology",
        family: "old-world",
        weight: 1.0,
        qids: &[],
        words: "mythology, greek mythology, greek gods, trojan war, norse mythology, \
            odysseus, gods, zeus, hercules, norse, demigod, olympus",
        tags: "",
    },
    Concept {
        key: "viking",
        family: "old-world",
        weight: 1.0,
        qids: &[],
        words: "viking",
        tags: "",
    },
    Concept {
        key: "royalty",
        family: "court",
        weight: 0.9,
        qids: &[],
        words: "royal family, monarchy, monarch, princess, royal court, royalty, \
            british royal family, coronation, empress, emperor, throne, prince, \
            crown prince, heir to the throne, kingdom, queen elizabeth, queen victoria, \
            king and queen, the queen",
        tags: "queen",
    },
    Concept {
        key: "aristocracy",
        family: "court",
        weight: 1.0,
        qids: &[],
        words: "aristocrat, aristocracy, nobleman, noblewoman, victorian, \
            victorian england, regency, regency era, manor, period drama, \
            costume drama, high society, 19th century, 18th century, countess, \
            governess, housekeeper, maid",
        tags: "butler, duke, estate, servant",
    },
    Concept {
        key: "frontier",
        family: "frontier",
        weight: 1.0,
        qids: &[],
        words: "cowboy, gunslinger, outlaw, wild west, old west, gunfighter, bounty hunter, \
            stagecoach, gunfight, cattle, ranch, rancher, saloon, native american, \
            apache",
        tags: "frontier",
    },
    Concept {
        key: "racism",
        family: "injustice",
        weight: 1.0,
        qids: &[],
        words: "slavery, slave, racism, racial segregation, civil rights, apartheid, \
            racial tension, racial prejudice, plantation, racist, race relations, \
            ku klux klan",
        tags: "",
    },
    Concept {
        key: "alien-invasion",
        family: "alien",
        weight: 1.0,
        qids: &[],
        words: "alien invasion, alien invaders, invading aliens, invasion of earth, \
            earth is invaded",
        tags: "invasion",
    },
    Concept {
        key: "aliens",
        family: "alien",
        weight: 1.0,
        qids: &["Q2447078", "Q181508", "Q1307329"],
        words: "alien, extraterrestrial, first contact, ufo, alien life form, alien race, \
            alien contact",
        tags: "",
    },
    Concept {
        key: "space",
        family: "space",
        weight: 1.0,
        qids: &[
            "Q468478",
            "Q4235011",
            "Q66914288",
            "Q4169",
            "Q180046",
            "Q834826",
            "Q11631",
        ],
        words: "astronaut, spaceship, spacecraft, space station, outer space, starship, \
            interstellar, galactic, space opera, galaxy, space travel, space war, \
            distant galaxy, another planet, alien planet, in space, into space, \
            planets",
        tags: "space, planet, rocket",
    },
    Concept {
        key: "space-exploration",
        family: "space",
        weight: 1.0,
        qids: &[],
        words: "space exploration, explore space, space mission, interstellar travel, \
            deep space, distant planet, habitable planet, habitable world, wormhole, \
            solar system, space colony, moon landing, nasa, planet mars, to mars, \
            on mars",
        tags: "mars",
    },
    Concept {
        key: "time-dilation",
        family: "space",
        weight: 1.0,
        qids: &[],
        words: "time dilation, relativity, black hole, space time, spacetime",
        tags: "",
    },
    Concept {
        key: "time-travel",
        family: "time",
        weight: 1.0,
        qids: &["Q104765957", "Q182154", "Q186610"],
        words: "time travel, time traveler, time traveller, time machine, back in time, \
            travels through time, from the future, changing the past, time paradox",
        tags: "",
    },
    Concept {
        key: "time-loop",
        family: "time",
        weight: 1.0,
        qids: &[],
        words: "time loop, stuck in a loop, repeating day, same day over and over, \
            reliving the same day, relive the same day, day over and over",
        tags: "",
    },
    Concept {
        key: "parallel-worlds",
        family: "reality",
        weight: 1.0,
        qids: &["Q2051667", "Q12221140", "Q3327819"],
        words: "parallel universe, alternate universe, alternate reality, parallel world, \
            multiverse, alternate history, alternate dimension, another dimension",
        tags: "",
    },
    Concept {
        key: "simulated-reality",
        family: "reality",
        weight: 1.0,
        qids: &[],
        words: "artificial reality, simulated reality, virtual reality, \
            computer simulation, simulation, simulated world, virtual world",
        tags: "virtual",
    },
    Concept {
        key: "dreams",
        family: "reality",
        weight: 1.0,
        qids: &["Q4425624", "Q36348", "Q181078"],
        words: "dream world, lucid dream, dreamscape, subconscious, dream sequence, \
            insomnia, inside the mind, dream within a dream, dream sharing, \
            inside dreams, enters dreams, people s dreams",
        tags: "dream, dreaming, nightmare, sleep",
    },
    Concept {
        key: "mind-bending",
        family: "reality",
        weight: 1.0,
        qids: &[],
        words: "mind bending, altered memories, distorted reality, alternate timelines, \
            unreliable narrator, reality unravels, what is real, nonlinear timeline, \
            existentialism, existential, surreal, surrealism, multiple storylines, \
            plot twist, twist ending",
        tags: "reality, labyrinth",
    },
    Concept {
        key: "memory",
        family: "reality",
        weight: 1.0,
        qids: &[],
        words: "amnesia, memory loss, loses her memory, loses his memory, repressed memory, \
            lost memory, fractured memories, false memory",
        tags: "memory, erased",
    },
    Concept {
        key: "identity",
        family: "identity",
        weight: 0.8,
        qids: &[],
        words: "mistaken identity, double life, secret identity, doppelganger, \
            dual identity, false identity, split personality, multiple personality, \
            alter ego, look alike, assumed identity, identity crisis, doppelgänger",
        tags: "identity, double",
    },
    Concept {
        key: "body-swap",
        family: "identity",
        weight: 1.0,
        qids: &[],
        words: "body swap, switched bodies, swap bodies, trading places, role reversal, \
            identity swap",
        tags: "",
    },
    Concept {
        key: "twins",
        family: "identity",
        weight: 0.6,
        qids: &[],
        words: "twin brother, twin sister, identical twins, twin girls, twin boys",
        tags: "twin",
    },
    Concept {
        key: "robots-ai",
        family: "machines",
        weight: 1.0,
        qids: &["Q11660", "Q11012", "Q181787"],
        words: "robot, android, cyborg, artificial intelligence, a i, sentient machine, \
            humanoid robot, killer robot",
        tags: "",
    },
    Concept {
        key: "cyberpunk",
        family: "machines",
        weight: 1.0,
        qids: &["Q174526", "Q170519", "Q1487"],
        words: "cyberpunk, hacker, hacking, computer hacker, computer virus, cyberspace",
        tags: "",
    },
    Concept {
        key: "technology",
        family: "machines",
        weight: 0.6,
        qids: &[],
        words: "social media, surveillance, smartphone, tech company",
        tags: "technology, app, computer, internet",
    },
    Concept {
        key: "dystopia",
        family: "future",
        weight: 1.0,
        qids: &["Q20443008", "Q101071244", "Q180774"],
        words: "dystopian, dystopia, totalitarian, totalitarianism, future society, \
            oppressive, near future, authoritarian",
        tags: "",
    },
    Concept {
        key: "post-apocalyptic",
        family: "future",
        weight: 1.0,
        qids: &["Q1341051", "Q104123273", "Q197949", "Q696203", "Q3042783"],
        words: "post apocalyptic, post apocalyptic future, apocalypse, apocalyptic, \
            wasteland, end of the world, last survivors, global catastrophe, \
            nuclear winter",
        tags: "",
    },
    Concept {
        key: "superhero",
        family: "powers",
        weight: 1.0,
        qids: &["Q1535153", "Q101720774", "Q188784", "Q1047698"],
        words: "superhero, superheroes, superpowers, super power, super villain, \
            supervillain, superhuman, marvel cinematic universe, dc universe, \
            masked vigilante, superhero team, suicide squad, black widow, dark knight, \
            comic book hero",
        tags: "",
    },
    Concept {
        key: "psychic",
        family: "powers",
        weight: 1.0,
        qids: &["Q2917466", "Q6056134"],
        words: "psychic, telekinesis, telekinetic, clairvoyant, telepathy, psychic power, \
            clairvoyance, premonition, extrasensory, visions",
        tags: "",
    },
    Concept {
        key: "mutation",
        family: "science",
        weight: 1.0,
        qids: &[],
        words: "mutant, mutation, genetic engineering, clone, cloning, \
            genetically engineered, genetics, dna",
        tags: "",
    },
    Concept {
        key: "experiment",
        family: "science",
        weight: 1.0,
        qids: &[],
        words: "mad scientist, experiment, human experimentation, scientific experiment, \
            laboratory, scientist, science gone wrong, secret laboratory",
        tags: "",
    },
    Concept {
        key: "outbreak",
        family: "outbreak",
        weight: 1.0,
        qids: &[],
        words: "virus, pandemic, epidemic, outbreak, plague, contagion, quarantine, \
            biological weapon, infected, infection, deadly virus, disease",
        tags: "",
    },
    Concept {
        key: "zombie",
        family: "outbreak",
        weight: 1.0,
        qids: &["Q3072049", "Q101856615", "Q9406", "Q1747837"],
        words: "zombie, zombies, undead, zombie apocalypse, walking dead",
        tags: "",
    },
    Concept {
        key: "vampire",
        family: "undead",
        weight: 1.0,
        qids: &["Q2137852", "Q101893835", "Q46721", "Q1102110"],
        words: "vampire, vampiric, dracula, nosferatu, bloodsucker",
        tags: "",
    },
    Concept {
        key: "werewolf",
        family: "undead",
        weight: 1.0,
        qids: &["Q5258881", "Q101761418", "Q9410"],
        words: "werewolf, werewolves, lycan, lycanthrope, lycanthropy, shapeshifter",
        tags: "",
    },
    Concept {
        key: "ghost",
        family: "haunting",
        weight: 1.0,
        qids: &["Q31888058", "Q45529", "Q545599", "Q2314375"],
        words: "ghost, haunted house, haunted mansion, poltergeist, haunting, haunted, \
            haunts, ghost story, spirit, paranormal, paranormal investigation, \
            paranormal activity, seance",
        tags: "",
    },
    Concept {
        key: "possession",
        family: "haunting",
        weight: 1.0,
        qids: &["Q26155706", "Q172663", "Q177413", "Q133363"],
        words: "exorcism, exorcist, demonic, satanic, possessed, demonic possession, \
            antichrist, demon hunter, demon slayer, ancient demon, \
            possessed by a demon, possessed by",
        tags: "demon, devil, satan",
    },
    Concept {
        key: "occult",
        family: "haunting",
        weight: 1.0,
        qids: &[],
        words: "occult, cult, satanism, ritual, secret society, sect, pagan, folk horror, \
            satanic cult, supernatural horror, human sacrifice, cultists",
        tags: "",
    },
    Concept {
        key: "curse",
        family: "haunting",
        weight: 0.7,
        qids: &[],
        words: "curse, cursed, evil spirit, evil force",
        tags: "",
    },
    Concept {
        key: "afterlife",
        family: "afterlife",
        weight: 1.0,
        qids: &[],
        words: "afterlife, life after death, purgatory, grim reaper, reincarnation, \
            guardian angel, death personified, fallen angel, the afterlife, in heaven, \
            in hell",
        tags: "heaven, hell, angel, limbo",
    },
    Concept {
        key: "witch",
        family: "magic",
        weight: 1.0,
        qids: &["Q1616828", "Q259745"],
        words: "witch, witchcraft, coven, warlock",
        tags: "",
    },
    Concept {
        key: "magic",
        family: "magic",
        weight: 1.0,
        qids: &[],
        words: "magic, wizard, sorcerer, sorceress, spell, magical, sorcery, \
            magical creature, magical realism, enchanted, enchantment, mystical",
        tags: "",
    },
    Concept {
        key: "fairy-tale",
        family: "magic",
        weight: 1.0,
        qids: &[],
        words: "fairy tale, fairytale, fairy, fable, folklore, based on fairy tale, \
            storybook, evil queen, genie, mermaid",
        tags: "",
    },
    Concept {
        key: "epic-fantasy",
        family: "magic",
        weight: 1.0,
        qids: &[],
        words: "dragons, elf, elves, dwarf, dwarves, sword and sorcery, high fantasy, orc, \
            goblin, chosen one, fantasy world, dark fantasy, epic battle, prophecy",
        tags: "dragon",
    },
    Concept {
        key: "kaiju",
        family: "creature",
        weight: 1.0,
        qids: &["Q1065444"],
        words: "kaiju, giant monster, godzilla, giant robot, mecha",
        tags: "",
    },
    Concept {
        key: "creature",
        family: "creature",
        weight: 0.9,
        qids: &[],
        words: "creature, monster, giant snake, giant spider, animal attack, killer animal, \
            crocodile, alligator, sea monster, creature feature, bigfoot, man eating, \
            killer bees",
        tags: "predator, snake, beast",
    },
    Concept {
        key: "shark",
        family: "creature",
        weight: 1.0,
        qids: &["Q7372"],
        words: "shark, shark attack, great white shark, killer shark",
        tags: "",
    },
    Concept {
        key: "dinosaur",
        family: "creature",
        weight: 1.0,
        qids: &["Q430"],
        words: "dinosaur, prehistoric, tyrannosaurus rex, jurassic",
        tags: "",
    },
    Concept {
        key: "cannibal",
        family: "gore",
        weight: 1.0,
        qids: &["Q1723850", "Q44595"],
        words: "cannibal, cannibalism, human flesh",
        tags: "",
    },
    Concept {
        key: "gore",
        family: "gore",
        weight: 1.0,
        qids: &[],
        words: "torture, gore, splatter, sadistic, sadist, body horror, extreme violence, \
            mutilation, bloodbath, grindhouse",
        tags: "",
    },
    Concept {
        key: "found-footage",
        family: "found-footage",
        weight: 1.0,
        qids: &["Q3272147"],
        words: "found footage, mockumentary horror",
        tags: "",
    },
    Concept {
        key: "survival",
        family: "survival",
        weight: 1.0,
        qids: &["Q15898171", "Q104482419"],
        words: "survival, survivors, castaway, stranded, deserted island, desert island, \
            wilderness survival, shipwreck, lost at sea, plane crash, \
            fight for survival, struggle for survival, survival horror, \
            fight to survive, struggle to survive, must survive, stranded on",
        tags: "trapped, survive, survivor",
    },
    Concept {
        key: "mountain",
        family: "survival",
        weight: 1.0,
        qids: &[],
        words: "mountaineering, mountain climbing, climber, mount everest, rock climbing, \
            avalanche, antarctica, arctic",
        tags: "",
    },
    Concept {
        key: "disaster",
        family: "survival",
        weight: 1.0,
        qids: &["Q846544"],
        words: "earthquake, tsunami, asteroid, volcano, natural disaster, flood, tornado, \
            hurricane, sinking ship, disaster movie, meteor",
        tags: "disaster, storm",
    },
    Concept {
        key: "nuclear",
        family: "threat",
        weight: 1.0,
        qids: &[],
        words: "nuclear, atomic bomb, nuclear war, nuclear weapon, radiation, \
            nuclear power plant, nuclear explosion, missile, nuclear bomb, radioactive, \
            chernobyl",
        tags: "",
    },
    Concept {
        key: "expedition",
        family: "adventure",
        weight: 1.0,
        qids: &[],
        words: "expedition, explorer, jungle, treasure, treasure hunt, treasure map, \
            archaeologist, archaeology, lost city, ancient artifact, adventurer, \
            lost civilization",
        tags: "quest, tomb, relic",
    },
    Concept {
        key: "pirate",
        family: "adventure",
        weight: 1.0,
        qids: &["Q2096633", "Q10729326"],
        words: "pirate, buccaneer, swashbuckler, pirate ship",
        tags: "",
    },
    Concept {
        key: "sea",
        family: "sea",
        weight: 0.6,
        qids: &[],
        words: "submarine, sailor, sea captain, fisherman, naval, navy, at sea, sailing, \
            lighthouse, the ocean, aboard a ship",
        tags: "ocean, ship, boat",
    },
    Concept {
        key: "aviation",
        family: "aviation",
        weight: 0.7,
        qids: &[],
        words: "pilot, fighter pilot, aviation, airline pilot, flight attendant, air force, \
            aviator, airplane, test pilot, aerial combat, fighter jet",
        tags: "",
    },
    Concept {
        key: "racing",
        family: "sport",
        weight: 1.0,
        qids: &[],
        words: "car race, racing, street racing, race car driver, formula one, nascar, \
            motor racing, race car, motorcycle, biker, fast cars, car racing, \
            getaway driver",
        tags: "",
    },
    Concept {
        key: "road-trip",
        family: "journey",
        weight: 1.0,
        qids: &[],
        words: "road trip, road movie, cross country, hitchhiker, hitchhiking, \
            cross country trip, journey across, on the road",
        tags: "",
    },
    Concept {
        key: "fugitive",
        family: "chase",
        weight: 0.8,
        qids: &[],
        words: "fugitive, on the run, manhunt, escaped convict, wrongly accused, framed, \
            framed for murder, innocent man, falsely accused",
        tags: "escape, chase",
    },
    Concept {
        key: "deadly-game",
        family: "deadly-game",
        weight: 1.0,
        qids: &[],
        words: "death game, deadly game, survival game, battle royale, fight to the death, \
            human hunting, killing game, life or death game, sadistic game, \
            game of survival, survival competition, deadly competition, death match",
        tags: "hunted",
    },
    Concept {
        key: "video-game",
        family: "play",
        weight: 1.0,
        qids: &[],
        words: "video game, gamer, game world, online game, gaming",
        tags: "",
    },
    Concept {
        key: "boxing",
        family: "sport",
        weight: 1.0,
        qids: &["Q895583", "Q32112"],
        words: "boxer, boxing, prizefighter, wrestling, wrestler, professional wrestling, \
            mixed martial arts, mma, cage fighting, kickboxing, underground fighting, \
            heavyweight, fight club",
        tags: "fighter",
    },
    Concept {
        key: "sports",
        family: "sport",
        weight: 1.0,
        qids: &[],
        words: "football, american football, football team, basketball, baseball, hockey, \
            ice hockey, soccer, coach, quarterback, sports team, olympic games, \
            olympics, athlete, marathon, tennis, golf, championship, tournament, \
            swimmer, figure skating, gymnastics, surfing, skateboarding, cheerleader",
        tags: "underdog, runner, sports",
    },
    Concept {
        key: "music",
        family: "performance",
        weight: 1.0,
        qids: &[],
        words: "musician, rock band, singer, rock star, rock music, jazz, concert, \
            country music, pop star, songwriter, composer, pianist, hip hop, rapper, \
            orchestra, music industry, opera, guitarist, violin, rock n roll, \
            punk rock, pop music, piano, record label",
        tags: "band, music",
    },
    Concept {
        key: "dance",
        family: "performance",
        weight: 1.0,
        qids: &[],
        words: "dancer, dancing, dance, ballet, ballerina, choreographer, \
            dance competition",
        tags: "",
    },
    Concept {
        key: "theatre",
        family: "performance",
        weight: 1.0,
        qids: &[],
        words: "theatre, theater, stage play, broadway, stage actor, theatre group, \
            playwright, cabaret, vaudeville, drama teacher, theater company, rehearsal",
        tags: "",
    },
    Concept {
        key: "circus",
        family: "performance",
        weight: 1.0,
        qids: &[],
        words: "circus, carnival, clown, freak show, amusement park, ventriloquist",
        tags: "",
    },
    Concept {
        key: "magician",
        family: "performance",
        weight: 1.0,
        qids: &[],
        words: "magician, illusionist, stage magic, magic show, magic trick",
        tags: "illusion",
    },
    Concept {
        key: "filmmaking",
        family: "showbiz",
        weight: 1.0,
        qids: &[],
        words: "hollywood, filmmaking, film director, movie star, film industry, \
            screenwriter, movie set, movie business, behind the scenes, making a movie, \
            cinema, filmmaker, film studio, silent film, film within a film, \
            movie theater, stuntman",
        tags: "",
    },
    Concept {
        key: "celebrity",
        family: "showbiz",
        weight: 0.6,
        qids: &[],
        words: "celebrity, show business, stardom, actor, actress, stand up comedian, \
            comedian, talk show, reality tv, soap opera",
        tags: "famous, fame, tv show, television show",
    },
    Concept {
        key: "artist",
        family: "arts",
        weight: 0.8,
        qids: &[],
        words: "painter, painting, artist, art world, sculptor, photographer, photography, \
            art gallery",
        tags: "art, portrait",
    },
    Concept {
        key: "writer",
        family: "arts",
        weight: 0.8,
        qids: &[],
        words: "writer, novelist, author, poet, poetry, writer s block, literature, \
            bookshop, publishing, bestselling author",
        tags: "book, writing, publisher",
    },
    Concept {
        key: "fashion",
        family: "fashion",
        weight: 1.0,
        qids: &[],
        words: "fashion, fashion designer, fashion industry, supermodel, beauty pageant, \
            fashion model, modeling, haute couture, makeover",
        tags: "",
    },
    Concept {
        key: "advertising",
        family: "work",
        weight: 1.0,
        qids: &[],
        words: "advertising, advertising agency, advertising executive, marketing, \
            public relations, ad agency, ad man",
        tags: "",
    },
    Concept {
        key: "business",
        family: "work",
        weight: 0.8,
        qids: &[],
        words: "businessman, businesswoman, ceo, corporate, wall street, stockbroker, \
            entrepreneur, tycoon, startup, business empire, corporate greed, banker, \
            stock market, real estate, silicon valley, billionaire, millionaire, \
            capitalism, financial crisis",
        tags: "company, finance, greed",
    },
    Concept {
        key: "workplace",
        family: "work",
        weight: 0.6,
        qids: &[],
        words: "co worker, coworker, workplace, workplace comedy, employees, \
            workplace romance, office politics, colleagues",
        tags: "office, job, boss",
    },
    Concept {
        key: "cooking",
        family: "food",
        weight: 1.0,
        qids: &[],
        words: "chef, restaurant, cooking, cuisine, kitchen, baker, bakery, culinary",
        tags: "food, cook",
    },
    Concept {
        key: "high-school",
        family: "school",
        weight: 0.7,
        qids: &[],
        words: "high school, teacher, school, boarding school, private school, \
            high school student, prep school, classroom, schoolgirl, prom, bully, \
            bullying, detention, student",
        tags: "",
    },
    Concept {
        key: "college",
        family: "school",
        weight: 1.0,
        qids: &[],
        words: "college, university, fraternity, sorority, campus, professor, dorm, \
            college student, graduate student",
        tags: "",
    },
    Concept {
        key: "coming-of-age",
        family: "youth",
        weight: 0.8,
        qids: &["Q102429885", "Q102430221", "Q681737"],
        words: "coming of age, adolescence, growing up, teen angst, loss of innocence, \
            adolescent, teenage years, teenager, teenage girl, teenage boy, puberty, \
            first love",
        tags: "youth, teen",
    },
    Concept {
        key: "childhood",
        family: "youth",
        weight: 0.5,
        qids: &[],
        words: "imaginary friend, childhood friends, orphan, orphanage",
        tags: "childhood, child, children, kids, little girl, little boy, young boy, \
            young girl",
    },
    Concept {
        key: "hospital",
        family: "medicine",
        weight: 0.8,
        qids: &[],
        words: "hospital, doctor, surgeon, nurse, medical, emergency room, paramedic, \
            medical drama, physician, medical student, surgery, medicine",
        tags: "",
    },
    Concept {
        key: "terminal-illness",
        family: "illness",
        weight: 1.0,
        qids: &[],
        words: "cancer, terminal illness, terminally ill, leukemia, hiv, tumor, coma, \
            fatal illness, brain tumor",
        tags: "dying, aids, illness",
    },
    Concept {
        key: "disability",
        family: "illness",
        weight: 0.7,
        qids: &[],
        words: "disability, disabled, paraplegic, wheelchair, autism, autistic, deaf, \
            blind, blindness, quadriplegic, asperger s syndrome, paralysis, deafness",
        tags: "",
    },
    Concept {
        key: "aging",
        family: "illness",
        weight: 0.7,
        qids: &[],
        words: "old age, elderly, nursing home, alzheimer s disease, alzheimer, dementia, \
            elderly man, elderly woman, senior citizen, midlife crisis",
        tags: "aging, retired, retirement",
    },
    Concept {
        key: "mental-illness",
        family: "mind",
        weight: 1.0,
        qids: &[],
        words: "mental illness, schizophrenia, depression, psychiatric hospital, asylum, \
            mental institution, insanity, bipolar, psychiatrist, psychologist, \
            therapist, madness, nervous breakdown, hallucination, mental breakdown, \
            insane, insane asylum, mental health, trauma, ptsd, \
            post traumatic stress disorder, therapy, psychology, mental hospital",
        tags: "",
    },
    Concept {
        key: "psychological-thriller",
        family: "mind",
        weight: 1.0,
        qids: &[],
        words: "psychological thriller, psychological horror, mind games, \
            psychological torment, psychological manipulation, paranoia, gaslighting, \
            paranoid, mental torture",
        tags: "obsession, manipulation, psychological",
    },
    Concept {
        key: "suicide",
        family: "mind",
        weight: 0.7,
        qids: &[],
        words: "suicide, suicidal, suicide attempt, attempted suicide",
        tags: "",
    },
    Concept {
        key: "grief",
        family: "family-drama",
        weight: 0.6,
        qids: &[],
        words: "grief, grieving, mourning, loss of loved one, death of son, \
            death of daughter, death of child, widow, widower, bereavement, \
            death of husband, death of wife, loss of son, death of father, \
            death of mother",
        tags: "guilt",
    },
    Concept {
        key: "family-ties",
        family: "family-drama",
        weight: 0.5,
        qids: &[],
        words: "dysfunctional family, estranged, family secrets, family reunion, \
            sibling rivalry, family relationships, inheritance, family business, \
            patriarch, matriarch, family conflict, father son relationship, \
            mother daughter relationship, father daughter relationship, \
            mother son relationship, family drama, sibling relationship, \
            parent child relationship, brother brother relationship, \
            sister sister relationship",
        tags: "siblings, brothers, sisters, family",
    },
    Concept {
        key: "parenthood",
        family: "family-drama",
        weight: 0.8,
        qids: &[],
        words: "single mother, single father, pregnancy, pregnant, unwanted pregnancy, \
            teenage pregnancy, motherhood, fatherhood, adoption, adopted, parenting, \
            newborn, babysitter, foster family, foster child, abortion, newborn baby, \
            expecting a baby",
        tags: "baby",
    },
    Concept {
        key: "infidelity",
        family: "love",
        weight: 0.8,
        qids: &[],
        words: "extramarital affair, infidelity, adultery, unfaithful, unfaithfulness, \
            mistress, love triangle, marital crisis, divorce, jealousy, cheating, \
            marriage crisis, love affair, marital problems, cheating husband, \
            unhappy marriage, seduction, an affair, secret affair, illicit affair",
        tags: "affair",
    },
    Concept {
        key: "lovers",
        family: "love",
        weight: 0.5,
        qids: &[],
        words: "lovers, soulmates, star crossed lovers, forbidden love, doomed love, \
            tragic love, lost love, old flame, love at first sight, true love, \
            summer romance, in love, love story, unrequited love, falling in love, \
            tragic romance, tragic love story, holiday romance, former lover",
        tags: "love, romance",
    },
    Concept {
        key: "wedding",
        family: "romcom",
        weight: 0.8,
        qids: &[],
        words: "wedding, bride, groom, bridesmaid, honeymoon, engagement, fiance, fiancee, \
            fake relationship, matchmaker, bachelor, fake marriage, arranged marriage, \
            marriage proposal, dating, blind date, romcom, romantic comedy, \
            opposites attract, womanizer",
        tags: "",
    },
    Concept {
        key: "friendship",
        family: "friendship",
        weight: 0.4,
        qids: &[],
        words: "best friend, friendship, female friendship, male friendship, \
            group of friends, roommate, unlikely friendship, buddy comedy",
        tags: "friends, buddy",
    },
    Concept {
        key: "lgbt",
        family: "lgbt",
        weight: 1.0,
        qids: &[],
        words: "gay, lesbian, homosexual, homosexuality, lgbt, lgbtq, bisexual, \
            transgender, homophobia, queer, closeted, lesbian relationship, \
            gay relationship, same sex, coming out, drag queen, gay romance, \
            lesbian romance, gay theme, lesbian love, gay man, boys love",
        tags: "",
    },
    Concept {
        key: "sex-work",
        family: "erotic",
        weight: 1.0,
        qids: &[],
        words: "prostitute, prostitution, sex worker, brothel, stripper, strip club, \
            pornography, call girl, pimp, human trafficking, sex trafficking",
        tags: "escort",
    },
    Concept {
        key: "erotic",
        family: "erotic",
        weight: 0.8,
        qids: &[],
        words: "erotic, sexual obsession, femme fatale, eroticism, sexuality, sensual, \
            erotic thriller, softcore, bdsm, sexual attraction, nudity",
        tags: "sex, desire, sexual",
    },
    Concept {
        key: "abuse",
        family: "abuse",
        weight: 1.0,
        qids: &[],
        words: "domestic violence, abusive husband, child abuse, sexual abuse, rape, \
            abusive relationship, sexual assault, abusive, domestic abuse, \
            abusive father, incest, abusive mother",
        tags: "",
    },
    Concept {
        key: "immigrant",
        family: "displacement",
        weight: 1.0,
        qids: &[],
        words: "immigrant, immigration, refugee, migrant, deportation, illegal immigrant, \
            exile, emigration, culture clash, illegal immigration",
        tags: "border, foreigner",
    },
    Concept {
        key: "poverty",
        family: "class",
        weight: 1.0,
        qids: &[],
        words: "poverty, class differences, social class, homeless, homelessness, \
            working class, slum, class struggle, inequality, social inequality, favela, \
            unemployment, homeless person, poor family, social differences, \
            rich and poor, debt, great depression",
        tags: "poor",
    },
    Concept {
        key: "religion",
        family: "faith",
        weight: 0.7,
        qids: &[],
        words: "priest, nun, church, bible, jesus christ, jesus, catholic, catholic church, \
            religion, monk, pastor, preacher, monastery, vatican, missionary, \
            christianity, convent, buddhism, islam, muslim",
        tags: "god, faith, christian, pope",
    },
    Concept {
        key: "christmas",
        family: "holiday",
        weight: 1.0,
        qids: &[],
        words: "christmas, santa claus, santa, christmas eve, christmas tree, \
            christmas party, holiday season, north pole",
        tags: "",
    },
    Concept {
        key: "small-town",
        family: "rural",
        weight: 0.5,
        qids: &[],
        words: "small town, village, rural, farm, countryside, farmer, rural area, \
            small village",
        tags: "",
    },
    Concept {
        key: "animals",
        family: "animals",
        weight: 0.5,
        qids: &[],
        words: "dog, horse, pet, talking animal, elephant, penguin, anthropomorphism, zoo, \
            human animal relationship, talking dog, rabbit, panda, puppy, stray dog",
        tags: "cat, wolf, bear, lion, bird, fish, animals",
    },
    Concept {
        key: "toys",
        family: "animals",
        weight: 0.8,
        qids: &[],
        words: "toy, doll, puppet, toy comes to life, living toys",
        tags: "",
    },
    Concept {
        key: "satire",
        family: "humour",
        weight: 0.8,
        qids: &[],
        words: "satire, parody, spoof, dark comedy, black comedy, mockumentary, absurdism, \
            slapstick, farce, social satire, slapstick comedy, satirical, \
            cringe comedy, crude humor",
        tags: "absurd",
    },
    Concept {
        key: "noir",
        family: "noir",
        weight: 1.0,
        qids: &[],
        words: "film noir, neo noir, hard boiled, noir, tech noir",
        tags: "",
    },
    Concept {
        key: "gambling",
        family: "gambling",
        weight: 1.0,
        qids: &[],
        words: "gambling, poker, casino, gambler, las vegas, blackjack, gambling debt, \
            card game",
        tags: "",
    },
    Concept {
        key: "rescue",
        family: "rescue",
        weight: 0.6,
        qids: &[],
        words: "firefighter, fireman, rescue, rescue mission, first responder, rescue team, \
            coast guard",
        tags: "",
    },
    Concept {
        key: "hippie",
        family: "counterculture",
        weight: 1.0,
        qids: &[],
        words: "hippie, counterculture, hippies, lsd, psychedelic, hallucinogen, drug trip, \
            woodstock",
        tags: "",
    },
    Concept {
        key: "environment",
        family: "nature",
        weight: 0.7,
        qids: &[],
        words: "climate change, pollution, environmental, ecology, deforestation, \
            global warming, whale, environmentalism",
        tags: "nature",
    },
];
