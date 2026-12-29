/// UI translations: `context.l10n.someKey` in widgets, [currentL10n] elsewhere.
///
/// Strings live in `lib/l10n/app_*.arb` (`app_en.arb` is the template);
/// `flutter pub get` regenerates `app_localizations*.dart` (see `l10n.yaml`).
library;

import 'package:intl/intl.dart' show DateFormat;
import 'package:material_ui/material_ui.dart';

import '../features/player/application/dialogue_boost.dart';
import '../src/rust/api/discover.dart' show NewEpisodeItem;
import 'app_localizations.dart';

export 'app_localizations.dart';

/// Interface languages offered in Settings, in picker order: (code, native name).
/// Native names are not translated, so people can always find their own language.
const kUiLanguages = <(String, String)>[
  ('en', 'English'),
  ('de', 'Deutsch'),
  ('es', 'Español'),
  ('fr', 'Français'),
  ('it', 'Italiano'),
];

/// Delegates for `MaterialApp.localizationsDelegates`: the app's strings plus the
/// `material_ui` / `cupertino_ui` / widgets built-ins (dialog buttons, tooltips).
const List<LocalizationsDelegate<dynamic>> phoenixLocalizationsDelegates = [
  AppLocalizations.delegate,
  ...GlobalMaterialLocalizations.delegates,
];

/// Picks the interface locale: the saved [uiLanguage] when it is supported,
/// otherwise the first supported OS locale in [systemLocales], else English.
Locale resolveUiLocale(String? uiLanguage, List<Locale> systemLocales) {
  bool supported(String? code) =>
      code != null &&
      AppLocalizations.supportedLocales.any((l) => l.languageCode == code);
  final saved = uiLanguage?.trim().toLowerCase();
  if (supported(saved)) return Locale(saved!);
  for (final l in systemLocales) {
    if (supported(l.languageCode)) return Locale(l.languageCode);
  }
  return const Locale('en');
}

/// Strings for code without a [BuildContext] (providers, error mappers, player
/// OSD). [PhoenixApp] keeps it in step with the active locale.
AppLocalizations currentL10n = lookupAppLocalizations(const Locale('en'));

/// Translated name for a catalog genre (Cinemeta's English names, any case);
/// unknown genres from custom catalogs are returned capitalized as they are.
String genreLabel(AppLocalizations l, String genre) {
  return switch (genre.trim().toLowerCase()) {
    'action' => l.genreAction,
    'adventure' => l.genreAdventure,
    'animation' => l.genreAnimation,
    'biography' => l.genreBiography,
    'comedy' => l.genreComedy,
    'crime' => l.genreCrime,
    'documentary' => l.genreDocumentary,
    'drama' => l.genreDrama,
    'family' => l.genreFamily,
    'fantasy' => l.genreFantasy,
    'history' => l.genreHistory,
    'horror' => l.genreHorror,
    'mystery' => l.genreMystery,
    'romance' => l.genreRomance,
    'sci-fi' || 'science fiction' || 'scifi' => l.genreSciFi,
    'sport' || 'sports' => l.genreSport,
    'thriller' => l.genreThriller,
    'war' => l.genreWar,
    'western' => l.genreWestern,
    'music' => l.genreMusic,
    'tv movie' => l.genreTvMovie,
    'kids' => l.genreKids,
    'news' => l.genreNews,
    'politics' => l.genrePolitics,
    'reality' => l.genreReality,
    'soap' => l.genreSoap,
    'talk' => l.genreTalk,
    _ =>
      genre.isEmpty ? genre : '${genre[0].toUpperCase()}${genre.substring(1)}',
  };
}

/// Translated show status badge for the catalog's English values
/// (`Ended`, `Continuing`, …); anything else is shown as it is.
String showStatusLabel(AppLocalizations l, String status) {
  return switch (status.trim().toLowerCase()) {
    'ended' => l.showStatusEnded,
    'continuing' || 'returning series' => l.showStatusContinuing,
    'canceled' || 'cancelled' => l.showStatusCanceled,
    'in production' => l.showStatusInProduction,
    _ => status,
  };
}

/// Translated name of a theme ("time-travel" → "Time travel"), `null` for one
/// without a name.
String? themeLabel(AppLocalizations l, String key) => switch (key) {
  'psychological-thriller' => l.pickThemePsychologicalThriller,
  'mind-bending' => l.pickThemeMindBending,
  'revenge' => l.pickThemeRevenge,
  'alien-invasion' => l.pickThemeAlienInvasion,
  'political-conspiracy' => l.pickThemePoliticalConspiracy,
  'medieval-warfare' => l.pickThemeMedievalWarfare,
  'simulated-reality' => l.pickThemeSimulatedReality,
  'space-exploration' => l.pickThemeSpaceExploration,
  'time-dilation' => l.pickThemeTimeDilation,
  'mythology' => l.pickThemeMythology,
  'courtroom' => l.pickThemeCourtroom,
  'undercover' => l.pickThemeUndercover,
  'missing-person' => l.pickThemeMissingPerson,
  'vampire' => l.pickThemeVampire,
  'zombie' => l.pickThemeZombie,
  'werewolf' => l.pickThemeWerewolf,
  'ghost' => l.pickThemeGhost,
  'possession' => l.pickThemePossession,
  'witch' => l.pickThemeWitch,
  'slasher' => l.pickThemeSlasher,
  'serial-killer' => l.pickThemeSerialKiller,
  'time-travel' => l.pickThemeTimeTravel,
  'heist' => l.pickThemeHeist,
  'space' => l.pickThemeSpace,
  'aliens' => l.pickThemeAliens,
  'robots-ai' => l.pickThemeRobotsAi,
  'cyberpunk' => l.pickThemeCyberpunk,
  'dystopia' => l.pickThemeDystopia,
  'post-apocalyptic' => l.pickThemePostApocalyptic,
  'superhero' => l.pickThemeSuperhero,
  'organized-crime' => l.pickThemeOrganizedCrime,
  'drugs' => l.pickThemeDrugs,
  'spy' => l.pickThemeSpy,
  'prison' => l.pickThemePrison,
  'martial-arts' => l.pickThemeMartialArts,
  'dinosaur' => l.pickThemeDinosaur,
  'kaiju' => l.pickThemeKaiju,
  'shark' => l.pickThemeShark,
  'pirate' => l.pickThemePirate,
  'disaster' => l.pickThemeDisaster,
  'boxing' => l.pickThemeBoxing,
  'found-footage' => l.pickThemeFoundFootage,
  'cannibal' => l.pickThemeCannibal,
  'parallel-worlds' => l.pickThemeParallelWorlds,
  'dreams' => l.pickThemeDreams,
  'coming-of-age' => l.pickThemeComingOfAge,
  'survival' => l.pickThemeSurvival,
  'psychic' => l.pickThemePsychic,
  'magic' => l.pickThemeMagic,
  'frontier' => l.pickThemeFrontier,
  'epic-fantasy' => l.pickThemeEpicFantasy,
  'aristocracy' => l.pickThemeAristocracy,
  'noir' => l.pickThemeNoir,
  'ww1' => l.pickThemeWw1,
  'ww2' => l.pickThemeWw2,
  'vietnam-war' => l.pickThemeVietnamWar,
  'civil-war' => l.pickThemeCivilWar,
  'cold-war' => l.pickThemeColdWar,
  'music' => l.pickThemeMusic,
  'hitman' => l.pickThemeHitman,
  'fairy-tale' => l.pickThemeFairyTale,
  'police-corruption' => l.pickThemePoliceCorruption,
  'expedition' => l.pickThemeExpedition,
  'sports' => l.pickThemeSports,
  'occult' => l.pickThemeOccult,
  'journalism' => l.pickThemeJournalism,
  'forensics' => l.pickThemeForensics,
  'christmas' => l.pickThemeChristmas,
  'filmmaking' => l.pickThemeFilmmaking,
  'ancient-world' => l.pickThemeAncientWorld,
  'deadly-game' => l.pickThemeDeadlyGame,
  'time-loop' => l.pickThemeTimeLoop,
  'circus' => l.pickThemeCircus,
  'con-artist' => l.pickThemeConArtist,
  'outbreak' => l.pickThemeOutbreak,
  'cooking' => l.pickThemeCooking,
  'cold-case' => l.pickThemeColdCase,
  'samurai' => l.pickThemeSamurai,
  'viking' => l.pickThemeViking,
  'vigilante' => l.pickThemeVigilante,
  'body-swap' => l.pickThemeBodySwap,
  'magician' => l.pickThemeMagician,
  'video-game' => l.pickThemeVideoGame,
  'racing' => l.pickThemeRacing,
  'road-trip' => l.pickThemeRoadTrip,
  'dance' => l.pickThemeDance,
  'theatre' => l.pickThemeTheatre,
  'fashion' => l.pickThemeFashion,
  'college' => l.pickThemeCollege,
  'addiction' => l.pickThemeAddiction,
  'adult-animation' => l.pickThemeAdultAnimation,
  'afterlife' => l.pickThemeAfterlife,
  'alternate-history' => l.pickThemeAlternateHistory,
  'american-football' => l.pickThemeAmericanFootball,
  'angel' => l.pickThemeAngel,
  'animal-attack' => l.pickThemeAnimalAttack,
  'animals' => l.pickThemeAnimals,
  'anthology' => l.pickThemeAnthology,
  'anti-hero' => l.pickThemeAntiHero,
  'artist' => l.pickThemeArtist,
  'autism' => l.pickThemeAutism,
  'aviation' => l.pickThemeAviation,
  'babysitter' => l.pickThemeBabysitter,
  'baseball' => l.pickThemeBaseball,
  'based-on-book' => l.pickThemeBasedOnBook,
  'based-on-comic' => l.pickThemeBasedOnComic,
  'based-on-game' => l.pickThemeBasedOnGame,
  'basketball' => l.pickThemeBasketball,
  'biography' => l.pickThemeBiography,
  'body-horror' => l.pickThemeBodyHorror,
  'bodyguard' => l.pickThemeBodyguard,
  'bounty-hunter' => l.pickThemeBountyHunter,
  'buddy-cop' => l.pickThemeBuddyCop,
  'business' => l.pickThemeBusiness,
  'cat' => l.pickThemeCat,
  'chess' => l.pickThemeChess,
  'chosen-one' => l.pickThemeChosenOne,
  'cloning' => l.pickThemeCloning,
  'creature' => l.pickThemeCreature,
  'cult' => l.pickThemeCult,
  'curse' => l.pickThemeCurse,
  'dark-comedy' => l.pickThemeDarkComedy,
  'dark-fantasy' => l.pickThemeDarkFantasy,
  'detective' => l.pickThemeDetective,
  'divorce' => l.pickThemeDivorce,
  'dog' => l.pickThemeDog,
  'dragon' => l.pickThemeDragon,
  'dysfunctional-family' => l.pickThemeDysfunctionalFamily,
  'enemies-to-lovers' => l.pickThemeEnemiesToLovers,
  'evil-doll' => l.pickThemeEvilDoll,
  'experiment' => l.pickThemeExperiment,
  'fake-relationship' => l.pickThemeFakeRelationship,
  'fbi' => l.pickThemeFbi,
  'female-lead' => l.pickThemeFemaleLead,
  'firefighter' => l.pickThemeFirefighter,
  'first-love' => l.pickThemeFirstLove,
  'folk-horror' => l.pickThemeFolkHorror,
  'forbidden-love' => l.pickThemeForbiddenLove,
  'friendship' => l.pickThemeFriendship,
  'fugitive' => l.pickThemeFugitive,
  'gambling' => l.pickThemeGambling,
  'giant-robot' => l.pickThemeGiantRobot,
  'golf' => l.pickThemeGolf,
  'gothic-horror' => l.pickThemeGothicHorror,
  'halloween' => l.pickThemeHalloween,
  'high-school' => l.pickThemeHighSchool,
  'hip-hop' => l.pickThemeHipHop,
  'holocaust' => l.pickThemeHolocaust,
  'home-invasion' => l.pickThemeHomeInvasion,
  'hospital' => l.pickThemeHospital,
  'ice-hockey' => l.pickThemeIceHockey,
  'ice-skating' => l.pickThemeIceSkating,
  'immigrant' => l.pickThemeImmigrant,
  'immortality' => l.pickThemeImmortality,
  'infidelity' => l.pickThemeInfidelity,
  'island' => l.pickThemeIsland,
  'jungle' => l.pickThemeJungle,
  'kidnapping' => l.pickThemeKidnapping,
  'lgbt' => l.pickThemeLgbt,
  'love-triangle' => l.pickThemeLoveTriangle,
  'marriage' => l.pickThemeMarriage,
  'memory' => l.pickThemeMemory,
  'mental-illness' => l.pickThemeMentalIllness,
  'mercenary' => l.pickThemeMercenary,
  'mermaid' => l.pickThemeMermaid,
  'miniseries' => l.pickThemeMiniseries,
  'mockumentary' => l.pickThemeMockumentary,
  'mountain' => l.pickThemeMountain,
  'musical' => l.pickThemeMusical,
  'mutation' => l.pickThemeMutation,
  'nature' => l.pickThemeNature,
  'ninja' => l.pickThemeNinja,
  'nuclear' => l.pickThemeNuclear,
  'olympics' => l.pickThemeOlympics,
  'orphan' => l.pickThemeOrphan,
  'parody' => l.pickThemeParody,
  'police' => l.pickThemePolice,
  'politics' => l.pickThemePolitics,
  'racism' => l.pickThemeRacism,
  'religion' => l.pickThemeReligion,
  'revolution' => l.pickThemeRevolution,
  'rock-band' => l.pickThemeRockBand,
  'romcom' => l.pickThemeRomcom,
  'royalty' => l.pickThemeRoyalty,
  'satire' => l.pickThemeSatire,
  'sea' => l.pickThemeSea,
  'secret-society' => l.pickThemeSecretSociety,
  'silent-film' => l.pickThemeSilentFilm,
  'single-parent' => l.pickThemeSingleParent,
  'sitcom' => l.pickThemeSitcom,
  'sketch-comedy' => l.pickThemeSketchComedy,
  'slapstick' => l.pickThemeSlapstick,
  'small-town' => l.pickThemeSmallTown,
  'soccer' => l.pickThemeSoccer,
  'social-media' => l.pickThemeSocialMedia,
  'soldier' => l.pickThemeSoldier,
  'space-opera' => l.pickThemeSpaceOpera,
  'stalker' => l.pickThemeStalker,
  'stand-up' => l.pickThemeStandUp,
  'steampunk' => l.pickThemeSteampunk,
  'stop-motion' => l.pickThemeStopMotion,
  'submarine' => l.pickThemeSubmarine,
  'summer' => l.pickThemeSummer,
  'supernatural' => l.pickThemeSupernatural,
  'surfing' => l.pickThemeSurfing,
  'surreal' => l.pickThemeSurreal,
  'sword-fight' => l.pickThemeSwordFight,
  'teacher' => l.pickThemeTeacher,
  'teen-drama' => l.pickThemeTeenDrama,
  'telenovela' => l.pickThemeTelenovela,
  'tennis' => l.pickThemeTennis,
  'terrorism' => l.pickThemeTerrorism,
  'thanksgiving' => l.pickThemeThanksgiving,
  'toys' => l.pickThemeToys,
  'trapped' => l.pickThemeTrapped,
  'treasure-hunt' => l.pickThemeTreasureHunt,
  'true-crime' => l.pickThemeTrueCrime,
  'true-story' => l.pickThemeTrueStory,
  'twins' => l.pickThemeTwins,
  'valentines-day' => l.pickThemeValentinesDay,
  'wedding' => l.pickThemeWedding,
  'whodunit' => l.pickThemeWhodunit,
  'workplace' => l.pickThemeWorkplace,
  'writer' => l.pickThemeWriter,
  _ => null,
};

/// Translated "why this pick" line for a personal recommendation. [kind] and
/// [values] come from the bridge (`because_you_watched` / `because_you_liked` /
/// `from` / `starring` / `genres`); [fallback] is Rust's English label for
/// unknown kinds.
String pickReasonLabel(
  AppLocalizations l,
  String kind,
  List<String> values,
  String fallback,
) {
  final first = values.isEmpty ? '' : values.first;
  return switch (kind) {
    'because_you_watched' when first.isNotEmpty => l.becauseYouWatched(first),
    'because_you_liked' when first.isNotEmpty => l.becauseYouLiked(first),
    'based_on' when values.length == 2 => l.reasonBasedOn(first, values.last),
    'blend' when values.length == 2 => l.reasonBlend(genreLabel(l, first), genreLabel(l, values.last)),
    'gem' when first.isNotEmpty => l.reasonGem(genreLabel(l, first)),
    'recent' when first.isNotEmpty => l.reasonRecent(genreLabel(l, first)),
    'theme' when first.isNotEmpty => l.reasonTheme(themeLabel(l, first) ?? fallback),
    'from' when first.isNotEmpty => l.reasonFrom(first),
    'starring' when first.isNotEmpty => l.reasonStarring(first),
    'genres' when values.isNotEmpty =>
      values.map((g) => genreLabel(l, g)).join(' · '),
    _ => fallback,
  };
}

/// Rediscover card line: when the title was saved to favorites, as month and
/// year ("Saved Mar 2025"); [addedAtSecs] is Unix seconds.
String rediscoverSavedLabel(AppLocalizations l, int addedAtSecs) {
  final at = DateTime.fromMillisecondsSinceEpoch(addedAtSecs * 1000);
  return l.homeRediscoverSaved(DateFormat.yMMM(l.localeName).format(at));
}

/// Line under a Home "New episodes" card: "S02E05 · +2 more", or for a
/// premiere of a series not started yet, "Season 3 out now".
String newEpisodeLabel(AppLocalizations l, NewEpisodeItem item) {
  if (item.premiere) return l.homeNewEpisodesSeasonOut(item.season);
  final code = 'S${item.season.toString().padLeft(2, '0')}E${item.episode.toString().padLeft(2, '0')}';
  return item.moreCount > 0 ? '$code · ${l.homeNewEpisodesMore(item.moreCount)}' : code;
}

/// Short "why this pick" line for narrow cards: "Like Dune" instead of
/// "Because you watched Dune: Part Two" (show [pickReasonLabel] as a tooltip).
String pickReasonShort(
  AppLocalizations l,
  String kind,
  List<String> values,
  String fallback,
) {
  final first = values.isEmpty ? '' : values.first;
  return switch (kind) {
    'because_you_watched' ||
    'because_you_liked' when first.isNotEmpty => l.pickLike(shortTitle(first)),
    'based_on' when values.length == 2 => '${shortTitle(first)} · ${shortTitle(values.last)}',
    'blend' when values.length == 2 => '${genreLabel(l, first)} + ${genreLabel(l, values.last)}',
    'theme' when first.isNotEmpty => themeLabel(l, first) ?? fallback,
    _ => pickReasonLabel(l, kind, values, fallback),
  };
}

/// A title without its subtitle ("Demon Slayer: Kimetsu no Yaiba" → "Demon
/// Slayer", "Mission: Impossible" stays) for tight spaces.
String shortTitle(String title) {
  final t = title.trim();
  for (final sep in const [': ', ' - ', ' – ', ' — ']) {
    final i = t.indexOf(sep);
    if (i >= 3 && t.length - i - sep.length >= 3) {
      final head = t.substring(0, i).trim();
      // Keep one-word series names that read as a title on their own only when
      // the rest is long ("Mission: Impossible" has a short, meaningful rest).
      final rest = t.substring(i + sep.length);
      if (head.contains(' ')) return head;
      // "Mission: Impossible - Dead Reckoning": the short rest still counts.
      final next = rest.indexOf(RegExp(' [-–—] |: '));
      if (next >= 3 && next <= 12) return t.substring(0, i + sep.length + next);
      if (rest.length > 12) return head;
    }
  }
  return t;
}

/// Translated language name for the English names used across the app
/// (`'German'`, `'Portuguese (BR)'`, …, see `track_labels.dart`); anything
/// unknown (an upper-cased ISO code) is returned as it is.
String languageLabel(AppLocalizations l, String englishName) {
  return switch (englishName.trim().toLowerCase()) {
    'english' => l.langEnglish,
    'french' => l.langFrench,
    'spanish' => l.langSpanish,
    'german' => l.langGerman,
    'italian' => l.langItalian,
    'portuguese' => l.langPortuguese,
    'portuguese (br)' => l.langPortugueseBr,
    'russian' => l.langRussian,
    'ukrainian' => l.langUkrainian,
    'georgian' => l.langGeorgian,
    'japanese' => l.langJapanese,
    'korean' => l.langKorean,
    'chinese' => l.langChinese,
    'arabic' => l.langArabic,
    'hindi' => l.langHindi,
    'dutch' => l.langDutch,
    'swedish' => l.langSwedish,
    'norwegian' => l.langNorwegian,
    'danish' => l.langDanish,
    'finnish' => l.langFinnish,
    'polish' => l.langPolish,
    'turkish' => l.langTurkish,
    'greek' => l.langGreek,
    'hebrew' => l.langHebrew,
    'czech' => l.langCzech,
    'slovak' => l.langSlovak,
    'hungarian' => l.langHungarian,
    'romanian' => l.langRomanian,
    'bulgarian' => l.langBulgarian,
    'croatian' => l.langCroatian,
    'serbian' => l.langSerbian,
    'slovenian' => l.langSlovenian,
    'estonian' => l.langEstonian,
    'latvian' => l.langLatvian,
    'lithuanian' => l.langLithuanian,
    'persian' => l.langPersian,
    'thai' => l.langThai,
    'vietnamese' => l.langVietnamese,
    'indonesian' => l.langIndonesian,
    'malay' => l.langMalay,
    _ => englishName,
  };
}

/// Short labels shared by the player's audio panel and TV stepper.
String dialogueBoostLabel(AppLocalizations l, DialogueBoost level) => switch (level) {
  DialogueBoost.off => l.dialogueBoostOff,
  DialogueBoost.low => l.dialogueBoostLow,
  DialogueBoost.medium => l.dialogueBoostMedium,
  DialogueBoost.high => l.dialogueBoostHigh,
};

/// `context.l10n` shorthand for [AppLocalizations.of].
extension L10nContext on BuildContext {
  /// The active [AppLocalizations].
  AppLocalizations get l10n => AppLocalizations.of(this);
}
