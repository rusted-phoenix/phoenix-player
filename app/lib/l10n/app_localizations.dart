import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:intl/intl.dart' as intl;

import 'app_localizations_de.dart';
import 'app_localizations_en.dart';
import 'app_localizations_es.dart';
import 'app_localizations_fr.dart';
import 'app_localizations_it.dart';

// ignore_for_file: type=lint

/// Callers can lookup localized strings with an instance of AppLocalizations
/// returned by `AppLocalizations.of(context)`.
///
/// Applications need to include `AppLocalizations.delegate()` in their app's
/// `localizationDelegates` list, and the locales they support in the app's
/// `supportedLocales` list. For example:
///
/// ```dart
/// import 'l10n/app_localizations.dart';
///
/// return MaterialApp(
///   localizationsDelegates: AppLocalizations.localizationsDelegates,
///   supportedLocales: AppLocalizations.supportedLocales,
///   home: MyApplicationHome(),
/// );
/// ```
///
/// ## Update pubspec.yaml
///
/// Please make sure to update your pubspec.yaml to include the following
/// packages:
///
/// ```yaml
/// dependencies:
///   # Internationalization support.
///   flutter_localizations:
///     sdk: flutter
///   intl: any # Use the pinned version from flutter_localizations
///
///   # Rest of dependencies
/// ```
///
/// ## iOS Applications
///
/// iOS applications define key application metadata, including supported
/// locales, in an Info.plist file that is built into the application bundle.
/// To configure the locales supported by your app, you’ll need to edit this
/// file.
///
/// First, open your project’s ios/Runner.xcworkspace Xcode workspace file.
/// Then, in the Project Navigator, open the Info.plist file under the Runner
/// project’s Runner folder.
///
/// Next, select the Information Property List item, select Add Item from the
/// Editor menu, then select Localizations from the pop-up menu.
///
/// Select and expand the newly-created Localizations item then, for each
/// locale your application supports, add a new item and select the locale
/// you wish to add from the pop-up menu in the Value field. This list should
/// be consistent with the languages listed in the AppLocalizations.supportedLocales
/// property.
abstract class AppLocalizations {
  AppLocalizations(String locale)
    : localeName = intl.Intl.canonicalizedLocale(locale.toString());

  final String localeName;

  static AppLocalizations of(BuildContext context) {
    return Localizations.of<AppLocalizations>(context, AppLocalizations)!;
  }

  static const LocalizationsDelegate<AppLocalizations> delegate =
      _AppLocalizationsDelegate();

  /// A list of this localizations delegate along with the default localizations
  /// delegates.
  ///
  /// Returns a list of localizations delegates containing this delegate along with
  /// GlobalMaterialLocalizations.delegate, GlobalCupertinoLocalizations.delegate,
  /// and GlobalWidgetsLocalizations.delegate.
  ///
  /// Additional delegates can be added by appending to this list in
  /// MaterialApp. This list does not have to be used at all if a custom list
  /// of delegates is preferred or required.
  static const List<LocalizationsDelegate<dynamic>> localizationsDelegates =
      <LocalizationsDelegate<dynamic>>[
        delegate,
        GlobalMaterialLocalizations.delegate,
        GlobalCupertinoLocalizations.delegate,
        GlobalWidgetsLocalizations.delegate,
      ];

  /// A list of this localizations delegate's supported locales.
  static const List<Locale> supportedLocales = <Locale>[
    Locale('de'),
    Locale('en'),
    Locale('es'),
    Locale('fr'),
    Locale('it'),
  ];

  /// No description provided for @notInterested.
  ///
  /// In en, this message translates to:
  /// **'Not interested'**
  String get notInterested;

  /// No description provided for @showInRecommendations.
  ///
  /// In en, this message translates to:
  /// **'Show in recommendations'**
  String get showInRecommendations;

  /// No description provided for @reasonBlend.
  ///
  /// In en, this message translates to:
  /// **'A mix of {first} and {second}'**
  String reasonBlend(String first, String second);

  /// No description provided for @reasonGem.
  ///
  /// In en, this message translates to:
  /// **'Hidden gem · {genre}'**
  String reasonGem(String genre);

  /// No description provided for @reasonRecent.
  ///
  /// In en, this message translates to:
  /// **'Recent favorite · {genre}'**
  String reasonRecent(String genre);

  /// No description provided for @reasonBasedOn.
  ///
  /// In en, this message translates to:
  /// **'Based on {first} and {second}'**
  String reasonBasedOn(String first, String second);

  /// No description provided for @reasonTheme.
  ///
  /// In en, this message translates to:
  /// **'Because you enjoy this theme — {subject}'**
  String reasonTheme(String subject);

  /// No description provided for @pickThemePsychologicalThriller.
  ///
  /// In en, this message translates to:
  /// **'Psychological thrillers'**
  String get pickThemePsychologicalThriller;

  /// No description provided for @pickThemeMindBending.
  ///
  /// In en, this message translates to:
  /// **'Mind-bending stories'**
  String get pickThemeMindBending;

  /// No description provided for @pickThemeRevenge.
  ///
  /// In en, this message translates to:
  /// **'Revenge'**
  String get pickThemeRevenge;

  /// No description provided for @pickThemeAlienInvasion.
  ///
  /// In en, this message translates to:
  /// **'Alien invasions'**
  String get pickThemeAlienInvasion;

  /// No description provided for @pickThemePoliticalConspiracy.
  ///
  /// In en, this message translates to:
  /// **'Corruption and conspiracies'**
  String get pickThemePoliticalConspiracy;

  /// No description provided for @pickThemeMedievalWarfare.
  ///
  /// In en, this message translates to:
  /// **'Medieval warfare'**
  String get pickThemeMedievalWarfare;

  /// No description provided for @pickThemeSimulatedReality.
  ///
  /// In en, this message translates to:
  /// **'Simulated reality'**
  String get pickThemeSimulatedReality;

  /// No description provided for @pickThemeSpaceExploration.
  ///
  /// In en, this message translates to:
  /// **'Space exploration'**
  String get pickThemeSpaceExploration;

  /// No description provided for @pickThemeTimeDilation.
  ///
  /// In en, this message translates to:
  /// **'Time dilation'**
  String get pickThemeTimeDilation;

  /// No description provided for @pickThemeMythology.
  ///
  /// In en, this message translates to:
  /// **'Mythology'**
  String get pickThemeMythology;

  /// No description provided for @pickThemeCourtroom.
  ///
  /// In en, this message translates to:
  /// **'Courtroom dramas'**
  String get pickThemeCourtroom;

  /// No description provided for @pickThemeUndercover.
  ///
  /// In en, this message translates to:
  /// **'Undercover missions'**
  String get pickThemeUndercover;

  /// No description provided for @pickThemeMissingPerson.
  ///
  /// In en, this message translates to:
  /// **'Missing persons'**
  String get pickThemeMissingPerson;

  /// No description provided for @pickThemeVampire.
  ///
  /// In en, this message translates to:
  /// **'Vampires'**
  String get pickThemeVampire;

  /// No description provided for @pickThemeZombie.
  ///
  /// In en, this message translates to:
  /// **'Zombies'**
  String get pickThemeZombie;

  /// No description provided for @pickThemeWerewolf.
  ///
  /// In en, this message translates to:
  /// **'Werewolves'**
  String get pickThemeWerewolf;

  /// No description provided for @pickThemeGhost.
  ///
  /// In en, this message translates to:
  /// **'Ghosts'**
  String get pickThemeGhost;

  /// No description provided for @pickThemePossession.
  ///
  /// In en, this message translates to:
  /// **'Demons'**
  String get pickThemePossession;

  /// No description provided for @pickThemeWitch.
  ///
  /// In en, this message translates to:
  /// **'Witchcraft'**
  String get pickThemeWitch;

  /// No description provided for @pickThemeSlasher.
  ///
  /// In en, this message translates to:
  /// **'Slasher horror'**
  String get pickThemeSlasher;

  /// No description provided for @pickThemeSerialKiller.
  ///
  /// In en, this message translates to:
  /// **'Serial killers'**
  String get pickThemeSerialKiller;

  /// No description provided for @pickThemeTimeTravel.
  ///
  /// In en, this message translates to:
  /// **'Time travel'**
  String get pickThemeTimeTravel;

  /// No description provided for @pickThemeHeist.
  ///
  /// In en, this message translates to:
  /// **'Heists and thieves'**
  String get pickThemeHeist;

  /// No description provided for @pickThemeSpace.
  ///
  /// In en, this message translates to:
  /// **'Outer space'**
  String get pickThemeSpace;

  /// No description provided for @pickThemeAliens.
  ///
  /// In en, this message translates to:
  /// **'Aliens'**
  String get pickThemeAliens;

  /// No description provided for @pickThemeRobotsAi.
  ///
  /// In en, this message translates to:
  /// **'Robots and AI'**
  String get pickThemeRobotsAi;

  /// No description provided for @pickThemeCyberpunk.
  ///
  /// In en, this message translates to:
  /// **'Hackers and cyberpunk'**
  String get pickThemeCyberpunk;

  /// No description provided for @pickThemeDystopia.
  ///
  /// In en, this message translates to:
  /// **'Dystopias'**
  String get pickThemeDystopia;

  /// No description provided for @pickThemePostApocalyptic.
  ///
  /// In en, this message translates to:
  /// **'Post-apocalyptic stories'**
  String get pickThemePostApocalyptic;

  /// No description provided for @pickThemeSuperhero.
  ///
  /// In en, this message translates to:
  /// **'Superheroes'**
  String get pickThemeSuperhero;

  /// No description provided for @pickThemeOrganizedCrime.
  ///
  /// In en, this message translates to:
  /// **'Organized crime'**
  String get pickThemeOrganizedCrime;

  /// No description provided for @pickThemeDrugs.
  ///
  /// In en, this message translates to:
  /// **'Drug trade'**
  String get pickThemeDrugs;

  /// No description provided for @pickThemeSpy.
  ///
  /// In en, this message translates to:
  /// **'Espionage'**
  String get pickThemeSpy;

  /// No description provided for @pickThemePrison.
  ///
  /// In en, this message translates to:
  /// **'Prison stories'**
  String get pickThemePrison;

  /// No description provided for @pickThemeMartialArts.
  ///
  /// In en, this message translates to:
  /// **'Martial arts'**
  String get pickThemeMartialArts;

  /// No description provided for @pickThemeDinosaur.
  ///
  /// In en, this message translates to:
  /// **'Dinosaurs'**
  String get pickThemeDinosaur;

  /// No description provided for @pickThemeKaiju.
  ///
  /// In en, this message translates to:
  /// **'Giant monsters'**
  String get pickThemeKaiju;

  /// No description provided for @pickThemeShark.
  ///
  /// In en, this message translates to:
  /// **'Sharks'**
  String get pickThemeShark;

  /// No description provided for @pickThemePirate.
  ///
  /// In en, this message translates to:
  /// **'Pirates'**
  String get pickThemePirate;

  /// No description provided for @pickThemeDisaster.
  ///
  /// In en, this message translates to:
  /// **'Disasters'**
  String get pickThemeDisaster;

  /// No description provided for @pickThemeBoxing.
  ///
  /// In en, this message translates to:
  /// **'Boxing and wrestling'**
  String get pickThemeBoxing;

  /// No description provided for @pickThemeFoundFootage.
  ///
  /// In en, this message translates to:
  /// **'Found footage'**
  String get pickThemeFoundFootage;

  /// No description provided for @pickThemeCannibal.
  ///
  /// In en, this message translates to:
  /// **'Cannibalism'**
  String get pickThemeCannibal;

  /// No description provided for @pickThemeParallelWorlds.
  ///
  /// In en, this message translates to:
  /// **'Parallel worlds'**
  String get pickThemeParallelWorlds;

  /// No description provided for @pickThemeDreams.
  ///
  /// In en, this message translates to:
  /// **'Dreams'**
  String get pickThemeDreams;

  /// No description provided for @pickThemeComingOfAge.
  ///
  /// In en, this message translates to:
  /// **'Growing up'**
  String get pickThemeComingOfAge;

  /// No description provided for @pickThemeSurvival.
  ///
  /// In en, this message translates to:
  /// **'Survival'**
  String get pickThemeSurvival;

  /// No description provided for @pickThemePsychic.
  ///
  /// In en, this message translates to:
  /// **'Psychic powers'**
  String get pickThemePsychic;

  /// No description provided for @pickThemeMagic.
  ///
  /// In en, this message translates to:
  /// **'Magic'**
  String get pickThemeMagic;

  /// No description provided for @pickThemeFrontier.
  ///
  /// In en, this message translates to:
  /// **'The Wild West'**
  String get pickThemeFrontier;

  /// No description provided for @pickThemeEpicFantasy.
  ///
  /// In en, this message translates to:
  /// **'Epic fantasy'**
  String get pickThemeEpicFantasy;

  /// No description provided for @pickThemeAristocracy.
  ///
  /// In en, this message translates to:
  /// **'Period pieces'**
  String get pickThemeAristocracy;

  /// No description provided for @pickThemeNoir.
  ///
  /// In en, this message translates to:
  /// **'Film noir'**
  String get pickThemeNoir;

  /// No description provided for @pickThemeWw1.
  ///
  /// In en, this message translates to:
  /// **'World War I'**
  String get pickThemeWw1;

  /// No description provided for @pickThemeWw2.
  ///
  /// In en, this message translates to:
  /// **'World War II'**
  String get pickThemeWw2;

  /// No description provided for @pickThemeVietnamWar.
  ///
  /// In en, this message translates to:
  /// **'The Vietnam War'**
  String get pickThemeVietnamWar;

  /// No description provided for @pickThemeCivilWar.
  ///
  /// In en, this message translates to:
  /// **'Civil war'**
  String get pickThemeCivilWar;

  /// No description provided for @pickThemeColdWar.
  ///
  /// In en, this message translates to:
  /// **'The Cold War'**
  String get pickThemeColdWar;

  /// No description provided for @pickThemeMusic.
  ///
  /// In en, this message translates to:
  /// **'Music'**
  String get pickThemeMusic;

  /// No description provided for @pickThemeHitman.
  ///
  /// In en, this message translates to:
  /// **'Hitmen'**
  String get pickThemeHitman;

  /// No description provided for @pickThemeFairyTale.
  ///
  /// In en, this message translates to:
  /// **'Fairy tales'**
  String get pickThemeFairyTale;

  /// No description provided for @pickThemePoliceCorruption.
  ///
  /// In en, this message translates to:
  /// **'Corrupt cops'**
  String get pickThemePoliceCorruption;

  /// No description provided for @pickThemeExpedition.
  ///
  /// In en, this message translates to:
  /// **'Expeditions'**
  String get pickThemeExpedition;

  /// No description provided for @pickThemeSports.
  ///
  /// In en, this message translates to:
  /// **'Sports and contests'**
  String get pickThemeSports;

  /// No description provided for @pickThemeOccult.
  ///
  /// In en, this message translates to:
  /// **'The occult'**
  String get pickThemeOccult;

  /// No description provided for @pickThemeJournalism.
  ///
  /// In en, this message translates to:
  /// **'Journalism'**
  String get pickThemeJournalism;

  /// No description provided for @pickThemeForensics.
  ///
  /// In en, this message translates to:
  /// **'Forensics'**
  String get pickThemeForensics;

  /// No description provided for @pickThemeChristmas.
  ///
  /// In en, this message translates to:
  /// **'Christmas'**
  String get pickThemeChristmas;

  /// No description provided for @pickThemeFilmmaking.
  ///
  /// In en, this message translates to:
  /// **'Filmmaking'**
  String get pickThemeFilmmaking;

  /// No description provided for @pickThemeAncientWorld.
  ///
  /// In en, this message translates to:
  /// **'The ancient world'**
  String get pickThemeAncientWorld;

  /// No description provided for @pickThemeDeadlyGame.
  ///
  /// In en, this message translates to:
  /// **'Deadly games'**
  String get pickThemeDeadlyGame;

  /// No description provided for @pickThemeTimeLoop.
  ///
  /// In en, this message translates to:
  /// **'Time loops'**
  String get pickThemeTimeLoop;

  /// No description provided for @pickThemeCircus.
  ///
  /// In en, this message translates to:
  /// **'Clowns and circuses'**
  String get pickThemeCircus;

  /// No description provided for @pickThemeConArtist.
  ///
  /// In en, this message translates to:
  /// **'Cons and frauds'**
  String get pickThemeConArtist;

  /// No description provided for @pickThemeOutbreak.
  ///
  /// In en, this message translates to:
  /// **'Deadly outbreaks'**
  String get pickThemeOutbreak;

  /// No description provided for @pickThemeCooking.
  ///
  /// In en, this message translates to:
  /// **'Food and cooking'**
  String get pickThemeCooking;

  /// No description provided for @pickThemeColdCase.
  ///
  /// In en, this message translates to:
  /// **'Cold cases'**
  String get pickThemeColdCase;

  /// No description provided for @pickThemeSamurai.
  ///
  /// In en, this message translates to:
  /// **'Samurai'**
  String get pickThemeSamurai;

  /// No description provided for @pickThemeViking.
  ///
  /// In en, this message translates to:
  /// **'Vikings'**
  String get pickThemeViking;

  /// No description provided for @pickThemeVigilante.
  ///
  /// In en, this message translates to:
  /// **'Vigilantes'**
  String get pickThemeVigilante;

  /// No description provided for @pickThemeBodySwap.
  ///
  /// In en, this message translates to:
  /// **'Swapped lives'**
  String get pickThemeBodySwap;

  /// No description provided for @pickThemeMagician.
  ///
  /// In en, this message translates to:
  /// **'Magicians'**
  String get pickThemeMagician;

  /// No description provided for @pickThemeVideoGame.
  ///
  /// In en, this message translates to:
  /// **'Video games'**
  String get pickThemeVideoGame;

  /// No description provided for @pickThemeRacing.
  ///
  /// In en, this message translates to:
  /// **'Racing'**
  String get pickThemeRacing;

  /// No description provided for @pickThemeRoadTrip.
  ///
  /// In en, this message translates to:
  /// **'Road trips'**
  String get pickThemeRoadTrip;

  /// No description provided for @pickThemeDance.
  ///
  /// In en, this message translates to:
  /// **'Dance'**
  String get pickThemeDance;

  /// No description provided for @pickThemeTheatre.
  ///
  /// In en, this message translates to:
  /// **'Theater'**
  String get pickThemeTheatre;

  /// No description provided for @pickThemeFashion.
  ///
  /// In en, this message translates to:
  /// **'Fashion'**
  String get pickThemeFashion;

  /// No description provided for @pickThemeCollege.
  ///
  /// In en, this message translates to:
  /// **'College life'**
  String get pickThemeCollege;

  /// No description provided for @pickThemeAddiction.
  ///
  /// In en, this message translates to:
  /// **'Addiction'**
  String get pickThemeAddiction;

  /// No description provided for @pickThemeAdultAnimation.
  ///
  /// In en, this message translates to:
  /// **'Adult animation'**
  String get pickThemeAdultAnimation;

  /// No description provided for @pickThemeAfterlife.
  ///
  /// In en, this message translates to:
  /// **'Life after death'**
  String get pickThemeAfterlife;

  /// No description provided for @pickThemeAlternateHistory.
  ///
  /// In en, this message translates to:
  /// **'Alternate history'**
  String get pickThemeAlternateHistory;

  /// No description provided for @pickThemeAmericanFootball.
  ///
  /// In en, this message translates to:
  /// **'American football'**
  String get pickThemeAmericanFootball;

  /// No description provided for @pickThemeAngel.
  ///
  /// In en, this message translates to:
  /// **'Angels'**
  String get pickThemeAngel;

  /// No description provided for @pickThemeAnimalAttack.
  ///
  /// In en, this message translates to:
  /// **'Animal attacks'**
  String get pickThemeAnimalAttack;

  /// No description provided for @pickThemeAnimals.
  ///
  /// In en, this message translates to:
  /// **'Animals'**
  String get pickThemeAnimals;

  /// No description provided for @pickThemeAnthology.
  ///
  /// In en, this message translates to:
  /// **'Anthologies'**
  String get pickThemeAnthology;

  /// No description provided for @pickThemeAntiHero.
  ///
  /// In en, this message translates to:
  /// **'Antiheroes'**
  String get pickThemeAntiHero;

  /// No description provided for @pickThemeArtist.
  ///
  /// In en, this message translates to:
  /// **'Artists'**
  String get pickThemeArtist;

  /// No description provided for @pickThemeAutism.
  ///
  /// In en, this message translates to:
  /// **'Autism'**
  String get pickThemeAutism;

  /// No description provided for @pickThemeAviation.
  ///
  /// In en, this message translates to:
  /// **'Pilots and planes'**
  String get pickThemeAviation;

  /// No description provided for @pickThemeBabysitter.
  ///
  /// In en, this message translates to:
  /// **'Babysitters and nannies'**
  String get pickThemeBabysitter;

  /// No description provided for @pickThemeBaseball.
  ///
  /// In en, this message translates to:
  /// **'Baseball'**
  String get pickThemeBaseball;

  /// No description provided for @pickThemeBasedOnBook.
  ///
  /// In en, this message translates to:
  /// **'Based on a book'**
  String get pickThemeBasedOnBook;

  /// No description provided for @pickThemeBasedOnComic.
  ///
  /// In en, this message translates to:
  /// **'Based on a comic'**
  String get pickThemeBasedOnComic;

  /// No description provided for @pickThemeBasedOnGame.
  ///
  /// In en, this message translates to:
  /// **'Based on a video game'**
  String get pickThemeBasedOnGame;

  /// No description provided for @pickThemeBasketball.
  ///
  /// In en, this message translates to:
  /// **'Basketball'**
  String get pickThemeBasketball;

  /// No description provided for @pickThemeBiography.
  ///
  /// In en, this message translates to:
  /// **'Biographies'**
  String get pickThemeBiography;

  /// No description provided for @pickThemeBodyHorror.
  ///
  /// In en, this message translates to:
  /// **'Body horror'**
  String get pickThemeBodyHorror;

  /// No description provided for @pickThemeBodyguard.
  ///
  /// In en, this message translates to:
  /// **'Bodyguards'**
  String get pickThemeBodyguard;

  /// No description provided for @pickThemeBountyHunter.
  ///
  /// In en, this message translates to:
  /// **'Bounty hunters'**
  String get pickThemeBountyHunter;

  /// No description provided for @pickThemeBuddyCop.
  ///
  /// In en, this message translates to:
  /// **'Buddy cops'**
  String get pickThemeBuddyCop;

  /// No description provided for @pickThemeBusiness.
  ///
  /// In en, this message translates to:
  /// **'Money and business'**
  String get pickThemeBusiness;

  /// No description provided for @pickThemeCat.
  ///
  /// In en, this message translates to:
  /// **'Cats'**
  String get pickThemeCat;

  /// No description provided for @pickThemeChess.
  ///
  /// In en, this message translates to:
  /// **'Chess'**
  String get pickThemeChess;

  /// No description provided for @pickThemeChosenOne.
  ///
  /// In en, this message translates to:
  /// **'Prophecies and chosen ones'**
  String get pickThemeChosenOne;

  /// No description provided for @pickThemeCloning.
  ///
  /// In en, this message translates to:
  /// **'Clones'**
  String get pickThemeCloning;

  /// No description provided for @pickThemeCreature.
  ///
  /// In en, this message translates to:
  /// **'Monsters'**
  String get pickThemeCreature;

  /// No description provided for @pickThemeCult.
  ///
  /// In en, this message translates to:
  /// **'Cults'**
  String get pickThemeCult;

  /// No description provided for @pickThemeCurse.
  ///
  /// In en, this message translates to:
  /// **'Curses'**
  String get pickThemeCurse;

  /// No description provided for @pickThemeDarkComedy.
  ///
  /// In en, this message translates to:
  /// **'Dark comedy'**
  String get pickThemeDarkComedy;

  /// No description provided for @pickThemeDarkFantasy.
  ///
  /// In en, this message translates to:
  /// **'Dark fantasy'**
  String get pickThemeDarkFantasy;

  /// No description provided for @pickThemeDetective.
  ///
  /// In en, this message translates to:
  /// **'Detectives'**
  String get pickThemeDetective;

  /// No description provided for @pickThemeDivorce.
  ///
  /// In en, this message translates to:
  /// **'Divorce'**
  String get pickThemeDivorce;

  /// No description provided for @pickThemeDog.
  ///
  /// In en, this message translates to:
  /// **'Dogs'**
  String get pickThemeDog;

  /// No description provided for @pickThemeDragon.
  ///
  /// In en, this message translates to:
  /// **'Dragons'**
  String get pickThemeDragon;

  /// No description provided for @pickThemeDysfunctionalFamily.
  ///
  /// In en, this message translates to:
  /// **'Dysfunctional families'**
  String get pickThemeDysfunctionalFamily;

  /// No description provided for @pickThemeEnemiesToLovers.
  ///
  /// In en, this message translates to:
  /// **'Enemies to lovers'**
  String get pickThemeEnemiesToLovers;

  /// No description provided for @pickThemeEvilDoll.
  ///
  /// In en, this message translates to:
  /// **'Killer dolls'**
  String get pickThemeEvilDoll;

  /// No description provided for @pickThemeExperiment.
  ///
  /// In en, this message translates to:
  /// **'Mad science'**
  String get pickThemeExperiment;

  /// No description provided for @pickThemeFakeRelationship.
  ///
  /// In en, this message translates to:
  /// **'Fake relationships'**
  String get pickThemeFakeRelationship;

  /// No description provided for @pickThemeFbi.
  ///
  /// In en, this message translates to:
  /// **'FBI'**
  String get pickThemeFbi;

  /// No description provided for @pickThemeFemaleLead.
  ///
  /// In en, this message translates to:
  /// **'Women in the lead'**
  String get pickThemeFemaleLead;

  /// No description provided for @pickThemeFirefighter.
  ///
  /// In en, this message translates to:
  /// **'Firefighters'**
  String get pickThemeFirefighter;

  /// No description provided for @pickThemeFirstLove.
  ///
  /// In en, this message translates to:
  /// **'First love'**
  String get pickThemeFirstLove;

  /// No description provided for @pickThemeFolkHorror.
  ///
  /// In en, this message translates to:
  /// **'Folk horror'**
  String get pickThemeFolkHorror;

  /// No description provided for @pickThemeForbiddenLove.
  ///
  /// In en, this message translates to:
  /// **'Forbidden love'**
  String get pickThemeForbiddenLove;

  /// No description provided for @pickThemeFriendship.
  ///
  /// In en, this message translates to:
  /// **'Friendship'**
  String get pickThemeFriendship;

  /// No description provided for @pickThemeFugitive.
  ///
  /// In en, this message translates to:
  /// **'On the run'**
  String get pickThemeFugitive;

  /// No description provided for @pickThemeGambling.
  ///
  /// In en, this message translates to:
  /// **'Casinos and gambling'**
  String get pickThemeGambling;

  /// No description provided for @pickThemeGiantRobot.
  ///
  /// In en, this message translates to:
  /// **'Giant robots'**
  String get pickThemeGiantRobot;

  /// No description provided for @pickThemeGolf.
  ///
  /// In en, this message translates to:
  /// **'Golf'**
  String get pickThemeGolf;

  /// No description provided for @pickThemeGothicHorror.
  ///
  /// In en, this message translates to:
  /// **'Gothic horror'**
  String get pickThemeGothicHorror;

  /// No description provided for @pickThemeHalloween.
  ///
  /// In en, this message translates to:
  /// **'Halloween'**
  String get pickThemeHalloween;

  /// No description provided for @pickThemeHighSchool.
  ///
  /// In en, this message translates to:
  /// **'High school'**
  String get pickThemeHighSchool;

  /// No description provided for @pickThemeHipHop.
  ///
  /// In en, this message translates to:
  /// **'Hip-hop'**
  String get pickThemeHipHop;

  /// No description provided for @pickThemeHolocaust.
  ///
  /// In en, this message translates to:
  /// **'The Holocaust'**
  String get pickThemeHolocaust;

  /// No description provided for @pickThemeHomeInvasion.
  ///
  /// In en, this message translates to:
  /// **'Home invasions'**
  String get pickThemeHomeInvasion;

  /// No description provided for @pickThemeHospital.
  ///
  /// In en, this message translates to:
  /// **'Doctors and hospitals'**
  String get pickThemeHospital;

  /// No description provided for @pickThemeIceHockey.
  ///
  /// In en, this message translates to:
  /// **'Ice hockey'**
  String get pickThemeIceHockey;

  /// No description provided for @pickThemeIceSkating.
  ///
  /// In en, this message translates to:
  /// **'Ice skating'**
  String get pickThemeIceSkating;

  /// No description provided for @pickThemeImmigrant.
  ///
  /// In en, this message translates to:
  /// **'Immigration'**
  String get pickThemeImmigrant;

  /// No description provided for @pickThemeImmortality.
  ///
  /// In en, this message translates to:
  /// **'Immortality'**
  String get pickThemeImmortality;

  /// No description provided for @pickThemeInfidelity.
  ///
  /// In en, this message translates to:
  /// **'Infidelity'**
  String get pickThemeInfidelity;

  /// No description provided for @pickThemeIsland.
  ///
  /// In en, this message translates to:
  /// **'Islands'**
  String get pickThemeIsland;

  /// No description provided for @pickThemeJungle.
  ///
  /// In en, this message translates to:
  /// **'Jungle adventures'**
  String get pickThemeJungle;

  /// No description provided for @pickThemeKidnapping.
  ///
  /// In en, this message translates to:
  /// **'Kidnappings and hostages'**
  String get pickThemeKidnapping;

  /// No description provided for @pickThemeLgbt.
  ///
  /// In en, this message translates to:
  /// **'LGBTQ+'**
  String get pickThemeLgbt;

  /// No description provided for @pickThemeLoveTriangle.
  ///
  /// In en, this message translates to:
  /// **'Love triangles'**
  String get pickThemeLoveTriangle;

  /// No description provided for @pickThemeMarriage.
  ///
  /// In en, this message translates to:
  /// **'Marriage'**
  String get pickThemeMarriage;

  /// No description provided for @pickThemeMemory.
  ///
  /// In en, this message translates to:
  /// **'Memory loss'**
  String get pickThemeMemory;

  /// No description provided for @pickThemeMentalIllness.
  ///
  /// In en, this message translates to:
  /// **'Mental illness'**
  String get pickThemeMentalIllness;

  /// No description provided for @pickThemeMercenary.
  ///
  /// In en, this message translates to:
  /// **'Mercenaries'**
  String get pickThemeMercenary;

  /// No description provided for @pickThemeMermaid.
  ///
  /// In en, this message translates to:
  /// **'Mermaids'**
  String get pickThemeMermaid;

  /// No description provided for @pickThemeMiniseries.
  ///
  /// In en, this message translates to:
  /// **'Miniseries'**
  String get pickThemeMiniseries;

  /// No description provided for @pickThemeMockumentary.
  ///
  /// In en, this message translates to:
  /// **'Mockumentaries'**
  String get pickThemeMockumentary;

  /// No description provided for @pickThemeMountain.
  ///
  /// In en, this message translates to:
  /// **'Mountain climbing'**
  String get pickThemeMountain;

  /// No description provided for @pickThemeMusical.
  ///
  /// In en, this message translates to:
  /// **'Musicals'**
  String get pickThemeMusical;

  /// No description provided for @pickThemeMutation.
  ///
  /// In en, this message translates to:
  /// **'Mutants'**
  String get pickThemeMutation;

  /// No description provided for @pickThemeNature.
  ///
  /// In en, this message translates to:
  /// **'Nature documentaries'**
  String get pickThemeNature;

  /// No description provided for @pickThemeNinja.
  ///
  /// In en, this message translates to:
  /// **'Ninjas'**
  String get pickThemeNinja;

  /// No description provided for @pickThemeNuclear.
  ///
  /// In en, this message translates to:
  /// **'Nuclear threat'**
  String get pickThemeNuclear;

  /// No description provided for @pickThemeOlympics.
  ///
  /// In en, this message translates to:
  /// **'Olympic Games'**
  String get pickThemeOlympics;

  /// No description provided for @pickThemeOrphan.
  ///
  /// In en, this message translates to:
  /// **'Orphans'**
  String get pickThemeOrphan;

  /// No description provided for @pickThemeParody.
  ///
  /// In en, this message translates to:
  /// **'Parodies'**
  String get pickThemeParody;

  /// No description provided for @pickThemePolice.
  ///
  /// In en, this message translates to:
  /// **'Police'**
  String get pickThemePolice;

  /// No description provided for @pickThemePolitics.
  ///
  /// In en, this message translates to:
  /// **'Politics'**
  String get pickThemePolitics;

  /// No description provided for @pickThemeRacism.
  ///
  /// In en, this message translates to:
  /// **'Racism'**
  String get pickThemeRacism;

  /// No description provided for @pickThemeReligion.
  ///
  /// In en, this message translates to:
  /// **'Faith and religion'**
  String get pickThemeReligion;

  /// No description provided for @pickThemeRevolution.
  ///
  /// In en, this message translates to:
  /// **'Revolutions and uprisings'**
  String get pickThemeRevolution;

  /// No description provided for @pickThemeRockBand.
  ///
  /// In en, this message translates to:
  /// **'Rock bands'**
  String get pickThemeRockBand;

  /// No description provided for @pickThemeRomcom.
  ///
  /// In en, this message translates to:
  /// **'Romantic comedies'**
  String get pickThemeRomcom;

  /// No description provided for @pickThemeRoyalty.
  ///
  /// In en, this message translates to:
  /// **'Kings and queens'**
  String get pickThemeRoyalty;

  /// No description provided for @pickThemeSatire.
  ///
  /// In en, this message translates to:
  /// **'Satire'**
  String get pickThemeSatire;

  /// No description provided for @pickThemeSea.
  ///
  /// In en, this message translates to:
  /// **'At sea'**
  String get pickThemeSea;

  /// No description provided for @pickThemeSecretSociety.
  ///
  /// In en, this message translates to:
  /// **'Secret societies'**
  String get pickThemeSecretSociety;

  /// No description provided for @pickThemeSilentFilm.
  ///
  /// In en, this message translates to:
  /// **'Silent films'**
  String get pickThemeSilentFilm;

  /// No description provided for @pickThemeSingleParent.
  ///
  /// In en, this message translates to:
  /// **'Single parents'**
  String get pickThemeSingleParent;

  /// No description provided for @pickThemeSitcom.
  ///
  /// In en, this message translates to:
  /// **'Sitcoms'**
  String get pickThemeSitcom;

  /// No description provided for @pickThemeSketchComedy.
  ///
  /// In en, this message translates to:
  /// **'Sketch comedy'**
  String get pickThemeSketchComedy;

  /// No description provided for @pickThemeSlapstick.
  ///
  /// In en, this message translates to:
  /// **'Slapstick'**
  String get pickThemeSlapstick;

  /// No description provided for @pickThemeSmallTown.
  ///
  /// In en, this message translates to:
  /// **'Small towns'**
  String get pickThemeSmallTown;

  /// No description provided for @pickThemeSoccer.
  ///
  /// In en, this message translates to:
  /// **'Soccer'**
  String get pickThemeSoccer;

  /// No description provided for @pickThemeSocialMedia.
  ///
  /// In en, this message translates to:
  /// **'Social media'**
  String get pickThemeSocialMedia;

  /// No description provided for @pickThemeSoldier.
  ///
  /// In en, this message translates to:
  /// **'Military'**
  String get pickThemeSoldier;

  /// No description provided for @pickThemeSpaceOpera.
  ///
  /// In en, this message translates to:
  /// **'Space opera'**
  String get pickThemeSpaceOpera;

  /// No description provided for @pickThemeStalker.
  ///
  /// In en, this message translates to:
  /// **'Stalkers'**
  String get pickThemeStalker;

  /// No description provided for @pickThemeStandUp.
  ///
  /// In en, this message translates to:
  /// **'Stand-up comedy'**
  String get pickThemeStandUp;

  /// No description provided for @pickThemeSteampunk.
  ///
  /// In en, this message translates to:
  /// **'Steampunk'**
  String get pickThemeSteampunk;

  /// No description provided for @pickThemeStopMotion.
  ///
  /// In en, this message translates to:
  /// **'Stop motion'**
  String get pickThemeStopMotion;

  /// No description provided for @pickThemeSubmarine.
  ///
  /// In en, this message translates to:
  /// **'Submarines'**
  String get pickThemeSubmarine;

  /// No description provided for @pickThemeSummer.
  ///
  /// In en, this message translates to:
  /// **'Summer'**
  String get pickThemeSummer;

  /// No description provided for @pickThemeSupernatural.
  ///
  /// In en, this message translates to:
  /// **'Supernatural'**
  String get pickThemeSupernatural;

  /// No description provided for @pickThemeSurfing.
  ///
  /// In en, this message translates to:
  /// **'Surfing'**
  String get pickThemeSurfing;

  /// No description provided for @pickThemeSurreal.
  ///
  /// In en, this message translates to:
  /// **'Surreal stories'**
  String get pickThemeSurreal;

  /// No description provided for @pickThemeSwordFight.
  ///
  /// In en, this message translates to:
  /// **'Sword fights'**
  String get pickThemeSwordFight;

  /// No description provided for @pickThemeTeacher.
  ///
  /// In en, this message translates to:
  /// **'Teachers'**
  String get pickThemeTeacher;

  /// No description provided for @pickThemeTeenDrama.
  ///
  /// In en, this message translates to:
  /// **'Teen drama'**
  String get pickThemeTeenDrama;

  /// No description provided for @pickThemeTelenovela.
  ///
  /// In en, this message translates to:
  /// **'Telenovelas'**
  String get pickThemeTelenovela;

  /// No description provided for @pickThemeTennis.
  ///
  /// In en, this message translates to:
  /// **'Tennis'**
  String get pickThemeTennis;

  /// No description provided for @pickThemeTerrorism.
  ///
  /// In en, this message translates to:
  /// **'Terrorism'**
  String get pickThemeTerrorism;

  /// No description provided for @pickThemeThanksgiving.
  ///
  /// In en, this message translates to:
  /// **'Thanksgiving'**
  String get pickThemeThanksgiving;

  /// No description provided for @pickThemeToys.
  ///
  /// In en, this message translates to:
  /// **'Toys'**
  String get pickThemeToys;

  /// No description provided for @pickThemeTrapped.
  ///
  /// In en, this message translates to:
  /// **'Trapped'**
  String get pickThemeTrapped;

  /// No description provided for @pickThemeTreasureHunt.
  ///
  /// In en, this message translates to:
  /// **'Treasure hunts'**
  String get pickThemeTreasureHunt;

  /// No description provided for @pickThemeTrueCrime.
  ///
  /// In en, this message translates to:
  /// **'True crime'**
  String get pickThemeTrueCrime;

  /// No description provided for @pickThemeTrueStory.
  ///
  /// In en, this message translates to:
  /// **'True stories'**
  String get pickThemeTrueStory;

  /// No description provided for @pickThemeTwins.
  ///
  /// In en, this message translates to:
  /// **'Twins'**
  String get pickThemeTwins;

  /// No description provided for @pickThemeValentinesDay.
  ///
  /// In en, this message translates to:
  /// **'Valentine’s Day'**
  String get pickThemeValentinesDay;

  /// No description provided for @pickThemeWedding.
  ///
  /// In en, this message translates to:
  /// **'Weddings'**
  String get pickThemeWedding;

  /// No description provided for @pickThemeWhodunit.
  ///
  /// In en, this message translates to:
  /// **'Murder mysteries'**
  String get pickThemeWhodunit;

  /// No description provided for @pickThemeWorkplace.
  ///
  /// In en, this message translates to:
  /// **'Workplace comedies'**
  String get pickThemeWorkplace;

  /// No description provided for @pickThemeWriter.
  ///
  /// In en, this message translates to:
  /// **'Writers'**
  String get pickThemeWriter;

  /// Title of a stream started with --play and no --title
  ///
  /// In en, this message translates to:
  /// **'Command-line stream'**
  String get commandLineStream;

  /// No description provided for @startupStarting.
  ///
  /// In en, this message translates to:
  /// **'Starting Phoenix Player…'**
  String get startupStarting;

  /// No description provided for @startupFailed.
  ///
  /// In en, this message translates to:
  /// **'Startup failed'**
  String get startupFailed;

  /// No description provided for @retry.
  ///
  /// In en, this message translates to:
  /// **'Retry'**
  String get retry;

  /// No description provided for @navHome.
  ///
  /// In en, this message translates to:
  /// **'Home'**
  String get navHome;

  /// No description provided for @navMovies.
  ///
  /// In en, this message translates to:
  /// **'Movies'**
  String get navMovies;

  /// No description provided for @navSeries.
  ///
  /// In en, this message translates to:
  /// **'Series'**
  String get navSeries;

  /// No description provided for @navFavorites.
  ///
  /// In en, this message translates to:
  /// **'Favorites'**
  String get navFavorites;

  /// No description provided for @navWatched.
  ///
  /// In en, this message translates to:
  /// **'Watched'**
  String get navWatched;

  /// No description provided for @shellShortcutsTooltip.
  ///
  /// In en, this message translates to:
  /// **'Keyboard shortcuts (?)'**
  String get shellShortcutsTooltip;

  /// No description provided for @shellDownloadsTooltip.
  ///
  /// In en, this message translates to:
  /// **'Downloads & magnet links'**
  String get shellDownloadsTooltip;

  /// Settings button tooltip; shortcut is the key combination, e.g. Ctrl+, or ⌘,
  ///
  /// In en, this message translates to:
  /// **'Settings ({shortcut})'**
  String shellSettingsTooltip(String shortcut);

  /// No description provided for @filters.
  ///
  /// In en, this message translates to:
  /// **'Filters'**
  String get filters;

  /// Filter option: no genre / every type
  ///
  /// In en, this message translates to:
  /// **'All'**
  String get filterAll;

  /// No description provided for @genre.
  ///
  /// In en, this message translates to:
  /// **'Genre'**
  String get genre;

  /// No description provided for @sortBy.
  ///
  /// In en, this message translates to:
  /// **'Sort by'**
  String get sortBy;

  /// No description provided for @sort.
  ///
  /// In en, this message translates to:
  /// **'Sort'**
  String get sort;

  /// No description provided for @searchTitlesHint.
  ///
  /// In en, this message translates to:
  /// **'Search titles…'**
  String get searchTitlesHint;

  /// No description provided for @clearSearch.
  ///
  /// In en, this message translates to:
  /// **'Clear search'**
  String get clearSearch;

  /// No description provided for @sortPopular.
  ///
  /// In en, this message translates to:
  /// **'Popular'**
  String get sortPopular;

  /// No description provided for @sortNewest.
  ///
  /// In en, this message translates to:
  /// **'Newest'**
  String get sortNewest;

  /// No description provided for @sortFeatured.
  ///
  /// In en, this message translates to:
  /// **'Featured'**
  String get sortFeatured;

  /// No description provided for @sortTopRated.
  ///
  /// In en, this message translates to:
  /// **'Top rated'**
  String get sortTopRated;

  /// Browse sort (TMDB): oldest releases first.
  ///
  /// In en, this message translates to:
  /// **'Oldest'**
  String get sortOldest;

  /// No description provided for @filterAllYears.
  ///
  /// In en, this message translates to:
  /// **'All years'**
  String get filterAllYears;

  /// Browse filter menu: which studio or TV network (TMDB mode).
  ///
  /// In en, this message translates to:
  /// **'Studio'**
  String get sortStudio;

  /// No description provided for @filterAllStudios.
  ///
  /// In en, this message translates to:
  /// **'All studios'**
  String get filterAllStudios;

  /// A decade in the browse year menu, e.g. 1980s.
  ///
  /// In en, this message translates to:
  /// **'{decade}s'**
  String browseDecade(String decade);

  /// No description provided for @sortYear.
  ///
  /// In en, this message translates to:
  /// **'Year'**
  String get sortYear;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Action'**
  String get genreAction;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Adventure'**
  String get genreAdventure;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Animation'**
  String get genreAnimation;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Biography'**
  String get genreBiography;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Comedy'**
  String get genreComedy;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Crime'**
  String get genreCrime;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Documentary'**
  String get genreDocumentary;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Drama'**
  String get genreDrama;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Family'**
  String get genreFamily;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Fantasy'**
  String get genreFantasy;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'History'**
  String get genreHistory;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Horror'**
  String get genreHorror;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Mystery'**
  String get genreMystery;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Romance'**
  String get genreRomance;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Sci-Fi'**
  String get genreSciFi;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Sport'**
  String get genreSport;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Thriller'**
  String get genreThriller;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'War'**
  String get genreWar;

  /// Catalog genre name
  ///
  /// In en, this message translates to:
  /// **'Western'**
  String get genreWestern;

  /// Genre name (TMDB genre).
  ///
  /// In en, this message translates to:
  /// **'Music'**
  String get genreMusic;

  /// Genre name (TMDB genre).
  ///
  /// In en, this message translates to:
  /// **'TV Movie'**
  String get genreTvMovie;

  /// Genre name (TMDB genre).
  ///
  /// In en, this message translates to:
  /// **'Kids'**
  String get genreKids;

  /// Genre name (TMDB genre).
  ///
  /// In en, this message translates to:
  /// **'News'**
  String get genreNews;

  /// Genre name (TMDB genre).
  ///
  /// In en, this message translates to:
  /// **'Politics'**
  String get genrePolitics;

  /// Genre name (TMDB genre).
  ///
  /// In en, this message translates to:
  /// **'Reality'**
  String get genreReality;

  /// Genre name (TMDB genre).
  ///
  /// In en, this message translates to:
  /// **'Soap'**
  String get genreSoap;

  /// Genre name (TMDB genre).
  ///
  /// In en, this message translates to:
  /// **'Talk'**
  String get genreTalk;

  /// No description provided for @couldNotLoadTitle.
  ///
  /// In en, this message translates to:
  /// **'Could not load {title}: {error}'**
  String couldNotLoadTitle(String title, String error);

  /// No description provided for @searchHeading.
  ///
  /// In en, this message translates to:
  /// **'Search: \"{query}\"'**
  String searchHeading(String query);

  /// No description provided for @nothingFound.
  ///
  /// In en, this message translates to:
  /// **'Nothing found'**
  String get nothingFound;

  /// No description provided for @seasonCount.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 season} other{{count} seasons}}'**
  String seasonCount(int count);

  /// No description provided for @librarySortRecent.
  ///
  /// In en, this message translates to:
  /// **'Recently added'**
  String get librarySortRecent;

  /// No description provided for @librarySortTitle.
  ///
  /// In en, this message translates to:
  /// **'Title A–Z'**
  String get librarySortTitle;

  /// No description provided for @librarySortRating.
  ///
  /// In en, this message translates to:
  /// **'Highest rated'**
  String get librarySortRating;

  /// No description provided for @libraryEmptyWatched.
  ///
  /// In en, this message translates to:
  /// **'No watched titles yet'**
  String get libraryEmptyWatched;

  /// No description provided for @libraryEmptyFavorites.
  ///
  /// In en, this message translates to:
  /// **'No favorites yet'**
  String get libraryEmptyFavorites;

  /// No description provided for @libraryEmptyWatchedHint.
  ///
  /// In en, this message translates to:
  /// **'Mark any movie or series as watched to track your history.'**
  String get libraryEmptyWatchedHint;

  /// No description provided for @libraryEmptyFavoritesHint.
  ///
  /// In en, this message translates to:
  /// **'Add any movie or series to Favorites to keep it in your library.'**
  String get libraryEmptyFavoritesHint;

  /// No description provided for @library.
  ///
  /// In en, this message translates to:
  /// **'Library'**
  String get library;

  /// No description provided for @filterAllCount.
  ///
  /// In en, this message translates to:
  /// **'All ({count})'**
  String filterAllCount(int count);

  /// No description provided for @filterMoviesCount.
  ///
  /// In en, this message translates to:
  /// **'Movies ({count})'**
  String filterMoviesCount(int count);

  /// No description provided for @filterSeriesCount.
  ///
  /// In en, this message translates to:
  /// **'Series ({count})'**
  String filterSeriesCount(int count);

  /// No description provided for @sortLibrary.
  ///
  /// In en, this message translates to:
  /// **'Sort library'**
  String get sortLibrary;

  /// TV filters of Favorites and Watched: all titles, movies or series.
  ///
  /// In en, this message translates to:
  /// **'Type'**
  String get libraryType;

  /// No description provided for @sortValue.
  ///
  /// In en, this message translates to:
  /// **'Sort: {value}'**
  String sortValue(String value);

  /// No description provided for @libraryNoMoviesIn.
  ///
  /// In en, this message translates to:
  /// **'No movies in {library} yet.'**
  String libraryNoMoviesIn(String library);

  /// No description provided for @libraryNoSeriesIn.
  ///
  /// In en, this message translates to:
  /// **'No series in {library} yet.'**
  String libraryNoSeriesIn(String library);

  /// No description provided for @searchMoviesHint.
  ///
  /// In en, this message translates to:
  /// **'Search movies'**
  String get searchMoviesHint;

  /// No description provided for @searchSeriesHint.
  ///
  /// In en, this message translates to:
  /// **'Search series'**
  String get searchSeriesHint;

  /// No description provided for @nothingFoundHint.
  ///
  /// In en, this message translates to:
  /// **'Try another search or genre.'**
  String get nothingFoundHint;

  /// No description provided for @mobileLibraryEmptyWatchedHint.
  ///
  /// In en, this message translates to:
  /// **'Titles you finish, or mark with the eye button, show up here.'**
  String get mobileLibraryEmptyWatchedHint;

  /// No description provided for @mobileLibraryEmptyFavoritesHint.
  ///
  /// In en, this message translates to:
  /// **'Tap the heart on a movie or series to keep it here.'**
  String get mobileLibraryEmptyFavoritesHint;

  /// No description provided for @runtimeMinutes.
  ///
  /// In en, this message translates to:
  /// **'{minutes} min'**
  String runtimeMinutes(int minutes);

  /// No description provided for @director.
  ///
  /// In en, this message translates to:
  /// **'Director'**
  String get director;

  /// No description provided for @findingStreams.
  ///
  /// In en, this message translates to:
  /// **'Finding streams…'**
  String get findingStreams;

  /// No description provided for @resumeAt.
  ///
  /// In en, this message translates to:
  /// **'Resume ({time})'**
  String resumeAt(String time);

  /// No description provided for @watchNow.
  ///
  /// In en, this message translates to:
  /// **'Watch now'**
  String get watchNow;

  /// No description provided for @startOver.
  ///
  /// In en, this message translates to:
  /// **'Start over'**
  String get startOver;

  /// No description provided for @download.
  ///
  /// In en, this message translates to:
  /// **'Download'**
  String get download;

  /// No description provided for @trailer.
  ///
  /// In en, this message translates to:
  /// **'Trailer'**
  String get trailer;

  /// No description provided for @inFavorites.
  ///
  /// In en, this message translates to:
  /// **'In Favorites'**
  String get inFavorites;

  /// No description provided for @addToFavorites.
  ///
  /// In en, this message translates to:
  /// **'Add to Favorites'**
  String get addToFavorites;

  /// State: this title was watched
  ///
  /// In en, this message translates to:
  /// **'Watched'**
  String get watched;

  /// No description provided for @markWatched.
  ///
  /// In en, this message translates to:
  /// **'Mark watched'**
  String get markWatched;

  /// No description provided for @markUnwatched.
  ///
  /// In en, this message translates to:
  /// **'Mark unwatched'**
  String get markUnwatched;

  /// No description provided for @removeFavorite.
  ///
  /// In en, this message translates to:
  /// **'Remove favorite'**
  String get removeFavorite;

  /// No description provided for @back.
  ///
  /// In en, this message translates to:
  /// **'Back'**
  String get back;

  /// No description provided for @windowMinimize.
  ///
  /// In en, this message translates to:
  /// **'Minimize'**
  String get windowMinimize;

  /// Window button: un-maximize
  ///
  /// In en, this message translates to:
  /// **'Restore'**
  String get windowRestore;

  /// No description provided for @windowMaximize.
  ///
  /// In en, this message translates to:
  /// **'Maximize'**
  String get windowMaximize;

  /// No description provided for @close.
  ///
  /// In en, this message translates to:
  /// **'Close'**
  String get close;

  /// No description provided for @choosePlayerTooltip.
  ///
  /// In en, this message translates to:
  /// **'Choose player (Built-in / VLC / mpv)'**
  String get choosePlayerTooltip;

  /// No description provided for @playbackEngine.
  ///
  /// In en, this message translates to:
  /// **'Playback engine'**
  String get playbackEngine;

  /// No description provided for @builtInPlayer.
  ///
  /// In en, this message translates to:
  /// **'Built-in player (libmpv)'**
  String get builtInPlayer;

  /// No description provided for @noExternalPlayers.
  ///
  /// In en, this message translates to:
  /// **'No external players (VLC / mpv) detected'**
  String get noExternalPlayers;

  /// No description provided for @loadErrorTitle.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t load this'**
  String get loadErrorTitle;

  /// No description provided for @loadErrorMessage.
  ///
  /// In en, this message translates to:
  /// **'Check your internet connection and try again.'**
  String get loadErrorMessage;

  /// No description provided for @metadataSourceDownTitle.
  ///
  /// In en, this message translates to:
  /// **'Metadata source is not responding'**
  String get metadataSourceDownTitle;

  /// No description provided for @metadataSourceDownCinemeta.
  ///
  /// In en, this message translates to:
  /// **'Cinemeta isn\'t answering, so there are no titles to show. Check your internet connection and try again, or choose another metadata source.'**
  String get metadataSourceDownCinemeta;

  /// No description provided for @metadataSourceDownTmdb.
  ///
  /// In en, this message translates to:
  /// **'Neither TMDB nor Cinemeta is answering, so there are no titles to show. Check your internet connection and try again.'**
  String get metadataSourceDownTmdb;

  /// No description provided for @metadataSourceDownUseTmdb.
  ///
  /// In en, this message translates to:
  /// **'Use TMDB'**
  String get metadataSourceDownUseTmdb;

  /// No description provided for @metadataSourceDownSettings.
  ///
  /// In en, this message translates to:
  /// **'Metadata source settings'**
  String get metadataSourceDownSettings;

  /// No description provided for @castKindDlna.
  ///
  /// In en, this message translates to:
  /// **'DLNA / Smart TV'**
  String get castKindDlna;

  /// No description provided for @castToTv.
  ///
  /// In en, this message translates to:
  /// **'Cast to TV'**
  String get castToTv;

  /// No description provided for @rescanNetwork.
  ///
  /// In en, this message translates to:
  /// **'Rescan network'**
  String get rescanNetwork;

  /// No description provided for @castScanning.
  ///
  /// In en, this message translates to:
  /// **'Scanning Wi-Fi for Chromecasts and DLNA Smart TVs…'**
  String get castScanning;

  /// No description provided for @castNoneFound.
  ///
  /// In en, this message translates to:
  /// **'No Cast TVs or Chromecasts found'**
  String get castNoneFound;

  /// No description provided for @castNoneFoundHint.
  ///
  /// In en, this message translates to:
  /// **'Make sure your Chromecast or DLNA Smart TV is powered on and connected to the same local network.'**
  String get castNoneFoundHint;

  /// No description provided for @addingToDownloads.
  ///
  /// In en, this message translates to:
  /// **'Adding to Downloads…'**
  String get addingToDownloads;

  /// Used when a download has no name
  ///
  /// In en, this message translates to:
  /// **'torrent'**
  String get torrentFallbackName;

  /// No description provided for @downloadingName.
  ///
  /// In en, this message translates to:
  /// **'Downloading \"{name}\"'**
  String downloadingName(String name);

  /// No description provided for @downloads.
  ///
  /// In en, this message translates to:
  /// **'Downloads'**
  String get downloads;

  /// No description provided for @couldNotStartDownload.
  ///
  /// In en, this message translates to:
  /// **'Could not start download: {error}'**
  String couldNotStartDownload(String error);

  /// No description provided for @starring.
  ///
  /// In en, this message translates to:
  /// **'Starring'**
  String get starring;

  /// No description provided for @openOnImdb.
  ///
  /// In en, this message translates to:
  /// **'Open on IMDb ({id})'**
  String openOnImdb(String id);

  /// No description provided for @sourcesEyebrow.
  ///
  /// In en, this message translates to:
  /// **'Streams · resumable first, then by peers'**
  String get sourcesEyebrow;

  /// No description provided for @availableSources.
  ///
  /// In en, this message translates to:
  /// **'Available sources ({count})'**
  String availableSources(int count);

  /// No description provided for @searchingProviders.
  ///
  /// In en, this message translates to:
  /// **'Searching configured providers…'**
  String get searchingProviders;

  /// No description provided for @searchingTorrentProviders.
  ///
  /// In en, this message translates to:
  /// **'Searching configured torrent providers…'**
  String get searchingTorrentProviders;

  /// No description provided for @noSourcesConfigured.
  ///
  /// In en, this message translates to:
  /// **'No stream sources configured yet'**
  String get noSourcesConfigured;

  /// No description provided for @noSourcesConfiguredHint.
  ///
  /// In en, this message translates to:
  /// **'Add a Stremio addon in Settings, or drag a .torrent file onto the window.'**
  String get noSourcesConfiguredHint;

  /// No description provided for @configureSources.
  ///
  /// In en, this message translates to:
  /// **'Configure sources'**
  String get configureSources;

  /// No description provided for @noSourcesFoundCooling.
  ///
  /// In en, this message translates to:
  /// **'No torrent sources found yet for this title. Rate-limited or cooling down: {hosts}. Try again shortly, use a VPN, or add another provider in Settings.'**
  String noSourcesFoundCooling(String hosts);

  /// No description provided for @noSourcesFound.
  ///
  /// In en, this message translates to:
  /// **'No torrent sources found yet for this title.'**
  String get noSourcesFound;

  /// No description provided for @noSourcesFoundWebOnly.
  ///
  /// In en, this message translates to:
  /// **'No torrent sources found for this title. {addons} sent only web links (debrid or HTTP streams), which this app doesn’t play. Set that addon up to list torrents, or add another one in Settings.'**
  String noSourcesFoundWebOnly(String addons);

  /// Badge: torrent already on disk
  ///
  /// In en, this message translates to:
  /// **'Cached'**
  String get cachedBadge;

  /// No description provided for @selectedBadge.
  ///
  /// In en, this message translates to:
  /// **'Selected'**
  String get selectedBadge;

  /// No description provided for @seedCount.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 seed} other{{count} seeds}}'**
  String seedCount(int count);

  /// No description provided for @magnetCopied.
  ///
  /// In en, this message translates to:
  /// **'Magnet copied'**
  String get magnetCopied;

  /// No description provided for @copyMagnet.
  ///
  /// In en, this message translates to:
  /// **'Copy magnet link'**
  String get copyMagnet;

  /// No description provided for @similarTitles.
  ///
  /// In en, this message translates to:
  /// **'Similar titles'**
  String get similarTitles;

  /// No description provided for @moreLikeThis.
  ///
  /// In en, this message translates to:
  /// **'More like this'**
  String get moreLikeThis;

  /// Movie page section with the other films of its series (TMDB), above its name.
  ///
  /// In en, this message translates to:
  /// **'Collection'**
  String get movieCollection;

  /// Phone/TV movie page row of the other films of its series, e.g. Dune collection.
  ///
  /// In en, this message translates to:
  /// **'{name} collection'**
  String movieCollectionTitle(String name);

  /// No description provided for @resumeEpisodeAt.
  ///
  /// In en, this message translates to:
  /// **'Resume {code} ({time})'**
  String resumeEpisodeAt(String code, String time);

  /// No description provided for @playEpisode.
  ///
  /// In en, this message translates to:
  /// **'Play {code}'**
  String playEpisode(String code);

  /// No description provided for @creator.
  ///
  /// In en, this message translates to:
  /// **'Creator'**
  String get creator;

  /// No description provided for @noEpisodesYet.
  ///
  /// In en, this message translates to:
  /// **'No episodes yet'**
  String get noEpisodesYet;

  /// No description provided for @episodesEyebrow.
  ///
  /// In en, this message translates to:
  /// **'Episodes · {count}'**
  String episodesEyebrow(int count);

  /// No description provided for @episodesEyebrowWatched.
  ///
  /// In en, this message translates to:
  /// **'Episodes · {count}  ·  {watched} watched'**
  String episodesEyebrowWatched(int count, int watched);

  /// Season 0 of a show
  ///
  /// In en, this message translates to:
  /// **'Specials'**
  String get specials;

  /// No description provided for @seasonNumber.
  ///
  /// In en, this message translates to:
  /// **'Season {number}'**
  String seasonNumber(int number);

  /// No description provided for @markSeasonWatched.
  ///
  /// In en, this message translates to:
  /// **'Mark season watched'**
  String get markSeasonWatched;

  /// No description provided for @airedOn.
  ///
  /// In en, this message translates to:
  /// **'Aired {date}'**
  String airedOn(String date);

  /// No description provided for @episodeNumber.
  ///
  /// In en, this message translates to:
  /// **'Episode {number}'**
  String episodeNumber(int number);

  /// No description provided for @noEpisodeOverview.
  ///
  /// In en, this message translates to:
  /// **'No episode overview available.'**
  String get noEpisodeOverview;

  /// No description provided for @markEpisodeUnwatched.
  ///
  /// In en, this message translates to:
  /// **'Mark episode unwatched'**
  String get markEpisodeUnwatched;

  /// No description provided for @markEpisodeWatched.
  ///
  /// In en, this message translates to:
  /// **'Mark episode watched'**
  String get markEpisodeWatched;

  /// No description provided for @showStatusEnded.
  ///
  /// In en, this message translates to:
  /// **'Ended'**
  String get showStatusEnded;

  /// No description provided for @showStatusContinuing.
  ///
  /// In en, this message translates to:
  /// **'Continuing'**
  String get showStatusContinuing;

  /// No description provided for @showStatusCanceled.
  ///
  /// In en, this message translates to:
  /// **'Canceled'**
  String get showStatusCanceled;

  /// No description provided for @showStatusInProduction.
  ///
  /// In en, this message translates to:
  /// **'In production'**
  String get showStatusInProduction;

  /// No description provided for @homeKickerFeatured.
  ///
  /// In en, this message translates to:
  /// **'Featured'**
  String get homeKickerFeatured;

  /// No description provided for @homeSpotlight.
  ///
  /// In en, this message translates to:
  /// **'Spotlight'**
  String get homeSpotlight;

  /// No description provided for @homeSpotlightCount.
  ///
  /// In en, this message translates to:
  /// **'{count} trending'**
  String homeSpotlightCount(int count);

  /// No description provided for @homeKickerOnAir.
  ///
  /// In en, this message translates to:
  /// **'On air'**
  String get homeKickerOnAir;

  /// No description provided for @homeTrendingSeries.
  ///
  /// In en, this message translates to:
  /// **'Trending series'**
  String get homeTrendingSeries;

  /// No description provided for @homeKickerForYou.
  ///
  /// In en, this message translates to:
  /// **'For you'**
  String get homeKickerForYou;

  /// No description provided for @homeTopPicks.
  ///
  /// In en, this message translates to:
  /// **'Top picks for you'**
  String get homeTopPicks;

  /// No description provided for @homeLearningLibrary.
  ///
  /// In en, this message translates to:
  /// **'Learning your library: {known} of {total}'**
  String homeLearningLibrary(int known, int total);

  /// No description provided for @homeKickerJustReleased.
  ///
  /// In en, this message translates to:
  /// **'Just released'**
  String get homeKickerJustReleased;

  /// No description provided for @homeNewReleases.
  ///
  /// In en, this message translates to:
  /// **'New releases'**
  String get homeNewReleases;

  /// No description provided for @becauseYouWatched.
  ///
  /// In en, this message translates to:
  /// **'Because you watched {title}'**
  String becauseYouWatched(String title);

  /// Short recommendation reason under a narrow poster card: close match to a watched or favorited title (the full sentence shows on hover)
  ///
  /// In en, this message translates to:
  /// **'Like {title}'**
  String pickLike(String title);

  /// Recommendation reason: close match to a favorited (unwatched) title
  ///
  /// In en, this message translates to:
  /// **'Because you liked {title}'**
  String becauseYouLiked(String title);

  /// No description provided for @homeSeriesForYou.
  ///
  /// In en, this message translates to:
  /// **'Series picked for you'**
  String get homeSeriesForYou;

  /// No description provided for @homeKickerAllTimeGreats.
  ///
  /// In en, this message translates to:
  /// **'All-time greats'**
  String get homeKickerAllTimeGreats;

  /// No description provided for @homeTopRated.
  ///
  /// In en, this message translates to:
  /// **'Top rated on IMDb'**
  String get homeTopRated;

  /// Home row of well-voted titles when ratings come from TMDB (no source named).
  ///
  /// In en, this message translates to:
  /// **'Top rated'**
  String get homeTopRatedTmdb;

  /// No description provided for @homeKickerRediscover.
  ///
  /// In en, this message translates to:
  /// **'From your favorites'**
  String get homeKickerRediscover;

  /// No description provided for @homeRediscover.
  ///
  /// In en, this message translates to:
  /// **'Rediscover'**
  String get homeRediscover;

  /// No description provided for @homeKickerNewEpisodes.
  ///
  /// In en, this message translates to:
  /// **'From the shows you follow'**
  String get homeKickerNewEpisodes;

  /// Home row: the next episode to watch of followed shows once a new one is out.
  ///
  /// In en, this message translates to:
  /// **'New episodes'**
  String get homeNewEpisodes;

  /// On a New episodes card after the episode code: how many more unwatched episodes are out.
  ///
  /// In en, this message translates to:
  /// **'+{count} more'**
  String homeNewEpisodesMore(int count);

  /// On a New episodes card for a favorite series not started yet: a new season premiered.
  ///
  /// In en, this message translates to:
  /// **'Season {season} out now'**
  String homeNewEpisodesSeasonOut(int season);

  /// Series page: when the next scheduled episode airs.
  ///
  /// In en, this message translates to:
  /// **'Next episode: {date}'**
  String showNextEpisode(String date);

  /// No description provided for @hideNewEpisodes.
  ///
  /// In en, this message translates to:
  /// **'Hide new episodes'**
  String get hideNewEpisodes;

  /// No description provided for @showNewEpisodes.
  ///
  /// In en, this message translates to:
  /// **'Show new episodes'**
  String get showNewEpisodes;

  /// No description provided for @homeHiddenGems.
  ///
  /// In en, this message translates to:
  /// **'Hidden gems'**
  String get homeHiddenGems;

  /// No description provided for @homeKickerHiddenGems.
  ///
  /// In en, this message translates to:
  /// **'Well rated, little known'**
  String get homeKickerHiddenGems;

  /// Under a Rediscover card: when the title was added to favorites (month and year).
  ///
  /// In en, this message translates to:
  /// **'Saved {date}'**
  String homeRediscoverSaved(String date);

  /// No description provided for @homeNumberOneTrending.
  ///
  /// In en, this message translates to:
  /// **'#1 trending'**
  String get homeNumberOneTrending;

  /// No description provided for @homeKickerCharts.
  ///
  /// In en, this message translates to:
  /// **'Charts'**
  String get homeKickerCharts;

  /// No description provided for @homeTopTen.
  ///
  /// In en, this message translates to:
  /// **'Top 10 right now'**
  String get homeTopTen;

  /// No description provided for @homeKickerResume.
  ///
  /// In en, this message translates to:
  /// **'Resume'**
  String get homeKickerResume;

  /// No description provided for @homeContinueWatching.
  ///
  /// In en, this message translates to:
  /// **'Continue watching'**
  String get homeContinueWatching;

  /// No description provided for @openDetailsTooltip.
  ///
  /// In en, this message translates to:
  /// **'Open details & torrents'**
  String get openDetailsTooltip;

  /// No description provided for @removeFromContinueWatching.
  ///
  /// In en, this message translates to:
  /// **'Remove from Continue watching'**
  String get removeFromContinueWatching;

  /// Recommendation reason: by this director/creator
  ///
  /// In en, this message translates to:
  /// **'From {name}'**
  String reasonFrom(String name);

  /// Recommendation reason: stars this actor
  ///
  /// In en, this message translates to:
  /// **'With {name}'**
  String reasonStarring(String name);

  /// No description provided for @settings.
  ///
  /// In en, this message translates to:
  /// **'Settings'**
  String get settings;

  /// No description provided for @resume.
  ///
  /// In en, this message translates to:
  /// **'Resume'**
  String get resume;

  /// No description provided for @details.
  ///
  /// In en, this message translates to:
  /// **'Details'**
  String get details;

  /// No description provided for @noStreamsFound.
  ///
  /// In en, this message translates to:
  /// **'No streams found'**
  String get noStreamsFound;

  /// No description provided for @resumeTime.
  ///
  /// In en, this message translates to:
  /// **'Resume {time}'**
  String resumeTime(String time);

  /// No description provided for @watchNowQuality.
  ///
  /// In en, this message translates to:
  /// **'Watch now · {quality}'**
  String watchNowQuality(String quality);

  /// No description provided for @couldNotLoadSeries.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t load this series.'**
  String get couldNotLoadSeries;

  /// No description provided for @resumeEpisode.
  ///
  /// In en, this message translates to:
  /// **'Resume {code}'**
  String resumeEpisode(String code);

  /// No description provided for @episodes.
  ///
  /// In en, this message translates to:
  /// **'Episodes'**
  String get episodes;

  /// No description provided for @noEpisodesThisSeason.
  ///
  /// In en, this message translates to:
  /// **'No episodes listed for this season yet.'**
  String get noEpisodesThisSeason;

  /// No description provided for @playEpisodeQuality.
  ///
  /// In en, this message translates to:
  /// **'Play {code} · {quality}'**
  String playEpisodeQuality(String code, String quality);

  /// No description provided for @sources.
  ///
  /// In en, this message translates to:
  /// **'Sources'**
  String get sources;

  /// No description provided for @noSourcesConfiguredMobileHint.
  ///
  /// In en, this message translates to:
  /// **'Add a Stremio addon in Settings.'**
  String get noSourcesConfiguredMobileHint;

  /// No description provided for @noTorrentsCooling.
  ///
  /// In en, this message translates to:
  /// **'No torrents found yet. Rate-limited or cooling down: {hosts}.'**
  String noTorrentsCooling(String hosts);

  /// No description provided for @noTorrentsFound.
  ///
  /// In en, this message translates to:
  /// **'No torrents found for this title yet.'**
  String get noTorrentsFound;

  /// No description provided for @noTorrentsWebOnly.
  ///
  /// In en, this message translates to:
  /// **'No torrents found. {addons} sent only web links (debrid or HTTP), which this app doesn’t play.'**
  String noTorrentsWebOnly(String addons);

  /// No description provided for @showAllSources.
  ///
  /// In en, this message translates to:
  /// **'Show all {count} sources'**
  String showAllSources(int count);

  /// No description provided for @peerCount.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 peer} other{{count} peers}}'**
  String peerCount(int count);

  /// Resume position, e.g. "at 12:30"
  ///
  /// In en, this message translates to:
  /// **'at {time}'**
  String atTime(String time);

  /// File dialog filter name
  ///
  /// In en, this message translates to:
  /// **'Torrent files'**
  String get torrentFilesType;

  /// No description provided for @couldNotOpenFileDialog.
  ///
  /// In en, this message translates to:
  /// **'Could not open file dialog: {error}'**
  String couldNotOpenFileDialog(String error);

  /// No description provided for @customStream.
  ///
  /// In en, this message translates to:
  /// **'Custom stream'**
  String get customStream;

  /// No description provided for @queuedForDownload.
  ///
  /// In en, this message translates to:
  /// **'Queued \"{name}\" for download'**
  String queuedForDownload(String name);

  /// No description provided for @downloadFailed.
  ///
  /// In en, this message translates to:
  /// **'Download failed: {error}'**
  String downloadFailed(String error);

  /// No description provided for @downloadsTitle.
  ///
  /// In en, this message translates to:
  /// **'Downloads & custom torrents'**
  String get downloadsTitle;

  /// No description provided for @streamMagnetOrTorrent.
  ///
  /// In en, this message translates to:
  /// **'Stream magnet or .torrent file'**
  String get streamMagnetOrTorrent;

  /// No description provided for @magnetInputHint.
  ///
  /// In en, this message translates to:
  /// **'Paste a magnet:? link or full path to a .torrent file…'**
  String get magnetInputHint;

  /// No description provided for @browseTorrent.
  ///
  /// In en, this message translates to:
  /// **'Browse .torrent'**
  String get browseTorrent;

  /// No description provided for @resolving.
  ///
  /// In en, this message translates to:
  /// **'Resolving…'**
  String get resolving;

  /// No description provided for @inspectFiles.
  ///
  /// In en, this message translates to:
  /// **'Inspect files'**
  String get inspectFiles;

  /// No description provided for @streamNow.
  ///
  /// In en, this message translates to:
  /// **'Stream now'**
  String get streamNow;

  /// No description provided for @dropTip.
  ///
  /// In en, this message translates to:
  /// **'Tip: drag a .torrent file or a magnet link from your browser anywhere onto the window to inspect and stream it.'**
  String get dropTip;

  /// No description provided for @filesInTorrent.
  ///
  /// In en, this message translates to:
  /// **'Files in torrent'**
  String get filesInTorrent;

  /// No description provided for @fileCount.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 file} other{{count} files}}'**
  String fileCount(int count);

  /// No description provided for @play.
  ///
  /// In en, this message translates to:
  /// **'Play'**
  String get play;

  /// No description provided for @activeDownloads.
  ///
  /// In en, this message translates to:
  /// **'Active downloads ({count})'**
  String activeDownloads(int count);

  /// No description provided for @openCacheFolder.
  ///
  /// In en, this message translates to:
  /// **'Open cache folder'**
  String get openCacheFolder;

  /// No description provided for @noActiveTorrents.
  ///
  /// In en, this message translates to:
  /// **'No active torrents in the session'**
  String get noActiveTorrents;

  /// No description provided for @noActiveTorrentsHint.
  ///
  /// In en, this message translates to:
  /// **'Streams stay here while playing or when \"Keep downloaded files\" is enabled in Settings.'**
  String get noActiveTorrentsHint;

  /// No description provided for @pause.
  ///
  /// In en, this message translates to:
  /// **'Pause'**
  String get pause;

  /// No description provided for @removeKeepFiles.
  ///
  /// In en, this message translates to:
  /// **'Remove from list (keep files)'**
  String get removeKeepFiles;

  /// No description provided for @deleteTorrentAndFiles.
  ///
  /// In en, this message translates to:
  /// **'Delete torrent and files'**
  String get deleteTorrentAndFiles;

  /// No description provided for @peersLiveSeen.
  ///
  /// In en, this message translates to:
  /// **'{live}/{seen} peers'**
  String peersLiveSeen(int live, int seen);

  /// Short state badge, keep it short and upper case
  ///
  /// In en, this message translates to:
  /// **'LIVE'**
  String get torrentStateLive;

  /// Short state badge
  ///
  /// In en, this message translates to:
  /// **'PAUSED'**
  String get torrentStatePaused;

  /// Short state badge
  ///
  /// In en, this message translates to:
  /// **'ERROR'**
  String get torrentStateError;

  /// Short state badge: starting up
  ///
  /// In en, this message translates to:
  /// **'INIT'**
  String get torrentStateInit;

  /// No description provided for @dropSubtitleNeedsVideo.
  ///
  /// In en, this message translates to:
  /// **'Start a video first, then drop a subtitle file (.srt, .vtt, .ass) onto the player.'**
  String get dropSubtitleNeedsVideo;

  /// No description provided for @dropUnsupported.
  ///
  /// In en, this message translates to:
  /// **'Drop a .torrent file or a magnet link to open it, or a subtitle file while watching.'**
  String get dropUnsupported;

  /// No description provided for @dropTorrentOrSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Drop a .torrent, magnet link or subtitle file'**
  String get dropTorrentOrSubtitle;

  /// No description provided for @dropTorrentToOpen.
  ///
  /// In en, this message translates to:
  /// **'Drop a .torrent file or magnet link to open'**
  String get dropTorrentToOpen;

  /// No description provided for @dropTorrentOrSubtitleHint.
  ///
  /// In en, this message translates to:
  /// **'Subtitles (.srt, .vtt, .ass) load straight into the player; .torrent files and magnet links open in Downloads.'**
  String get dropTorrentOrSubtitleHint;

  /// No description provided for @dropTorrentToOpenHint.
  ///
  /// In en, this message translates to:
  /// **'Files inside the torrent will open in Downloads ready to stream.'**
  String get dropTorrentToOpenHint;

  /// Name of the mouse back button
  ///
  /// In en, this message translates to:
  /// **'Mouse Back'**
  String get keyMouseBack;

  /// Keyboard key name
  ///
  /// In en, this message translates to:
  /// **'Ctrl'**
  String get keyCtrl;

  /// Keyboard key name
  ///
  /// In en, this message translates to:
  /// **'Space'**
  String get keySpace;

  /// Keyboard key name
  ///
  /// In en, this message translates to:
  /// **'Shift'**
  String get keyShift;

  /// No description provided for @keyDragDrop.
  ///
  /// In en, this message translates to:
  /// **'Drag & drop'**
  String get keyDragDrop;

  /// No description provided for @shortcutBack.
  ///
  /// In en, this message translates to:
  /// **'Go back or close panel / dialog'**
  String get shortcutBack;

  /// No description provided for @shortcutMouseBack.
  ///
  /// In en, this message translates to:
  /// **'Navigate back to previous screen'**
  String get shortcutMouseBack;

  /// No description provided for @shortcutSearch.
  ///
  /// In en, this message translates to:
  /// **'Search'**
  String get shortcutSearch;

  /// No description provided for @shortcutSettings.
  ///
  /// In en, this message translates to:
  /// **'Open Settings'**
  String get shortcutSettings;

  /// No description provided for @shortcutToggleHelp.
  ///
  /// In en, this message translates to:
  /// **'Toggle this shortcuts reference'**
  String get shortcutToggleHelp;

  /// No description provided for @shortcutPlayPause.
  ///
  /// In en, this message translates to:
  /// **'Play / Pause'**
  String get shortcutPlayPause;

  /// No description provided for @shortcutSeek10s.
  ///
  /// In en, this message translates to:
  /// **'Seek backward / forward 10 seconds'**
  String get shortcutSeek10s;

  /// No description provided for @shortcutSeek1m.
  ///
  /// In en, this message translates to:
  /// **'Seek backward / forward 1 minute'**
  String get shortcutSeek1m;

  /// No description provided for @shortcutSeek10m.
  ///
  /// In en, this message translates to:
  /// **'Seek backward / forward 10 minutes'**
  String get shortcutSeek10m;

  /// No description provided for @shortcutVolume.
  ///
  /// In en, this message translates to:
  /// **'Volume up / down (or scroll wheel)'**
  String get shortcutVolume;

  /// No description provided for @shortcutMute.
  ///
  /// In en, this message translates to:
  /// **'Mute / Unmute'**
  String get shortcutMute;

  /// No description provided for @shortcutFullscreen.
  ///
  /// In en, this message translates to:
  /// **'Toggle fullscreen (or double-click video)'**
  String get shortcutFullscreen;

  /// No description provided for @shortcutCrop.
  ///
  /// In en, this message translates to:
  /// **'Toggle video crop-to-fill / fit'**
  String get shortcutCrop;

  /// No description provided for @shortcutSpeed.
  ///
  /// In en, this message translates to:
  /// **'Playback speed slower / 1× / faster'**
  String get shortcutSpeed;

  /// No description provided for @shortcutSubtitlesToggle.
  ///
  /// In en, this message translates to:
  /// **'Quick-toggle subtitles on / off'**
  String get shortcutSubtitlesToggle;

  /// No description provided for @shortcutSubtitleSync.
  ///
  /// In en, this message translates to:
  /// **'Subtitle timing sync −0.5s / +0.5s'**
  String get shortcutSubtitleSync;

  /// No description provided for @shortcutDragDrop.
  ///
  /// In en, this message translates to:
  /// **'Drop .srt / .vtt / .ass onto player, or .torrent anywhere'**
  String get shortcutDragDrop;

  /// No description provided for @shortcutsTitle.
  ///
  /// In en, this message translates to:
  /// **'Keyboard & mouse shortcuts'**
  String get shortcutsTitle;

  /// No description provided for @closeEsc.
  ///
  /// In en, this message translates to:
  /// **'Close (Esc)'**
  String get closeEsc;

  /// No description provided for @shortcutsNavigation.
  ///
  /// In en, this message translates to:
  /// **'Navigation'**
  String get shortcutsNavigation;

  /// No description provided for @shortcutsVideoPlayer.
  ///
  /// In en, this message translates to:
  /// **'Video player'**
  String get shortcutsVideoPlayer;

  /// No description provided for @shortcutsSubtitlesTorrents.
  ///
  /// In en, this message translates to:
  /// **'Subtitles & torrents'**
  String get shortcutsSubtitlesTorrents;

  /// No description provided for @sourceKindStremio.
  ///
  /// In en, this message translates to:
  /// **'Stremio addon'**
  String get sourceKindStremio;

  /// No description provided for @sourceKindSubtitles.
  ///
  /// In en, this message translates to:
  /// **'Stremio subtitles'**
  String get sourceKindSubtitles;

  /// No description provided for @sourceKindStremioHint.
  ///
  /// In en, this message translates to:
  /// **'{url} or {scheme}'**
  String sourceKindStremioHint(String url, String scheme);

  /// No description provided for @enterProviderUrl.
  ///
  /// In en, this message translates to:
  /// **'Enter a provider URL first.'**
  String get enterProviderUrl;

  /// Addon capability
  ///
  /// In en, this message translates to:
  /// **'Stream'**
  String get addonRoleStream;

  /// Addon capability
  ///
  /// In en, this message translates to:
  /// **'Subtitles'**
  String get addonRoleSubtitles;

  /// Addon capability
  ///
  /// In en, this message translates to:
  /// **'Catalog'**
  String get addonRoleCatalog;

  /// No description provided for @addedAddon.
  ///
  /// In en, this message translates to:
  /// **'Added \"{name}\" ({roles})'**
  String addedAddon(String name, String roles);

  /// No description provided for @addedSubtitleAddon.
  ///
  /// In en, this message translates to:
  /// **'Added Stremio subtitle addon'**
  String get addedSubtitleAddon;

  /// No description provided for @copiedSourcesJson.
  ///
  /// In en, this message translates to:
  /// **'Copied sources JSON configuration to clipboard.'**
  String get copiedSourcesJson;

  /// No description provided for @importSourcesTitle.
  ///
  /// In en, this message translates to:
  /// **'Import sources from JSON or URL'**
  String get importSourcesTitle;

  /// No description provided for @importSourcesHint.
  ///
  /// In en, this message translates to:
  /// **'Paste either a raw JSON configuration or an https:// URL pointing to a data-only sources JSON bundle.'**
  String get importSourcesHint;

  /// No description provided for @cancel.
  ///
  /// In en, this message translates to:
  /// **'Cancel'**
  String get cancel;

  /// No description provided for @import.
  ///
  /// In en, this message translates to:
  /// **'Import'**
  String get import;

  /// No description provided for @badgeStremioStream.
  ///
  /// In en, this message translates to:
  /// **'Stremio stream'**
  String get badgeStremioStream;

  /// No description provided for @streamAddonsActive.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 stream addon active} other{{count} stream addons active}}'**
  String streamAddonsActive(int count);

  /// No description provided for @noStreamAddons.
  ///
  /// In en, this message translates to:
  /// **'No stream addons yet. Add an addon URL or import a JSON config below.'**
  String get noStreamAddons;

  /// No description provided for @tvAddAddon.
  ///
  /// In en, this message translates to:
  /// **'Add an addon'**
  String get tvAddAddon;

  /// No description provided for @tvNoAddons.
  ///
  /// In en, this message translates to:
  /// **'No stream addons yet.'**
  String get tvNoAddons;

  /// No description provided for @tvRemoveAddonTitle.
  ///
  /// In en, this message translates to:
  /// **'Remove this addon?'**
  String get tvRemoveAddonTitle;

  /// No description provided for @tvOwnTokenTitle.
  ///
  /// In en, this message translates to:
  /// **'Your TMDB token'**
  String get tvOwnTokenTitle;

  /// No description provided for @streamAddons.
  ///
  /// In en, this message translates to:
  /// **'Stream addons'**
  String get streamAddons;

  /// No description provided for @noBuiltInSourcesNotice.
  ///
  /// In en, this message translates to:
  /// **'Phoenix Player comes with no stream sources. Add Stremio addons you trust; requests go straight from your device. Only stream content you have the rights to.'**
  String get noBuiltInSourcesNotice;

  /// No description provided for @add.
  ///
  /// In en, this message translates to:
  /// **'Add'**
  String get add;

  /// No description provided for @importJsonUrl.
  ///
  /// In en, this message translates to:
  /// **'Import JSON / URL'**
  String get importJsonUrl;

  /// No description provided for @exportConfig.
  ///
  /// In en, this message translates to:
  /// **'Export config'**
  String get exportConfig;

  /// No description provided for @metadataSourceTitle.
  ///
  /// In en, this message translates to:
  /// **'Metadata source'**
  String get metadataSourceTitle;

  /// No description provided for @metadataSourceHint.
  ///
  /// In en, this message translates to:
  /// **'Where titles, posters, ratings and recommendations come from. If TMDB refuses a token, Cinemeta is used instead.'**
  String get metadataSourceHint;

  /// No description provided for @metadataSourceTmdb.
  ///
  /// In en, this message translates to:
  /// **'TMDB'**
  String get metadataSourceTmdb;

  /// No description provided for @metadataSourceTmdbOwn.
  ///
  /// In en, this message translates to:
  /// **'TMDB with your token'**
  String get metadataSourceTmdbOwn;

  /// No description provided for @metadataSourceCinemeta.
  ///
  /// In en, this message translates to:
  /// **'Cinemeta'**
  String get metadataSourceCinemeta;

  /// No description provided for @metadataSourceTmdbMissing.
  ///
  /// In en, this message translates to:
  /// **'This build has no TMDB token, so Cinemeta is used.'**
  String get metadataSourceTmdbMissing;

  /// No description provided for @metadataSourceRejected.
  ///
  /// In en, this message translates to:
  /// **'TMDB refused the token, so Cinemeta is used for now.'**
  String get metadataSourceRejected;

  /// No description provided for @tmdbOwnTokenHint.
  ///
  /// In en, this message translates to:
  /// **'Your TMDB API Read Access Token (themoviedb.org → Settings → API). It is kept in your system\'s secure storage.'**
  String get tmdbOwnTokenHint;

  /// No description provided for @tmdbOwnTokenPlaceholder.
  ///
  /// In en, this message translates to:
  /// **'API Read Access Token'**
  String get tmdbOwnTokenPlaceholder;

  /// No description provided for @tmdbOwnTokenSaved.
  ///
  /// In en, this message translates to:
  /// **'A token is saved.'**
  String get tmdbOwnTokenSaved;

  /// No description provided for @tmdbOwnTokenMissing.
  ///
  /// In en, this message translates to:
  /// **'No token saved yet, so Cinemeta is used.'**
  String get tmdbOwnTokenMissing;

  /// No description provided for @tmdbOwnTokenAccepted.
  ///
  /// In en, this message translates to:
  /// **'TMDB accepted the token.'**
  String get tmdbOwnTokenAccepted;

  /// No description provided for @tmdbOwnTokenRejected.
  ///
  /// In en, this message translates to:
  /// **'TMDB rejected this token. Copy the API Read Access Token, not the shorter API key.'**
  String get tmdbOwnTokenRejected;

  /// No description provided for @tmdbOwnTokenUnchecked.
  ///
  /// In en, this message translates to:
  /// **'Saved. TMDB could not be reached to check it.'**
  String get tmdbOwnTokenUnchecked;

  /// No description provided for @tmdbOwnTokenEmpty.
  ///
  /// In en, this message translates to:
  /// **'Paste your API Read Access Token first.'**
  String get tmdbOwnTokenEmpty;

  /// No description provided for @tmdbOwnTokenRemove.
  ///
  /// In en, this message translates to:
  /// **'Remove token'**
  String get tmdbOwnTokenRemove;

  /// No description provided for @catalogAddonNotUsed.
  ///
  /// In en, this message translates to:
  /// **'This is a catalog addon. The catalog is now chosen under Metadata source, so it was not added.'**
  String get catalogAddonNotUsed;

  /// No description provided for @save.
  ///
  /// In en, this message translates to:
  /// **'Save'**
  String get save;

  /// No description provided for @reset.
  ///
  /// In en, this message translates to:
  /// **'Reset'**
  String get reset;

  /// No description provided for @removeSource.
  ///
  /// In en, this message translates to:
  /// **'Remove source'**
  String get removeSource;

  /// No description provided for @errorNoManifest.
  ///
  /// In en, this message translates to:
  /// **'HTTP 404 Not Found — no Stremio /manifest.json at that URL'**
  String get errorNoManifest;

  /// No description provided for @errorAddonNoAnswer.
  ///
  /// In en, this message translates to:
  /// **'Nothing answers at this address. Check the address and your internet connection.'**
  String get errorAddonNoAnswer;

  /// No description provided for @operationFailed.
  ///
  /// In en, this message translates to:
  /// **'Operation failed.'**
  String get operationFailed;

  /// No description provided for @importNothingNew.
  ///
  /// In en, this message translates to:
  /// **'All entries from this configuration were already installed.'**
  String get importNothingNew;

  /// No description provided for @importedSources.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{Imported 1 source.} other{Imported {count} sources.}}'**
  String importedSources(int count);

  /// No description provided for @importedSourcesAndCatalog.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{Updated the catalog.} =1{Imported 1 source and updated the catalog.} other{Imported {count} sources and updated the catalog.}}'**
  String importedSourcesAndCatalog(int count);

  /// No description provided for @syncFavoritesImported.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 favorite imported} other{{count} favorites imported}}'**
  String syncFavoritesImported(int count);

  /// No description provided for @syncMoviesImported.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 movie imported} other{{count} movies imported}}'**
  String syncMoviesImported(int count);

  /// No description provided for @syncEpisodesImported.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 episode imported} other{{count} episodes imported}}'**
  String syncEpisodesImported(int count);

  /// No description provided for @syncShowsImported.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 show marked watched} other{{count} shows marked watched}}'**
  String syncShowsImported(int count);

  /// No description provided for @syncFavoritesSent.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 favorite sent} other{{count} favorites sent}}'**
  String syncFavoritesSent(int count);

  /// No description provided for @syncMoviesSent.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 movie sent} other{{count} movies sent}}'**
  String syncMoviesSent(int count);

  /// No description provided for @syncEpisodesSent.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 episode sent} other{{count} episodes sent}}'**
  String syncEpisodesSent(int count);

  /// No description provided for @syncShowsSent.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 watched show sent} other{{count} watched shows sent}}'**
  String syncShowsSent(int count);

  /// No description provided for @syncRemovedHere.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 removed here} other{{count} removed here}}'**
  String syncRemovedHere(int count);

  /// No description provided for @syncRemovedOnTrakt.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =1{1 removed on Trakt} other{{count} removed on Trakt}}'**
  String syncRemovedOnTrakt(int count);

  /// No description provided for @syncNotFound.
  ///
  /// In en, this message translates to:
  /// **'Not found on Trakt, but still in your library: {titles}.'**
  String syncNotFound(String titles);

  /// No description provided for @syncNotFoundEpisodes.
  ///
  /// In en, this message translates to:
  /// **'{title} ({count, plural, =1{1 episode} other{{count} episodes}})'**
  String syncNotFoundEpisodes(String title, int count);

  /// No description provided for @syncNotFoundMore.
  ///
  /// In en, this message translates to:
  /// **'{titles} and {count} more'**
  String syncNotFoundMore(String titles, int count);

  /// No description provided for @syncNotFoundNumbering.
  ///
  /// In en, this message translates to:
  /// **'Trakt may number these episodes differently.'**
  String get syncNotFoundNumbering;

  /// No description provided for @syncAlreadyInSync.
  ///
  /// In en, this message translates to:
  /// **'Already in sync'**
  String get syncAlreadyInSync;

  /// No description provided for @syncSummary.
  ///
  /// In en, this message translates to:
  /// **'Synced: {parts}'**
  String syncSummary(String parts);

  /// No description provided for @errorTraktClientId.
  ///
  /// In en, this message translates to:
  /// **'Trakt rejected that Client ID. Check your Trakt Client ID in Settings → Accounts.'**
  String get errorTraktClientId;

  /// No description provided for @errorTraktSessionExpired.
  ///
  /// In en, this message translates to:
  /// **'Your Trakt sign-in expired. Connect to Trakt again in Settings → Accounts.'**
  String get errorTraktSessionExpired;

  /// No description provided for @errorOsLogin.
  ///
  /// In en, this message translates to:
  /// **'Wrong username, password, or API key.'**
  String get errorOsLogin;

  /// No description provided for @errorOsApiKey.
  ///
  /// In en, this message translates to:
  /// **'OpenSubtitles.com rejected that API key (HTTP 403). Check your consumer API key.'**
  String get errorOsApiKey;

  /// Where credentials are stored (Android, macOS)
  ///
  /// In en, this message translates to:
  /// **'Phoenix\'s private app storage'**
  String get secretStoreAndroid;

  /// Where credentials are stored (Windows, iOS)
  ///
  /// In en, this message translates to:
  /// **'your OS keychain'**
  String get secretStoreKeychain;

  /// No description provided for @enterTraktClientId.
  ///
  /// In en, this message translates to:
  /// **'Enter your Trakt Client ID.'**
  String get enterTraktClientId;

  /// No description provided for @traktClientIdSaved.
  ///
  /// In en, this message translates to:
  /// **'Trakt Client ID saved to {store}'**
  String traktClientIdSaved(String store);

  /// No description provided for @couldNotSaveClientId.
  ///
  /// In en, this message translates to:
  /// **'Could not save Client ID: {error}'**
  String couldNotSaveClientId(String error);

  /// No description provided for @traktClientIdRemoved.
  ///
  /// In en, this message translates to:
  /// **'Removed saved Trakt Client ID'**
  String get traktClientIdRemoved;

  /// No description provided for @couldNotClearClientId.
  ///
  /// In en, this message translates to:
  /// **'Could not clear Client ID: {error}'**
  String couldNotClearClientId(String error);

  /// No description provided for @syncFailed.
  ///
  /// In en, this message translates to:
  /// **'Sync failed: {error}'**
  String syncFailed(String error);

  /// No description provided for @traktDisconnected.
  ///
  /// In en, this message translates to:
  /// **'Disconnected from Trakt'**
  String get traktDisconnected;

  /// No description provided for @disconnectFailed.
  ///
  /// In en, this message translates to:
  /// **'Disconnect failed: {error}'**
  String disconnectFailed(String error);

  /// No description provided for @statusChecking.
  ///
  /// In en, this message translates to:
  /// **'Checking…'**
  String get statusChecking;

  /// No description provided for @statusUnavailable.
  ///
  /// In en, this message translates to:
  /// **'Unavailable'**
  String get statusUnavailable;

  /// No description provided for @connectedAs.
  ///
  /// In en, this message translates to:
  /// **'Connected as {name}'**
  String connectedAs(String name);

  /// No description provided for @traktUser.
  ///
  /// In en, this message translates to:
  /// **'Trakt user'**
  String get traktUser;

  /// No description provided for @readyToConnect.
  ///
  /// In en, this message translates to:
  /// **'Ready to connect'**
  String get readyToConnect;

  /// No description provided for @notSetUp.
  ///
  /// In en, this message translates to:
  /// **'Not set up'**
  String get notSetUp;

  /// No description provided for @traktDescription.
  ///
  /// In en, this message translates to:
  /// **'Tells Trakt what you watch, and keeps Favorites in sync with your Trakt watchlist and Watched with your Trakt history. Titles you remove on one device or on Trakt are removed everywhere. Trakt takes a favorite off your watchlist once you watch it. It stays in Favorites here, so remove it on each device if you no longer want it.'**
  String get traktDescription;

  /// No description provided for @syncNow.
  ///
  /// In en, this message translates to:
  /// **'Sync now'**
  String get syncNow;

  /// No description provided for @disconnect.
  ///
  /// In en, this message translates to:
  /// **'Disconnect'**
  String get disconnect;

  /// No description provided for @connectTrakt.
  ///
  /// In en, this message translates to:
  /// **'Connect Trakt'**
  String get connectTrakt;

  /// No description provided for @editClientId.
  ///
  /// In en, this message translates to:
  /// **'Edit Client ID'**
  String get editClientId;

  /// No description provided for @traktGuideIntro.
  ///
  /// In en, this message translates to:
  /// **'Trakt needs a free app of your own. You make it once and use it on all your devices.'**
  String get traktGuideIntro;

  /// No description provided for @traktGuideAccount.
  ///
  /// In en, this message translates to:
  /// **'Open Trakt, sign in at the top right and choose “Connect GitHub”. No GitHub account? Create a free one first.'**
  String get traktGuideAccount;

  /// No description provided for @traktGuideOpen.
  ///
  /// In en, this message translates to:
  /// **'Open Trakt'**
  String get traktGuideOpen;

  /// No description provided for @traktGuideCreate.
  ///
  /// In en, this message translates to:
  /// **'Choose “Create app”. Any name works.'**
  String get traktGuideCreate;

  /// No description provided for @traktGuideRedirects.
  ///
  /// In en, this message translates to:
  /// **'Paste both lines into “Redirect URIs” and create the app.'**
  String get traktGuideRedirects;

  /// No description provided for @traktGuideCopy.
  ///
  /// In en, this message translates to:
  /// **'Copy both lines'**
  String get traktGuideCopy;

  /// No description provided for @traktGuideCopied.
  ///
  /// In en, this message translates to:
  /// **'Copied'**
  String get traktGuideCopied;

  /// No description provided for @traktGuideClientId.
  ///
  /// In en, this message translates to:
  /// **'Copy the app\'s Client ID and paste it here'**
  String get traktGuideClientId;

  /// No description provided for @traktGuideReuse.
  ///
  /// In en, this message translates to:
  /// **'Already have one from another device? Use the same Client ID, and check that both lines are in the app\'s Redirect URIs.'**
  String get traktGuideReuse;

  /// No description provided for @traktGuideUnused.
  ///
  /// In en, this message translates to:
  /// **'Trakt deletes apps nobody uses for 30 days. If that happens, make a new one here.'**
  String get traktGuideUnused;

  /// No description provided for @traktConnectHelp.
  ///
  /// In en, this message translates to:
  /// **'Does Trakt show an error? Cancel, choose “{edit}” and go through the steps again.'**
  String traktConnectHelp(String edit);

  /// No description provided for @clientId.
  ///
  /// In en, this message translates to:
  /// **'Client ID'**
  String get clientId;

  /// No description provided for @saveAndConnect.
  ///
  /// In en, this message translates to:
  /// **'Save & connect'**
  String get saveAndConnect;

  /// No description provided for @saveClientId.
  ///
  /// In en, this message translates to:
  /// **'Save Client ID'**
  String get saveClientId;

  /// No description provided for @clearSavedId.
  ///
  /// In en, this message translates to:
  /// **'Clear saved ID'**
  String get clearSavedId;

  /// No description provided for @traktSignInFailed.
  ///
  /// In en, this message translates to:
  /// **'Trakt sign-in failed.'**
  String get traktSignInFailed;

  /// No description provided for @traktCompleting.
  ///
  /// In en, this message translates to:
  /// **'Completing Trakt sign-in…'**
  String get traktCompleting;

  /// No description provided for @traktApproveInBrowser.
  ///
  /// In en, this message translates to:
  /// **'Approve Phoenix Player in your browser to finish signing in.'**
  String get traktApproveInBrowser;

  /// No description provided for @traktExchangingToken.
  ///
  /// In en, this message translates to:
  /// **'Exchanging PKCE token with Trakt…'**
  String get traktExchangingToken;

  /// No description provided for @traktWaitingForBrowser.
  ///
  /// In en, this message translates to:
  /// **'Waiting for browser approval…'**
  String get traktWaitingForBrowser;

  /// No description provided for @openBrowserAgain.
  ///
  /// In en, this message translates to:
  /// **'Open browser again'**
  String get openBrowserAgain;

  /// No description provided for @enterOsApiKey.
  ///
  /// In en, this message translates to:
  /// **'Enter your OpenSubtitles.com API key (free at opensubtitles.com/consumers).'**
  String get enterOsApiKey;

  /// No description provided for @osApiKeySaved.
  ///
  /// In en, this message translates to:
  /// **'Saved API key — guest fallback active (~5/day, last resort)'**
  String get osApiKeySaved;

  /// No description provided for @couldNotSaveApiKey.
  ///
  /// In en, this message translates to:
  /// **'Could not save API key: {error}'**
  String couldNotSaveApiKey(String error);

  /// No description provided for @enterOsLogin.
  ///
  /// In en, this message translates to:
  /// **'Enter your OpenSubtitles.com username and password.'**
  String get enterOsLogin;

  /// No description provided for @signInFailed.
  ///
  /// In en, this message translates to:
  /// **'Sign-in failed: {error}'**
  String signInFailed(String error);

  /// No description provided for @signOutFailed.
  ///
  /// In en, this message translates to:
  /// **'Sign-out failed: {error}'**
  String signOutFailed(String error);

  /// No description provided for @osApiKeyRemoved.
  ///
  /// In en, this message translates to:
  /// **'Removed saved OpenSubtitles.com API key'**
  String get osApiKeyRemoved;

  /// No description provided for @couldNotClearKey.
  ///
  /// In en, this message translates to:
  /// **'Could not clear key: {error}'**
  String couldNotClearKey(String error);

  /// No description provided for @osDownloadsLeft.
  ///
  /// In en, this message translates to:
  /// **'{remaining} of {allowed} downloads left today'**
  String osDownloadsLeft(int remaining, int allowed);

  /// No description provided for @osDownloadsPerDay.
  ///
  /// In en, this message translates to:
  /// **'{count} downloads/day'**
  String osDownloadsPerDay(int count);

  /// No description provided for @osGuestActive.
  ///
  /// In en, this message translates to:
  /// **'API key active (guest)'**
  String get osGuestActive;

  /// No description provided for @osGuestActivePerDay.
  ///
  /// In en, this message translates to:
  /// **'API key active (guest · ~{count}/day)'**
  String osGuestActivePerDay(int count);

  /// No description provided for @signedInAs.
  ///
  /// In en, this message translates to:
  /// **'Signed in as {name}'**
  String signedInAs(String name);

  /// No description provided for @osOptionalKeyless.
  ///
  /// In en, this message translates to:
  /// **'Optional · keyless subtitles active'**
  String get osOptionalKeyless;

  /// No description provided for @osApiKeyHintSaved.
  ///
  /// In en, this message translates to:
  /// **'API key (saved — leave blank to keep)'**
  String get osApiKeyHintSaved;

  /// No description provided for @osApiKeyHintBuildDefault.
  ///
  /// In en, this message translates to:
  /// **'API key (optional — using build default)'**
  String get osApiKeyHintBuildDefault;

  /// No description provided for @osApiKeyHintGet.
  ///
  /// In en, this message translates to:
  /// **'API key (from opensubtitles.com/consumers)'**
  String get osApiKeyHintGet;

  /// No description provided for @osDescription.
  ///
  /// In en, this message translates to:
  /// **'Optional. Subtitles inside the video and free online subtitles are always tried first. An OpenSubtitles.com API key adds about 5 downloads a day; signing in raises that to about 20 (more with VIP). Saved securely in {store}.'**
  String osDescription(String store);

  /// No description provided for @username.
  ///
  /// In en, this message translates to:
  /// **'Username'**
  String get username;

  /// No description provided for @password.
  ///
  /// In en, this message translates to:
  /// **'Password'**
  String get password;

  /// No description provided for @showApiKey.
  ///
  /// In en, this message translates to:
  /// **'Show API key'**
  String get showApiKey;

  /// No description provided for @hideApiKey.
  ///
  /// In en, this message translates to:
  /// **'Hide API key'**
  String get hideApiKey;

  /// No description provided for @signIn.
  ///
  /// In en, this message translates to:
  /// **'Sign in'**
  String get signIn;

  /// No description provided for @saveKey.
  ///
  /// In en, this message translates to:
  /// **'Save key'**
  String get saveKey;

  /// No description provided for @getFreeApiKey.
  ///
  /// In en, this message translates to:
  /// **'Get free API key'**
  String get getFreeApiKey;

  /// No description provided for @createAccount.
  ///
  /// In en, this message translates to:
  /// **'Create an account'**
  String get createAccount;

  /// No description provided for @forgetApiKey.
  ///
  /// In en, this message translates to:
  /// **'Forget saved API key'**
  String get forgetApiKey;

  /// No description provided for @signOut.
  ///
  /// In en, this message translates to:
  /// **'Sign out'**
  String get signOut;

  /// No description provided for @colorWhite.
  ///
  /// In en, this message translates to:
  /// **'White'**
  String get colorWhite;

  /// No description provided for @colorWarmYellow.
  ///
  /// In en, this message translates to:
  /// **'Warm yellow'**
  String get colorWarmYellow;

  /// No description provided for @colorSoftCyan.
  ///
  /// In en, this message translates to:
  /// **'Soft cyan'**
  String get colorSoftCyan;

  /// No description provided for @colorLightGrey.
  ///
  /// In en, this message translates to:
  /// **'Light grey'**
  String get colorLightGrey;

  /// No description provided for @subtitleStyleOutline.
  ///
  /// In en, this message translates to:
  /// **'Crisp outline'**
  String get subtitleStyleOutline;

  /// No description provided for @subtitleStyleBox.
  ///
  /// In en, this message translates to:
  /// **'Opaque box'**
  String get subtitleStyleBox;

  /// No description provided for @subtitleStyleShadow.
  ///
  /// In en, this message translates to:
  /// **'Minimal shadow'**
  String get subtitleStyleShadow;

  /// Tag on the sample screen in Settings > Subtitles that shows how subtitles will look
  ///
  /// In en, this message translates to:
  /// **'Preview'**
  String get subtitlePreviewLabel;

  /// Two short sample subtitle lines (keep the line break) drawn on the Settings subtitle preview
  ///
  /// In en, this message translates to:
  /// **'Did you hear that?\nIt came from the old lighthouse.'**
  String get subtitlePreviewSample;

  /// No description provided for @off.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get off;

  /// No description provided for @selectCacheFolder.
  ///
  /// In en, this message translates to:
  /// **'Select cache folder'**
  String get selectCacheFolder;

  /// No description provided for @cacheDirSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved — restart app to switch cache folder'**
  String get cacheDirSaved;

  /// No description provided for @couldNotOpenFolderPicker.
  ///
  /// In en, this message translates to:
  /// **'Could not open folder picker: {error}'**
  String couldNotOpenFolderPicker(String error);

  /// No description provided for @cacheCleared.
  ///
  /// In en, this message translates to:
  /// **'Cleared {size}'**
  String cacheCleared(String size);

  /// No description provided for @cacheAlreadyEmpty.
  ///
  /// In en, this message translates to:
  /// **'Cache is already empty'**
  String get cacheAlreadyEmpty;

  /// No description provided for @clearCacheFailed.
  ///
  /// In en, this message translates to:
  /// **'Failed to clear cache: {error}'**
  String clearCacheFailed(String error);

  /// No description provided for @settingsSourcesAddons.
  ///
  /// In en, this message translates to:
  /// **'Sources & addons'**
  String get settingsSourcesAddons;

  /// No description provided for @settingsAccounts.
  ///
  /// In en, this message translates to:
  /// **'Accounts'**
  String get settingsAccounts;

  /// No description provided for @settingsLanguage.
  ///
  /// In en, this message translates to:
  /// **'Language'**
  String get settingsLanguage;

  /// No description provided for @appLanguage.
  ///
  /// In en, this message translates to:
  /// **'App language'**
  String get appLanguage;

  /// No description provided for @appLanguageSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Language of the whole app: menus, buttons and messages'**
  String get appLanguageSubtitle;

  /// No description provided for @systemDefault.
  ///
  /// In en, this message translates to:
  /// **'System default'**
  String get systemDefault;

  /// No description provided for @defaultLanguage.
  ///
  /// In en, this message translates to:
  /// **'Audio language'**
  String get defaultLanguage;

  /// No description provided for @defaultLanguageSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Audio track the player picks first when a video has several. Doesn\'t change the app\'s language.'**
  String get defaultLanguageSubtitle;

  /// No description provided for @settingsSubtitles.
  ///
  /// In en, this message translates to:
  /// **'Subtitles'**
  String get settingsSubtitles;

  /// No description provided for @defaultSubtitleLanguage.
  ///
  /// In en, this message translates to:
  /// **'Default subtitle language'**
  String get defaultSubtitleLanguage;

  /// No description provided for @defaultSubtitleLanguageSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Turned on when a video starts. Subtitles inside the video come first, then online ones.'**
  String get defaultSubtitleLanguageSubtitle;

  /// No description provided for @subtitleSize.
  ///
  /// In en, this message translates to:
  /// **'Subtitle size'**
  String get subtitleSize;

  /// No description provided for @subtitleSizeSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Default text scale inside the player'**
  String get subtitleSizeSubtitle;

  /// No description provided for @sizeSmall.
  ///
  /// In en, this message translates to:
  /// **'Small ({percent}%)'**
  String sizeSmall(int percent);

  /// No description provided for @sizeLarge.
  ///
  /// In en, this message translates to:
  /// **'Large ({percent}%)'**
  String sizeLarge(int percent);

  /// No description provided for @sizeExtraLarge.
  ///
  /// In en, this message translates to:
  /// **'Extra large ({percent}%)'**
  String sizeExtraLarge(int percent);

  /// No description provided for @sizeMedium.
  ///
  /// In en, this message translates to:
  /// **'Medium ({percent}%)'**
  String sizeMedium(int percent);

  /// No description provided for @subtitleColor.
  ///
  /// In en, this message translates to:
  /// **'Subtitle color'**
  String get subtitleColor;

  /// No description provided for @subtitleColorSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Foreground text color for rendered subtitles'**
  String get subtitleColorSubtitle;

  /// No description provided for @subtitleStyle.
  ///
  /// In en, this message translates to:
  /// **'Subtitle style'**
  String get subtitleStyle;

  /// No description provided for @subtitleStyleSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Outline or dark backdrop behind subtitle text'**
  String get subtitleStyleSubtitle;

  /// No description provided for @settingsPlayback.
  ///
  /// In en, this message translates to:
  /// **'Playback'**
  String get settingsPlayback;

  /// No description provided for @preferredQuality.
  ///
  /// In en, this message translates to:
  /// **'Preferred quality'**
  String get preferredQuality;

  /// No description provided for @preferredQualitySubtitle.
  ///
  /// In en, this message translates to:
  /// **'Sources open filtered to this quality (or the closest lower one); Watch now never auto-picks above it'**
  String get preferredQualitySubtitle;

  /// No description provided for @startFullscreen.
  ///
  /// In en, this message translates to:
  /// **'Start in fullscreen'**
  String get startFullscreen;

  /// No description provided for @startFullscreenSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Enter fullscreen automatically when playback begins'**
  String get startFullscreenSubtitle;

  /// No description provided for @downloadNextEpisode.
  ///
  /// In en, this message translates to:
  /// **'Download next episode in advance'**
  String get downloadNextEpisode;

  /// No description provided for @downloadNextEpisodeSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Once an episode is fully downloaded, start downloading the next one so it\'s ready when you press Play next'**
  String get downloadNextEpisodeSubtitle;

  /// No description provided for @audioPassthrough.
  ///
  /// In en, this message translates to:
  /// **'Audio passthrough (HDMI / optical)'**
  String get audioPassthrough;

  /// No description provided for @audioPassthroughSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Send raw AC3 / E-AC3 / DTS / TrueHD bitstreams to an external surround receiver'**
  String get audioPassthroughSubtitle;

  /// No description provided for @compatibilityVideoMode.
  ///
  /// In en, this message translates to:
  /// **'Compatibility video mode'**
  String get compatibilityVideoMode;

  /// No description provided for @compatibilityVideoModeDesktop.
  ///
  /// In en, this message translates to:
  /// **'Use if a video shows black, frozen or wrong colors. Renders on the CPU, max 1080p. Applies to the next video.'**
  String get compatibilityVideoModeDesktop;

  /// No description provided for @compatibilityVideoModeMobile.
  ///
  /// In en, this message translates to:
  /// **'Use if a video stays black. The phone\'s video decoder draws it directly; subtitles aren\'t shown in this mode. Applies to the next video.'**
  String get compatibilityVideoModeMobile;

  /// No description provided for @compatibilityVideoModeTv.
  ///
  /// In en, this message translates to:
  /// **'On by default on TVs: the TV\'s own video decoder draws the picture, so 4K and HDR play. Turn it off only if videos look wrong with it on. Applies to the next video.'**
  String get compatibilityVideoModeTv;

  /// No description provided for @settingsBandwidth.
  ///
  /// In en, this message translates to:
  /// **'Network'**
  String get settingsBandwidth;

  /// No description provided for @allowSeeding.
  ///
  /// In en, this message translates to:
  /// **'Allow seeding while streaming'**
  String get allowSeeding;

  /// No description provided for @allowSeedingSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Share what you\'ve downloaded with other people while you watch. When off, almost nothing is uploaded.'**
  String get allowSeedingSubtitle;

  /// No description provided for @shareDownloads.
  ///
  /// In en, this message translates to:
  /// **'Keep sharing downloaded files'**
  String get shareDownloads;

  /// No description provided for @shareDownloadsSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Fully downloaded films and episodes keep uploading to other people after you stop watching, also after a restart. When off, they only upload while you watch.'**
  String get shareDownloadsSubtitle;

  /// No description provided for @downloadSpeedLimit.
  ///
  /// In en, this message translates to:
  /// **'Download speed limit'**
  String get downloadSpeedLimit;

  /// No description provided for @downloadSpeedLimitSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Applied immediately to the active torrent session'**
  String get downloadSpeedLimitSubtitle;

  /// No description provided for @unlimited.
  ///
  /// In en, this message translates to:
  /// **'Unlimited'**
  String get unlimited;

  /// No description provided for @uploadSpeedLimit.
  ///
  /// In en, this message translates to:
  /// **'Upload speed limit'**
  String get uploadSpeedLimit;

  /// No description provided for @uploadSpeedLimitSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Maximum upload bandwidth when seeding is enabled'**
  String get uploadSpeedLimitSubtitle;

  /// No description provided for @settingsStorage.
  ///
  /// In en, this message translates to:
  /// **'Storage & cache'**
  String get settingsStorage;

  /// No description provided for @keepDownloadedFiles.
  ///
  /// In en, this message translates to:
  /// **'Keep downloaded files after playback'**
  String get keepDownloadedFiles;

  /// No description provided for @keepDownloadedFilesSubtitle.
  ///
  /// In en, this message translates to:
  /// **'On: videos stay on disk so they resume instantly. Off: videos are deleted when you close the app to save space; your resume position is still remembered.'**
  String get keepDownloadedFilesSubtitle;

  /// No description provided for @customCacheDir.
  ///
  /// In en, this message translates to:
  /// **'Custom cache directory'**
  String get customCacheDir;

  /// No description provided for @customCacheDirSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Leave empty for default cache folder (takes effect on next restart)'**
  String get customCacheDirSubtitle;

  /// No description provided for @customCacheDirHint.
  ///
  /// In en, this message translates to:
  /// **'Default app cache directory'**
  String get customCacheDirHint;

  /// No description provided for @browse.
  ///
  /// In en, this message translates to:
  /// **'Browse…'**
  String get browse;

  /// No description provided for @cacheDirReset.
  ///
  /// In en, this message translates to:
  /// **'Reset to default — restart to apply'**
  String get cacheDirReset;

  /// No description provided for @torrentCache.
  ///
  /// In en, this message translates to:
  /// **'Torrent cache'**
  String get torrentCache;

  /// No description provided for @calculatingDiskUsage.
  ///
  /// In en, this message translates to:
  /// **'Calculating disk usage…'**
  String get calculatingDiskUsage;

  /// No description provided for @couldNotOpenFolder.
  ///
  /// In en, this message translates to:
  /// **'Could not open folder: {error}'**
  String couldNotOpenFolder(String error);

  /// No description provided for @openFolder.
  ///
  /// In en, this message translates to:
  /// **'Open folder'**
  String get openFolder;

  /// No description provided for @clearing.
  ///
  /// In en, this message translates to:
  /// **'Clearing…'**
  String get clearing;

  /// No description provided for @clearCache.
  ///
  /// In en, this message translates to:
  /// **'Clear cache'**
  String get clearCache;

  /// No description provided for @killSwitchHint.
  ///
  /// In en, this message translates to:
  /// **'Pick your VPN\'s network adapter: if it drops, every torrent pauses until it\'s back. Doesn\'t force traffic through the VPN.'**
  String get killSwitchHint;

  /// No description provided for @killSwitchDown.
  ///
  /// In en, this message translates to:
  /// **'{name} is down: all torrents are paused until it reconnects'**
  String killSwitchDown(String name);

  /// No description provided for @killSwitchWatching.
  ///
  /// In en, this message translates to:
  /// **'Watching {name} ({address}): torrents run while it is up'**
  String killSwitchWatching(String name, String address);

  /// No description provided for @interfaceNotConnected.
  ///
  /// In en, this message translates to:
  /// **'{name} (not connected)'**
  String interfaceNotConnected(String name);

  /// No description provided for @interfaceDown.
  ///
  /// In en, this message translates to:
  /// **'{name} (down)'**
  String interfaceDown(String name);

  /// No description provided for @killSwitch.
  ///
  /// In en, this message translates to:
  /// **'VPN kill switch'**
  String get killSwitch;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'English'**
  String get langEnglish;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'French'**
  String get langFrench;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Spanish'**
  String get langSpanish;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'German'**
  String get langGerman;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Italian'**
  String get langItalian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Portuguese'**
  String get langPortuguese;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Portuguese (BR)'**
  String get langPortugueseBr;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Russian'**
  String get langRussian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Ukrainian'**
  String get langUkrainian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Georgian'**
  String get langGeorgian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Japanese'**
  String get langJapanese;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Korean'**
  String get langKorean;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Chinese'**
  String get langChinese;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Arabic'**
  String get langArabic;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Hindi'**
  String get langHindi;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Dutch'**
  String get langDutch;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Swedish'**
  String get langSwedish;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Norwegian'**
  String get langNorwegian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Danish'**
  String get langDanish;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Finnish'**
  String get langFinnish;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Polish'**
  String get langPolish;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Turkish'**
  String get langTurkish;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Greek'**
  String get langGreek;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Hebrew'**
  String get langHebrew;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Czech'**
  String get langCzech;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Slovak'**
  String get langSlovak;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Hungarian'**
  String get langHungarian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Romanian'**
  String get langRomanian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Bulgarian'**
  String get langBulgarian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Croatian'**
  String get langCroatian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Serbian'**
  String get langSerbian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Slovenian'**
  String get langSlovenian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Estonian'**
  String get langEstonian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Latvian'**
  String get langLatvian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Lithuanian'**
  String get langLithuanian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Persian'**
  String get langPersian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Thai'**
  String get langThai;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Vietnamese'**
  String get langVietnamese;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Indonesian'**
  String get langIndonesian;

  /// Language name
  ///
  /// In en, this message translates to:
  /// **'Malay'**
  String get langMalay;

  /// No description provided for @localSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Local subtitle'**
  String get localSubtitle;

  /// No description provided for @osdSubtitleLoaded.
  ///
  /// In en, this message translates to:
  /// **'Subtitle loaded: {name}'**
  String osdSubtitleLoaded(String name);

  /// No description provided for @osdSubtitleLoadFailed.
  ///
  /// In en, this message translates to:
  /// **'Could not load subtitle'**
  String get osdSubtitleLoadFailed;

  /// No description provided for @osdTryingSource.
  ///
  /// In en, this message translates to:
  /// **'Trying {quality} · {seeds}'**
  String osdTryingSource(String quality, String seeds);

  /// No description provided for @osdSubtitlesLanguage.
  ///
  /// In en, this message translates to:
  /// **'Subtitles: {language}'**
  String osdSubtitlesLanguage(String language);

  /// No description provided for @osdSubtitleDownloadFailed.
  ///
  /// In en, this message translates to:
  /// **'Subtitle download failed'**
  String get osdSubtitleDownloadFailed;

  /// No description provided for @osdSubtitleSync.
  ///
  /// In en, this message translates to:
  /// **'Subtitle sync: {offset}s'**
  String osdSubtitleSync(String offset);

  /// No description provided for @osdSubtitleSize.
  ///
  /// In en, this message translates to:
  /// **'Subtitle size: {percent}%'**
  String osdSubtitleSize(int percent);

  /// No description provided for @osdSpeed.
  ///
  /// In en, this message translates to:
  /// **'Speed {speed}'**
  String osdSpeed(String speed);

  /// No description provided for @osdCropToFill.
  ///
  /// In en, this message translates to:
  /// **'Crop to fill'**
  String get osdCropToFill;

  /// No description provided for @osdFitToScreen.
  ///
  /// In en, this message translates to:
  /// **'Fit to screen'**
  String get osdFitToScreen;

  /// No description provided for @osdSubtitlesOff.
  ///
  /// In en, this message translates to:
  /// **'Subtitles off'**
  String get osdSubtitlesOff;

  /// No description provided for @osdSubtitlesOn.
  ///
  /// In en, this message translates to:
  /// **'Subtitles on'**
  String get osdSubtitlesOn;

  /// No description provided for @osdNoSubtitles.
  ///
  /// In en, this message translates to:
  /// **'No subtitles available'**
  String get osdNoSubtitles;

  /// No description provided for @osdFullscreen.
  ///
  /// In en, this message translates to:
  /// **'Fullscreen'**
  String get osdFullscreen;

  /// No description provided for @osdWindowed.
  ///
  /// In en, this message translates to:
  /// **'Windowed'**
  String get osdWindowed;

  /// No description provided for @osdOpeningAt.
  ///
  /// In en, this message translates to:
  /// **'Opening {player} at {time}'**
  String osdOpeningAt(String player, String time);

  /// No description provided for @osdOpeningIn.
  ///
  /// In en, this message translates to:
  /// **'Opening in {player}'**
  String osdOpeningIn(String player);

  /// No description provided for @castingTo.
  ///
  /// In en, this message translates to:
  /// **'Casting to {device}'**
  String castingTo(String device);

  /// Under 'Casting to …' when the TV gets a copy converted by the app (it couldn't play the original).
  ///
  /// In en, this message translates to:
  /// **'Converted for this device · seeking takes a few seconds'**
  String get castConvertingNote;

  /// OSD while casting: the chosen subtitle is inside the video and no online subtitle in its language was found to send to the TV.
  ///
  /// In en, this message translates to:
  /// **'TV subtitles: nothing found for {language}'**
  String castSubtitleUnavailable(String language);

  /// No description provided for @osdCastFailed.
  ///
  /// In en, this message translates to:
  /// **'Cast failed: {error}'**
  String osdCastFailed(String error);

  /// No description provided for @osdRemoteError.
  ///
  /// In en, this message translates to:
  /// **'Remote error: {error}'**
  String osdRemoteError(String error);

  /// No description provided for @osdCastSeek.
  ///
  /// In en, this message translates to:
  /// **'Cast seek {time}'**
  String osdCastSeek(String time);

  /// No description provided for @osdSeekError.
  ///
  /// In en, this message translates to:
  /// **'Seek error: {error}'**
  String osdSeekError(String error);

  /// No description provided for @osdResumedLocalAt.
  ///
  /// In en, this message translates to:
  /// **'Resumed local playback at {time}'**
  String osdResumedLocalAt(String time);

  /// No description provided for @osdResumedLocal.
  ///
  /// In en, this message translates to:
  /// **'Resumed local playback'**
  String get osdResumedLocal;

  /// No description provided for @osdResumedAt.
  ///
  /// In en, this message translates to:
  /// **'Resumed at {time}'**
  String osdResumedAt(String time);

  /// No description provided for @osdVolume.
  ///
  /// In en, this message translates to:
  /// **'Volume {percent}%'**
  String osdVolume(int percent);

  /// No description provided for @osdPaused.
  ///
  /// In en, this message translates to:
  /// **'Paused'**
  String get osdPaused;

  /// No description provided for @osdPlaying.
  ///
  /// In en, this message translates to:
  /// **'Playing'**
  String get osdPlaying;

  /// No description provided for @osdMuted.
  ///
  /// In en, this message translates to:
  /// **'Muted'**
  String get osdMuted;

  /// No description provided for @playerVpnDownNamed.
  ///
  /// In en, this message translates to:
  /// **'{name} is down: torrents are paused until it\'s back.'**
  String playerVpnDownNamed(String name);

  /// No description provided for @playerVpnDown.
  ///
  /// In en, this message translates to:
  /// **'The VPN is down: torrents are paused until it\'s back.'**
  String get playerVpnDown;

  /// No description provided for @videoDecodeUnsupported.
  ///
  /// In en, this message translates to:
  /// **'This device can\'t decode this video\'s format. Audio keeps playing. Try another source (an H.264 / x264 one plays almost everywhere).'**
  String get videoDecodeUnsupported;

  /// No description provided for @videoDriverUnsupported.
  ///
  /// In en, this message translates to:
  /// **'The video can\'t be shown with this device\'s graphics driver. Audio keeps playing. Turn on Settings → Compatibility video mode, then play again.'**
  String get videoDriverUnsupported;

  /// No description provided for @backEsc.
  ///
  /// In en, this message translates to:
  /// **'Back (Esc)'**
  String get backEsc;

  /// No description provided for @nextEpisode.
  ///
  /// In en, this message translates to:
  /// **'Next episode'**
  String get nextEpisode;

  /// No description provided for @pauseSpace.
  ///
  /// In en, this message translates to:
  /// **'Pause (Space)'**
  String get pauseSpace;

  /// No description provided for @playSpace.
  ///
  /// In en, this message translates to:
  /// **'Play (Space)'**
  String get playSpace;

  /// No description provided for @back10s.
  ///
  /// In en, this message translates to:
  /// **'Back 10s (←)'**
  String get back10s;

  /// No description provided for @forward10s.
  ///
  /// In en, this message translates to:
  /// **'Forward 10s (→)'**
  String get forward10s;

  /// No description provided for @muteM.
  ///
  /// In en, this message translates to:
  /// **'Mute (M)'**
  String get muteM;

  /// No description provided for @playbackSpeedTooltip.
  ///
  /// In en, this message translates to:
  /// **'Playback speed (J / K / L)'**
  String get playbackSpeedTooltip;

  /// No description provided for @fitToScreenC.
  ///
  /// In en, this message translates to:
  /// **'Fit to screen (C)'**
  String get fitToScreenC;

  /// No description provided for @cropToFillC.
  ///
  /// In en, this message translates to:
  /// **'Crop to fill (C)'**
  String get cropToFillC;

  /// No description provided for @audioAndSubtitles.
  ///
  /// In en, this message translates to:
  /// **'Audio & subtitles'**
  String get audioAndSubtitles;

  /// No description provided for @castToTvTooltip.
  ///
  /// In en, this message translates to:
  /// **'Cast to TV (Chromecast / DLNA)'**
  String get castToTvTooltip;

  /// No description provided for @exitFullscreenF.
  ///
  /// In en, this message translates to:
  /// **'Exit fullscreen (F)'**
  String get exitFullscreenF;

  /// No description provided for @fullscreenF.
  ///
  /// In en, this message translates to:
  /// **'Fullscreen (F)'**
  String get fullscreenF;

  /// No description provided for @audio.
  ///
  /// In en, this message translates to:
  /// **'Audio'**
  String get audio;

  /// Subtitle timing tab
  ///
  /// In en, this message translates to:
  /// **'Sync'**
  String get sync;

  /// No description provided for @defaultAudioOnly.
  ///
  /// In en, this message translates to:
  /// **'Default audio track only'**
  String get defaultAudioOnly;

  /// No description provided for @embeddedInFile.
  ///
  /// In en, this message translates to:
  /// **'Embedded in file'**
  String get embeddedInFile;

  /// No description provided for @noBuiltInSubtitles.
  ///
  /// In en, this message translates to:
  /// **'This file has no built-in subtitles'**
  String get noBuiltInSubtitles;

  /// No description provided for @localSubtitleFiles.
  ///
  /// In en, this message translates to:
  /// **'Local files'**
  String get localSubtitleFiles;

  /// No description provided for @loadSubtitleFile.
  ///
  /// In en, this message translates to:
  /// **'Load subtitle file'**
  String get loadSubtitleFile;

  /// No description provided for @noLocalSubtitles.
  ///
  /// In en, this message translates to:
  /// **'Drop a subtitle file on the player or load one from this computer'**
  String get noLocalSubtitles;

  /// No description provided for @subtitleFilesType.
  ///
  /// In en, this message translates to:
  /// **'Subtitle files'**
  String get subtitleFilesType;

  /// No description provided for @opensubtitlesOnline.
  ///
  /// In en, this message translates to:
  /// **'OpenSubtitles online'**
  String get opensubtitlesOnline;

  /// No description provided for @reloadOnlineSubtitles.
  ///
  /// In en, this message translates to:
  /// **'Reload online subtitles'**
  String get reloadOnlineSubtitles;

  /// No description provided for @couldNotLoadSubtitles.
  ///
  /// In en, this message translates to:
  /// **'Could not load subtitles: {error}'**
  String couldNotLoadSubtitles(String error);

  /// No description provided for @noOnlineSubtitles.
  ///
  /// In en, this message translates to:
  /// **'No online subtitles found for this title.'**
  String get noOnlineSubtitles;

  /// No description provided for @subtitleTimingOffset.
  ///
  /// In en, this message translates to:
  /// **'Subtitle timing offset'**
  String get subtitleTimingOffset;

  /// No description provided for @resetTiming.
  ///
  /// In en, this message translates to:
  /// **'Reset timing (G / H keys)'**
  String get resetTiming;

  /// Subtitle Sync tab button on phones and tablets (no keyboard keys to mention).
  ///
  /// In en, this message translates to:
  /// **'Reset timing'**
  String get resetTimingTouch;

  /// No description provided for @dismiss.
  ///
  /// In en, this message translates to:
  /// **'Dismiss'**
  String get dismiss;

  /// No description provided for @stallCouldNotOpen.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t open this torrent'**
  String get stallCouldNotOpen;

  /// No description provided for @stallLookingForPeers.
  ///
  /// In en, this message translates to:
  /// **'Still looking for peers · {seconds}s'**
  String stallLookingForPeers(int seconds);

  /// No description provided for @stallNoPeers.
  ///
  /// In en, this message translates to:
  /// **'No peers · no data for {seconds}s'**
  String stallNoPeers(int seconds);

  /// No description provided for @stallNoData.
  ///
  /// In en, this message translates to:
  /// **'Stalled · no data for {seconds}s'**
  String stallNoData(int seconds);

  /// No description provided for @stallNoOtherSource.
  ///
  /// In en, this message translates to:
  /// **'No other source for this title.'**
  String get stallNoOtherSource;

  /// No description provided for @tryAnotherSource.
  ///
  /// In en, this message translates to:
  /// **'Try another source: {source}'**
  String tryAnotherSource(String source);

  /// No description provided for @backupPreparing.
  ///
  /// In en, this message translates to:
  /// **'Getting a backup ready: {source}'**
  String backupPreparing(String source);

  /// No description provided for @backupReady.
  ///
  /// In en, this message translates to:
  /// **'Backup ready: {source}'**
  String backupReady(String source);

  /// No description provided for @switchingWhenReady.
  ///
  /// In en, this message translates to:
  /// **'Switching when ready…'**
  String get switchingWhenReady;

  /// No description provided for @switchSource.
  ///
  /// In en, this message translates to:
  /// **'Switch source'**
  String get switchSource;

  /// No description provided for @keepWaiting.
  ///
  /// In en, this message translates to:
  /// **'Keep waiting'**
  String get keepWaiting;

  /// No description provided for @upNextDownloaded.
  ///
  /// In en, this message translates to:
  /// **'Downloaded · plays instantly'**
  String get upNextDownloaded;

  /// No description provided for @upNextDownloading.
  ///
  /// In en, this message translates to:
  /// **'Downloading · {percent}%'**
  String upNextDownloading(int percent);

  /// No description provided for @upNext.
  ///
  /// In en, this message translates to:
  /// **'Up next'**
  String get upNext;

  /// No description provided for @playNext.
  ///
  /// In en, this message translates to:
  /// **'Play next'**
  String get playNext;

  /// No description provided for @connectingToPeers.
  ///
  /// In en, this message translates to:
  /// **'Connecting to peers…'**
  String get connectingToPeers;

  /// No description provided for @checkingPercent.
  ///
  /// In en, this message translates to:
  /// **'Checking {percent}%'**
  String checkingPercent(int percent);

  /// No description provided for @playingIn.
  ///
  /// In en, this message translates to:
  /// **'Playing in {player}'**
  String playingIn(String player);

  /// No description provided for @externalPlayerHint.
  ///
  /// In en, this message translates to:
  /// **'Closing {player} automatically saves your Continue watching progress, stops the stream, and closes this screen.'**
  String externalPlayerHint(String player);

  /// No description provided for @castServingHint.
  ///
  /// In en, this message translates to:
  /// **'Torrent stream is being served over your local Wi-Fi network.'**
  String get castServingHint;

  /// No description provided for @continueWatchingSynced.
  ///
  /// In en, this message translates to:
  /// **'Continue watching synced'**
  String get continueWatchingSynced;

  /// No description provided for @back30s.
  ///
  /// In en, this message translates to:
  /// **'Back 30s'**
  String get back30s;

  /// No description provided for @forward30s.
  ///
  /// In en, this message translates to:
  /// **'Forward 30s'**
  String get forward30s;

  /// No description provided for @switchToBuiltIn.
  ///
  /// In en, this message translates to:
  /// **'Switch back to built-in player'**
  String get switchToBuiltIn;

  /// No description provided for @stopCasting.
  ///
  /// In en, this message translates to:
  /// **'Stop casting'**
  String get stopCasting;

  /// No description provided for @trackNumber.
  ///
  /// In en, this message translates to:
  /// **'Track {number}'**
  String trackNumber(int number);

  /// No description provided for @audioStereo.
  ///
  /// In en, this message translates to:
  /// **'Stereo'**
  String get audioStereo;

  /// No description provided for @audioMono.
  ///
  /// In en, this message translates to:
  /// **'Mono'**
  String get audioMono;

  /// No description provided for @audioChannels.
  ///
  /// In en, this message translates to:
  /// **'{count} ch'**
  String audioChannels(int count);

  /// No description provided for @addToFavoritesTooltip.
  ///
  /// In en, this message translates to:
  /// **'Add to favorites'**
  String get addToFavoritesTooltip;

  /// No description provided for @markAsNotWatched.
  ///
  /// In en, this message translates to:
  /// **'Mark as not watched'**
  String get markAsNotWatched;

  /// No description provided for @markAsWatched.
  ///
  /// In en, this message translates to:
  /// **'Mark as watched'**
  String get markAsWatched;

  /// No description provided for @removeFromFavorites.
  ///
  /// In en, this message translates to:
  /// **'Remove from Favorites'**
  String get removeFromFavorites;

  /// Label before the list of actors
  ///
  /// In en, this message translates to:
  /// **'Cast'**
  String get castLabel;

  /// No description provided for @settingsUpdates.
  ///
  /// In en, this message translates to:
  /// **'Updates'**
  String get settingsUpdates;

  /// No description provided for @checkForUpdates.
  ///
  /// In en, this message translates to:
  /// **'Check for updates'**
  String get checkForUpdates;

  /// No description provided for @checkForUpdatesSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Asks GitHub for the latest release when the app starts.'**
  String get checkForUpdatesSubtitle;

  /// No description provided for @appVersion.
  ///
  /// In en, this message translates to:
  /// **'Version {version}'**
  String appVersion(String version);

  /// No description provided for @updateNotChecked.
  ///
  /// In en, this message translates to:
  /// **'Not checked yet'**
  String get updateNotChecked;

  /// No description provided for @checkingForUpdates.
  ///
  /// In en, this message translates to:
  /// **'Checking…'**
  String get checkingForUpdates;

  /// No description provided for @upToDate.
  ///
  /// In en, this message translates to:
  /// **'You have the latest version.'**
  String get upToDate;

  /// No description provided for @updateAvailable.
  ///
  /// In en, this message translates to:
  /// **'Version {version} is available.'**
  String updateAvailable(String version);

  /// No description provided for @updateCheckFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t check for updates.'**
  String get updateCheckFailed;

  /// No description provided for @checkNow.
  ///
  /// In en, this message translates to:
  /// **'Check now'**
  String get checkNow;

  /// No description provided for @downloadUpdate.
  ///
  /// In en, this message translates to:
  /// **'Download'**
  String get downloadUpdate;

  /// No description provided for @updateNow.
  ///
  /// In en, this message translates to:
  /// **'Update now'**
  String get updateNow;

  /// No description provided for @updateVerifying.
  ///
  /// In en, this message translates to:
  /// **'Checking the update…'**
  String get updateVerifying;

  /// No description provided for @updateDownloading.
  ///
  /// In en, this message translates to:
  /// **'Downloading version {version}… {percent}%'**
  String updateDownloading(String version, int percent);

  /// No description provided for @updateReady.
  ///
  /// In en, this message translates to:
  /// **'Version {version} is ready to install.'**
  String updateReady(String version);

  /// No description provided for @libraryWriteFailed.
  ///
  /// In en, this message translates to:
  /// **'Could not save your changes. Check the available disk space and try again.'**
  String get libraryWriteFailed;

  /// No description provided for @chooseEpisodeFile.
  ///
  /// In en, this message translates to:
  /// **'Choose the video file for this episode'**
  String get chooseEpisodeFile;

  /// No description provided for @updateInstalling.
  ///
  /// In en, this message translates to:
  /// **'Installing update…'**
  String get updateInstalling;

  /// No description provided for @updateReadyRestartHint.
  ///
  /// In en, this message translates to:
  /// **'Phoenix Player closes, installs it and opens again. Running downloads continue afterwards.'**
  String get updateReadyRestartHint;

  /// No description provided for @restartToUpdate.
  ///
  /// In en, this message translates to:
  /// **'Restart to update'**
  String get restartToUpdate;

  /// No description provided for @installUpdate.
  ///
  /// In en, this message translates to:
  /// **'Install'**
  String get installUpdate;

  /// TV Home button that starts the update
  ///
  /// In en, this message translates to:
  /// **'Update to {version}'**
  String tvUpdateTo(String version);

  /// TV Home button while the update downloads
  ///
  /// In en, this message translates to:
  /// **'Downloading {percent}%'**
  String tvUpdateDownloading(int percent);

  /// No description provided for @updateFailedNetwork.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t download the update. Check your connection and try again.'**
  String get updateFailedNetwork;

  /// No description provided for @updateFailedVerification.
  ///
  /// In en, this message translates to:
  /// **'The update didn\'t pass the safety check, so it wasn\'t installed.'**
  String get updateFailedVerification;

  /// No description provided for @updateFailedStorage.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t save the update. Free up some space and try again.'**
  String get updateFailedStorage;

  /// No description provided for @updateFailedNotAvailable.
  ///
  /// In en, this message translates to:
  /// **'There\'s no update for this device.'**
  String get updateFailedNotAvailable;

  /// No description provided for @updateInstallFailed.
  ///
  /// In en, this message translates to:
  /// **'The update wasn\'t installed.'**
  String get updateInstallFailed;

  /// No description provided for @whatsNew.
  ///
  /// In en, this message translates to:
  /// **'What\'s new'**
  String get whatsNew;

  /// No description provided for @updateWindowTitle.
  ///
  /// In en, this message translates to:
  /// **'Phoenix Player {version}'**
  String updateWindowTitle(String version);

  /// No description provided for @updateYouHave.
  ///
  /// In en, this message translates to:
  /// **'You have version {version}.'**
  String updateYouHave(String version);

  /// No description provided for @updateRestartsWhenDone.
  ///
  /// In en, this message translates to:
  /// **'Phoenix restarts by itself when it\'s done.'**
  String get updateRestartsWhenDone;

  /// No description provided for @updateFailedMoveApp.
  ///
  /// In en, this message translates to:
  /// **'Phoenix can\'t update itself from where it is. Move it to the Applications folder, open it there and try again.'**
  String get updateFailedMoveApp;

  /// No description provided for @updateAvailableSnack.
  ///
  /// In en, this message translates to:
  /// **'Phoenix Player {version} is available.'**
  String updateAvailableSnack(String version);

  /// Shown next to the season title when every episode of the season is watched; tapping marks it unwatched.
  ///
  /// In en, this message translates to:
  /// **'Season watched'**
  String get seasonWatchedAction;

  /// Small label above the search results title (shown in capitals).
  ///
  /// In en, this message translates to:
  /// **'Search'**
  String get searchEyebrow;

  /// Search results: shows the rest of the movies found.
  ///
  /// In en, this message translates to:
  /// **'Show all movies'**
  String get searchShowAllMovies;

  /// Search results: shows the rest of the series found.
  ///
  /// In en, this message translates to:
  /// **'Show all series'**
  String get searchShowAllSeries;

  /// No description provided for @searchNoResultsHint.
  ///
  /// In en, this message translates to:
  /// **'Check the spelling or try the original title.'**
  String get searchNoResultsHint;

  /// Button on the empty Favorites / Watched screens; opens the Movies tab.
  ///
  /// In en, this message translates to:
  /// **'Browse movies'**
  String get libraryBrowseMovies;

  /// No description provided for @clearCacheConfirmTitle.
  ///
  /// In en, this message translates to:
  /// **'Clear the torrent cache?'**
  String get clearCacheConfirmTitle;

  /// Confirmation before clearing the torrent cache; size is formatted like '1.2 GB'.
  ///
  /// In en, this message translates to:
  /// **'Deletes {size} of downloaded video. Resume positions, favorites and history are kept.'**
  String clearCacheConfirmBody(String size);

  /// No description provided for @clearCacheConfirmBodyUnknown.
  ///
  /// In en, this message translates to:
  /// **'Deletes all downloaded video. Resume positions, favorites and history are kept.'**
  String get clearCacheConfirmBodyUnknown;

  /// One-line description under the Settings > Playback heading
  ///
  /// In en, this message translates to:
  /// **'Picture quality, fullscreen and how video and sound play.'**
  String get settingsDescPlayback;

  /// One-line description under the Settings > Subtitles heading
  ///
  /// In en, this message translates to:
  /// **'Default subtitle language and how subtitles look on screen.'**
  String get settingsDescSubtitles;

  /// One-line description under the Settings > Language heading
  ///
  /// In en, this message translates to:
  /// **'The language of the app and the audio language you prefer.'**
  String get settingsDescLanguage;

  /// One-line description under the Settings > Sources & addons heading
  ///
  /// In en, this message translates to:
  /// **'The catalog you browse and the addons that find streams and subtitles.'**
  String get settingsDescSources;

  /// One-line description under the Settings > Accounts heading
  ///
  /// In en, this message translates to:
  /// **'Trakt sync and your OpenSubtitles account.'**
  String get settingsDescAccounts;

  /// One-line description under the Settings > Network heading
  ///
  /// In en, this message translates to:
  /// **'Speed limits, seeding and the VPN kill switch.'**
  String get settingsDescNetwork;

  /// One-line description under the Settings > Storage & cache heading
  ///
  /// In en, this message translates to:
  /// **'Where videos are kept and the torrent cache.'**
  String get settingsDescStorage;

  /// One-line description under the Settings > Updates heading
  ///
  /// In en, this message translates to:
  /// **'Check for new versions of the app.'**
  String get settingsDescUpdates;

  /// One-line description under the Settings > About & shortcuts heading
  ///
  /// In en, this message translates to:
  /// **'Version, credits and license.'**
  String get settingsDescAbout;

  /// No description provided for @settingsAbout.
  ///
  /// In en, this message translates to:
  /// **'About'**
  String get settingsAbout;

  /// Settings > About: one-line description of the app for everyone (no technical terms)
  ///
  /// In en, this message translates to:
  /// **'Movies and series, ready to watch in moments.'**
  String get aboutTagline;

  /// Settings > About: app version line
  ///
  /// In en, this message translates to:
  /// **'Version {version}'**
  String aboutVersion(String version);

  /// No description provided for @aboutProjectPage.
  ///
  /// In en, this message translates to:
  /// **'Project page'**
  String get aboutProjectPage;

  /// No description provided for @aboutLicenses.
  ///
  /// In en, this message translates to:
  /// **'Open-source licenses'**
  String get aboutLicenses;

  /// No description provided for @aboutCreditsTitle.
  ///
  /// In en, this message translates to:
  /// **'Credits'**
  String get aboutCreditsTitle;

  /// No description provided for @aboutCreditPlayback.
  ///
  /// In en, this message translates to:
  /// **'Video playback'**
  String get aboutCreditPlayback;

  /// No description provided for @aboutCreditStreaming.
  ///
  /// In en, this message translates to:
  /// **'Streaming'**
  String get aboutCreditStreaming;

  /// No description provided for @aboutCreditInterface.
  ///
  /// In en, this message translates to:
  /// **'Interface'**
  String get aboutCreditInterface;

  /// No description provided for @aboutCreditSubtitles.
  ///
  /// In en, this message translates to:
  /// **'Subtitles'**
  String get aboutCreditSubtitles;

  /// No description provided for @aboutCreditSync.
  ///
  /// In en, this message translates to:
  /// **'Watch history sync'**
  String get aboutCreditSync;

  /// No description provided for @aboutCreditMetadata.
  ///
  /// In en, this message translates to:
  /// **'Titles, posters and ratings'**
  String get aboutCreditMetadata;

  /// TMDB's required attribution notice. Keep it in English in every language.
  ///
  /// In en, this message translates to:
  /// **'This product uses the TMDB API but is not endorsed or certified by TMDB.'**
  String get aboutTmdbNotice;

  /// No description provided for @aboutLicense.
  ///
  /// In en, this message translates to:
  /// **'Free and open source under the GNU General Public License v3.'**
  String get aboutLicense;

  /// Settings > About: copyright line
  ///
  /// In en, this message translates to:
  /// **'© {year} Phoenix Player contributors'**
  String aboutCopyright(String year);

  /// Title of the native Windows message box shown when the GPU context is lost and the window can no longer redraw.
  ///
  /// In en, this message translates to:
  /// **'Phoenix Player can\'t draw anymore'**
  String get renderLostTitle;

  /// Body of that message box; Yes restarts the app, No keeps the frozen window.
  ///
  /// In en, this message translates to:
  /// **'The graphics driver lost the app\'s drawing surface, so the window can no longer update. Restart Phoenix Player now?'**
  String get renderLostBody;

  /// TV details button that opens the sources side panel.
  ///
  /// In en, this message translates to:
  /// **'Sources · {count}'**
  String tvSourcesCount(int count);

  /// Title of the TV sources side panel.
  ///
  /// In en, this message translates to:
  /// **'Choose a source'**
  String get tvChooseSource;

  /// Under the TV sources panel title: the movie or episode title.
  ///
  /// In en, this message translates to:
  /// **'{title} · healthiest first'**
  String tvSourcesSubtitle(String title);

  /// TV details: which source Play uses (quality, size, seeds).
  ///
  /// In en, this message translates to:
  /// **'Plays: {details}'**
  String tvPlaysSource(String details);

  /// Name of the remote's OK (center) key in key hints.
  ///
  /// In en, this message translates to:
  /// **'OK'**
  String get tvKeyOk;

  /// Holding the remote's OK key, in key hints.
  ///
  /// In en, this message translates to:
  /// **'Hold OK'**
  String get tvKeyHoldOk;

  /// Key hint: what holding OK on a card does.
  ///
  /// In en, this message translates to:
  /// **'More actions'**
  String get tvHintMoreActions;

  /// Key hint: what OK on an episode does.
  ///
  /// In en, this message translates to:
  /// **'Play episode'**
  String get tvHintPlayEpisode;

  /// Key hint: what holding OK on an episode does.
  ///
  /// In en, this message translates to:
  /// **'Mark watched, pick a source'**
  String get tvHintEpisodeActions;

  /// Key hint in TV Settings: what OK on a section does.
  ///
  /// In en, this message translates to:
  /// **'Open'**
  String get tvSettingsOpen;

  /// Key hint in TV Settings: what OK on a setting does.
  ///
  /// In en, this message translates to:
  /// **'Change'**
  String get tvSettingsChange;

  /// Key hint in TV Settings: Back returns to the section list.
  ///
  /// In en, this message translates to:
  /// **'Sections'**
  String get tvSettingsSections;

  /// Tag on a source that is too big for the free storage.
  ///
  /// In en, this message translates to:
  /// **'Won\'t fit'**
  String get sourceTooBig;

  /// TV: tag on a source whose video format the TV box cannot decode in hardware (greyed out, not picked).
  ///
  /// In en, this message translates to:
  /// **'Won\'t play on this TV'**
  String get sourceCantDecode;

  /// Tooltip of a source that is too big for the free storage.
  ///
  /// In en, this message translates to:
  /// **'Too big for the free storage on this device'**
  String get sourceTooBigHint;

  /// A stream couldn't start: the file doesn't fit on the device.
  ///
  /// In en, this message translates to:
  /// **'Not enough storage: this video needs {needed}, only {available} free.'**
  String notEnoughSpace(String needed, String available);

  /// Player card headline when a stream doesn't fit on the device.
  ///
  /// In en, this message translates to:
  /// **'Not enough storage'**
  String get stallNoSpace;

  /// Player card when no other source fits the free storage.
  ///
  /// In en, this message translates to:
  /// **'No smaller source fits. Clear the cache in Settings to free up space.'**
  String get noSmallerSourceFits;

  /// Free space on the device, next to the cache size in Settings.
  ///
  /// In en, this message translates to:
  /// **'{size} free'**
  String storageFree(String size);

  /// No description provided for @audioDelay.
  ///
  /// In en, this message translates to:
  /// **'Audio delay'**
  String get audioDelay;

  /// No description provided for @audioDelayValue.
  ///
  /// In en, this message translates to:
  /// **'{offset} ms'**
  String audioDelayValue(String offset);

  /// No description provided for @miniPlayer.
  ///
  /// In en, this message translates to:
  /// **'Mini player'**
  String get miniPlayer;

  /// No description provided for @restorePlayer.
  ///
  /// In en, this message translates to:
  /// **'Restore player'**
  String get restorePlayer;

  /// TV player: time of day when the video ends.
  ///
  /// In en, this message translates to:
  /// **'Ends at {time}'**
  String tvPlayerEndsAt(String time);

  /// No description provided for @tvPlayerBack10.
  ///
  /// In en, this message translates to:
  /// **'Back 10 seconds'**
  String get tvPlayerBack10;

  /// No description provided for @tvPlayerForward10.
  ///
  /// In en, this message translates to:
  /// **'Forward 10 seconds'**
  String get tvPlayerForward10;

  /// Remote key hint for the Left and Right keys.
  ///
  /// In en, this message translates to:
  /// **'← →'**
  String get tvKeyLeftRight;

  /// No description provided for @tvHintSeek.
  ///
  /// In en, this message translates to:
  /// **'Seek'**
  String get tvHintSeek;

  /// No description provided for @tvHintHide.
  ///
  /// In en, this message translates to:
  /// **'Hide'**
  String get tvHintHide;

  /// No description provided for @tvPlayerSubtitleLook.
  ///
  /// In en, this message translates to:
  /// **'Subtitle look'**
  String get tvPlayerSubtitleLook;

  /// No description provided for @tvPlayerSubtitleDelay.
  ///
  /// In en, this message translates to:
  /// **'Subtitle timing'**
  String get tvPlayerSubtitleDelay;

  /// Under a TV panel row whose value Left/Right change.
  ///
  /// In en, this message translates to:
  /// **'← → change · OK resets'**
  String get tvPlayerStepHint;

  /// No description provided for @playerVolume.
  ///
  /// In en, this message translates to:
  /// **'Volume'**
  String get playerVolume;

  /// No description provided for @dialogueBoost.
  ///
  /// In en, this message translates to:
  /// **'Dialogue boost'**
  String get dialogueBoost;

  /// No description provided for @dialogueBoostOff.
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get dialogueBoostOff;

  /// No description provided for @dialogueBoostLow.
  ///
  /// In en, this message translates to:
  /// **'Low'**
  String get dialogueBoostLow;

  /// No description provided for @dialogueBoostMedium.
  ///
  /// In en, this message translates to:
  /// **'Medium'**
  String get dialogueBoostMedium;

  /// No description provided for @dialogueBoostHigh.
  ///
  /// In en, this message translates to:
  /// **'High'**
  String get dialogueBoostHigh;

  /// No description provided for @dialogueBoostPassthrough.
  ///
  /// In en, this message translates to:
  /// **'Turn off audio passthrough to use dialogue boost.'**
  String get dialogueBoostPassthrough;

  /// No description provided for @playerVolumeHint.
  ///
  /// In en, this message translates to:
  /// **'Above 100% makes quiet audio louder. You can also swipe up or down on the right half of the video.'**
  String get playerVolumeHint;

  /// No description provided for @playerVolumeReset.
  ///
  /// In en, this message translates to:
  /// **'Back to 100%'**
  String get playerVolumeReset;

  /// TV on-screen keyboard: the space key.
  ///
  /// In en, this message translates to:
  /// **'Space'**
  String get tvKeyboardSpace;

  /// TV on-screen keyboard: deletes the last character.
  ///
  /// In en, this message translates to:
  /// **'Delete'**
  String get tvKeyboardDelete;

  /// TV on-screen keyboard: clears the whole text.
  ///
  /// In en, this message translates to:
  /// **'Clear'**
  String get tvKeyboardClear;

  /// TV on-screen keyboard: switches between lower and upper case.
  ///
  /// In en, this message translates to:
  /// **'Shift'**
  String get tvKeyboardShift;

  /// TV on-screen keyboard: shows the symbols page.
  ///
  /// In en, this message translates to:
  /// **'Symbols'**
  String get tvKeyboardSymbols;

  /// TV on-screen keyboard: shows the accented letters page.
  ///
  /// In en, this message translates to:
  /// **'Accented letters'**
  String get tvKeyboardAccents;

  /// TV on-screen keyboard: back to the letters page.
  ///
  /// In en, this message translates to:
  /// **'Letters'**
  String get tvKeyboardLetters;

  /// TV on-screen keyboard: switches to the television's own keyboard.
  ///
  /// In en, this message translates to:
  /// **'TV keyboard'**
  String get tvKeyboardSystem;

  /// TV on-screen keyboard: finishes typing in a text field.
  ///
  /// In en, this message translates to:
  /// **'Done'**
  String get tvKeyboardDone;

  /// TV on-screen keyboard: finishes typing and searches.
  ///
  /// In en, this message translates to:
  /// **'Search'**
  String get tvKeyboardSearch;

  /// TV on-screen keyboard: hint for the key that opens the television's own keyboard.
  ///
  /// In en, this message translates to:
  /// **'The TV\'s own keyboard (voice, other languages)'**
  String get tvKeyboardHintSystem;

  /// No description provided for @phoneSetupTitle.
  ///
  /// In en, this message translates to:
  /// **'Set up from your phone'**
  String get phoneSetupTitle;

  /// No description provided for @phoneSetupSubtitle.
  ///
  /// In en, this message translates to:
  /// **'Add sources and set up TMDB, Trakt and OpenSubtitles with your phone\'s keyboard'**
  String get phoneSetupSubtitle;

  /// No description provided for @phoneSetupScan.
  ///
  /// In en, this message translates to:
  /// **'Scan this code with your phone\'s camera. The phone must be on the same Wi-Fi as this TV.'**
  String get phoneSetupScan;

  /// No description provided for @phoneSetupOrOpen.
  ///
  /// In en, this message translates to:
  /// **'Or open this address in the phone\'s browser:'**
  String get phoneSetupOrOpen;

  /// No description provided for @phoneSetupStarting.
  ///
  /// In en, this message translates to:
  /// **'Opening the setup page…'**
  String get phoneSetupStarting;

  /// No description provided for @phoneSetupFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t open the setup page: {error}'**
  String phoneSetupFailed(String error);

  /// No description provided for @phoneSetupExpired.
  ///
  /// In en, this message translates to:
  /// **'The setup page closed after 30 minutes without use.'**
  String get phoneSetupExpired;

  /// No description provided for @phoneSetupRestart.
  ///
  /// In en, this message translates to:
  /// **'Show a new code'**
  String get phoneSetupRestart;

  /// No description provided for @phoneSetupNotSetUp.
  ///
  /// In en, this message translates to:
  /// **'Not set up'**
  String get phoneSetupNotSetUp;

  /// No description provided for @phoneSetupClientIdSaved.
  ///
  /// In en, this message translates to:
  /// **'Client ID saved, not signed in yet'**
  String get phoneSetupClientIdSaved;

  /// No description provided for @phoneSetupApiKeyReady.
  ///
  /// In en, this message translates to:
  /// **'Ready, not signed in'**
  String get phoneSetupApiKeyReady;

  /// No description provided for @phonePageConnected.
  ///
  /// In en, this message translates to:
  /// **'Connected to the TV'**
  String get phonePageConnected;

  /// No description provided for @phonePageClosed.
  ///
  /// In en, this message translates to:
  /// **'The setup screen on the TV is closed. Open it again and scan the new code.'**
  String get phonePageClosed;

  /// No description provided for @phonePageUnreachable.
  ///
  /// In en, this message translates to:
  /// **'The TV didn\'t answer. Is its setup screen still open?'**
  String get phonePageUnreachable;

  /// No description provided for @phonePageReload.
  ///
  /// In en, this message translates to:
  /// **'Reload this page to see changes.'**
  String get phonePageReload;

  /// No description provided for @phonePageOptional.
  ///
  /// In en, this message translates to:
  /// **'Optional'**
  String get phonePageOptional;

  /// No description provided for @phonePageTmdbBuiltIn.
  ///
  /// In en, this message translates to:
  /// **'Using the built-in token'**
  String get phonePageTmdbBuiltIn;

  /// No description provided for @phonePageTmdbOwn.
  ///
  /// In en, this message translates to:
  /// **'Using your token'**
  String get phonePageTmdbOwn;

  /// No description provided for @phonePageTmdbCinemeta.
  ///
  /// In en, this message translates to:
  /// **'Not in use: titles come from Cinemeta'**
  String get phonePageTmdbCinemeta;

  /// No description provided for @phonePageTmdbHelp.
  ///
  /// In en, this message translates to:
  /// **'1. Sign in at TMDB and copy your API Read Access Token (the long one).'**
  String get phonePageTmdbHelp;

  /// No description provided for @phonePageTmdbPaste.
  ///
  /// In en, this message translates to:
  /// **'2. Paste it here'**
  String get phonePageTmdbPaste;

  /// No description provided for @phonePageTmdbOpen.
  ///
  /// In en, this message translates to:
  /// **'Open TMDB\'s API page'**
  String get phonePageTmdbOpen;

  /// No description provided for @phonePageTmdbSave.
  ///
  /// In en, this message translates to:
  /// **'Check and use it'**
  String get phonePageTmdbSave;

  /// No description provided for @phonePageTraktStarting.
  ///
  /// In en, this message translates to:
  /// **'Asking Trakt for a code…'**
  String get phonePageTraktStarting;

  /// No description provided for @phonePageTraktWaiting.
  ///
  /// In en, this message translates to:
  /// **'Waiting for your approval'**
  String get phonePageTraktWaiting;

  /// No description provided for @phonePageTraktDone.
  ///
  /// In en, this message translates to:
  /// **'All set. The TV is adding your history.'**
  String get phonePageTraktDone;

  /// No description provided for @phonePageTraktConnectedHelp.
  ///
  /// In en, this message translates to:
  /// **'The TV keeps your history and favorites in step with Trakt. To disconnect, open Settings → Accounts on the TV.'**
  String get phonePageTraktConnectedHelp;

  /// No description provided for @phoneSetupConnected.
  ///
  /// In en, this message translates to:
  /// **'Phone connected'**
  String get phoneSetupConnected;

  /// No description provided for @phoneSetupContinue.
  ///
  /// In en, this message translates to:
  /// **'Continue on the phone. Changes show up here right away.'**
  String get phoneSetupContinue;

  /// No description provided for @phoneSetupShowCode.
  ///
  /// In en, this message translates to:
  /// **'Show the QR code'**
  String get phoneSetupShowCode;

  /// No description provided for @phoneSetupCodeFilled.
  ///
  /// In en, this message translates to:
  /// **'Already filled in on the phone'**
  String get phoneSetupCodeFilled;

  /// No description provided for @tvOwnTokenType.
  ///
  /// In en, this message translates to:
  /// **'Type or remove the token here'**
  String get tvOwnTokenType;

  /// No description provided for @phonePageTraktRefused.
  ///
  /// In en, this message translates to:
  /// **'Trakt doesn\'t know this Client ID. Copy it again from your app on Trakt.'**
  String get phonePageTraktRefused;

  /// No description provided for @phonePageAddonFailed.
  ///
  /// In en, this message translates to:
  /// **'The TV can\'t open that address. Paste the addon\'s full address, starting with https://.'**
  String get phonePageAddonFailed;

  /// No description provided for @phonePageOffline.
  ///
  /// In en, this message translates to:
  /// **'The TV can\'t connect. Check its internet connection and try again.'**
  String get phonePageOffline;

  /// No description provided for @phonePageIntro.
  ///
  /// In en, this message translates to:
  /// **'Type here instead of with the TV remote. What you save goes straight to the TV.'**
  String get phonePageIntro;

  /// No description provided for @phonePageTraktSignInHelp.
  ///
  /// In en, this message translates to:
  /// **'The code is filled in for you. If Trakt asks for it:'**
  String get phonePageTraktSignInHelp;

  /// No description provided for @phonePageTraktOpen.
  ///
  /// In en, this message translates to:
  /// **'Allow on Trakt'**
  String get phonePageTraktOpen;

  /// No description provided for @phonePageTraktChangeClientId.
  ///
  /// In en, this message translates to:
  /// **'Use a different Client ID'**
  String get phonePageTraktChangeClientId;

  /// No description provided for @phonePageOsHelp.
  ///
  /// In en, this message translates to:
  /// **'Optional: subtitles work without it. With a free API key from opensubtitles.com/consumers (and your account to download more each day), subtitles come from OpenSubtitles.com directly.'**
  String get phonePageOsHelp;

  /// No description provided for @phonePageApiKey.
  ///
  /// In en, this message translates to:
  /// **'API key'**
  String get phonePageApiKey;

  /// No description provided for @phonePageSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved on the TV.'**
  String get phonePageSaved;

  /// No description provided for @phonePageFillIn.
  ///
  /// In en, this message translates to:
  /// **'Fill in the field first.'**
  String get phonePageFillIn;

  /// No description provided for @phonePageFooter.
  ///
  /// In en, this message translates to:
  /// **'This page works only while the setup screen is open on the TV.'**
  String get phonePageFooter;

  /// No description provided for @phonePageTraktAfter.
  ///
  /// In en, this message translates to:
  /// **'The TV then connects by itself.'**
  String get phonePageTraktAfter;

  /// No description provided for @phoneSetupTraktCode.
  ///
  /// In en, this message translates to:
  /// **'Enter {code} at {url}'**
  String phoneSetupTraktCode(String code, String url);

  /// No description provided for @tvTraktDisconnectTitle.
  ///
  /// In en, this message translates to:
  /// **'Disconnect Trakt?'**
  String get tvTraktDisconnectTitle;

  /// No description provided for @tvTraktDisconnectBody.
  ///
  /// In en, this message translates to:
  /// **'This TV stops telling Trakt what you watch. You can connect again with Set up from your phone.'**
  String get tvTraktDisconnectBody;

  /// No description provided for @tvOsSignOutTitle.
  ///
  /// In en, this message translates to:
  /// **'Sign out of OpenSubtitles.com?'**
  String get tvOsSignOutTitle;

  /// No description provided for @tvOsSignOutBody.
  ///
  /// In en, this message translates to:
  /// **'Subtitles keep working without an account, with fewer downloads a day.'**
  String get tvOsSignOutBody;

  /// No description provided for @tvTraktSyncing.
  ///
  /// In en, this message translates to:
  /// **'Syncing with Trakt…'**
  String get tvTraktSyncing;

  /// No description provided for @phonePageAddAddonHelp.
  ///
  /// In en, this message translates to:
  /// **'Paste an addon\'s address (its manifest URL). It is added where its manifest says: streams or subtitles.'**
  String get phonePageAddAddonHelp;

  /// No description provided for @phonePageAddonAddress.
  ///
  /// In en, this message translates to:
  /// **'Addon address'**
  String get phonePageAddonAddress;

  /// No description provided for @phonePageImportLabel.
  ///
  /// In en, this message translates to:
  /// **'JSON or bundle address'**
  String get phonePageImportLabel;

  /// No description provided for @phonePageInstalled.
  ///
  /// In en, this message translates to:
  /// **'Installed'**
  String get phonePageInstalled;

  /// No description provided for @phonePageNoStream.
  ///
  /// In en, this message translates to:
  /// **'No stream addon yet: nothing plays until you add one.'**
  String get phonePageNoStream;

  /// No description provided for @phonePageRemove.
  ///
  /// In en, this message translates to:
  /// **'Remove'**
  String get phonePageRemove;

  /// No description provided for @phoneSetupSourcesCount.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{No stream addon} =1{1 stream addon} other{{count} stream addons}}'**
  String phoneSetupSourcesCount(int count);

  /// Cast error shown after "Remote error:" when the TV or Chromecast stopped answering; lowercase start.
  ///
  /// In en, this message translates to:
  /// **'the device didn\'t answer in time'**
  String get castErrorNoAnswer;

  /// Settings → About: heading of the on-device error log panel.
  ///
  /// In en, this message translates to:
  /// **'Error log'**
  String get errorLogTitle;

  /// Settings → About: how many entries the error log holds.
  ///
  /// In en, this message translates to:
  /// **'{count, plural, =0{No errors logged} =1{1 error logged} other{{count} errors logged}}'**
  String errorLogCount(int count);

  /// Settings → About: what the error log is (desktop and phones).
  ///
  /// In en, this message translates to:
  /// **'Only severity, operation and failure codes are saved on this device. No personal or addon details are recorded. Copy includes the app version, recent codes, repeat counts and suggested checks.'**
  String get errorLogSubtitle;

  /// Settings → About on Android TV: what the error log is (no copy button there).
  ///
  /// In en, this message translates to:
  /// **'Only severity, operation and failure codes are saved on this TV. No personal or addon details are recorded.'**
  String get errorLogSubtitleTv;

  /// Button: copy the error log to the clipboard.
  ///
  /// In en, this message translates to:
  /// **'Copy log'**
  String get errorLogCopy;

  /// Shown after the error log was copied.
  ///
  /// In en, this message translates to:
  /// **'Error log copied to the clipboard.'**
  String get errorLogCopied;

  /// Button: delete every entry of the error log.
  ///
  /// In en, this message translates to:
  /// **'Clear log'**
  String get errorLogClear;

  /// Shown after the error log was cleared.
  ///
  /// In en, this message translates to:
  /// **'Error log cleared.'**
  String get errorLogCleared;

  /// Shortcuts reference: the I key in the desktop player.
  ///
  /// In en, this message translates to:
  /// **'Show / hide playback stats'**
  String get shortcutPlaybackStats;

  /// Heading of the desktop player's stats panel (key I).
  ///
  /// In en, this message translates to:
  /// **'Playback stats'**
  String get playbackStatsTitle;

  /// No description provided for @playbackStatsResolution.
  ///
  /// In en, this message translates to:
  /// **'Resolution'**
  String get playbackStatsResolution;

  /// No description provided for @playbackStatsFrameRate.
  ///
  /// In en, this message translates to:
  /// **'Frame rate'**
  String get playbackStatsFrameRate;

  /// No description provided for @playbackStatsFps.
  ///
  /// In en, this message translates to:
  /// **'{fps} fps'**
  String playbackStatsFps(double fps);

  /// No description provided for @playbackStatsVideo.
  ///
  /// In en, this message translates to:
  /// **'Video'**
  String get playbackStatsVideo;

  /// No description provided for @playbackStatsDecoder.
  ///
  /// In en, this message translates to:
  /// **'Decoder'**
  String get playbackStatsDecoder;

  /// Stats panel: video decoded by the CPU, no hardware decoder.
  ///
  /// In en, this message translates to:
  /// **'Software'**
  String get playbackStatsSoftwareDecoder;

  /// Stats panel: frames shown too late and dropped.
  ///
  /// In en, this message translates to:
  /// **'Dropped frames'**
  String get playbackStatsDropped;

  /// Stats panel: frames the decoder skipped to catch up.
  ///
  /// In en, this message translates to:
  /// **'Skipped by decoder'**
  String get playbackStatsDecoderDropped;

  /// Stats panel: seconds of video read ahead of the playing position.
  ///
  /// In en, this message translates to:
  /// **'Buffered ahead'**
  String get playbackStatsBuffered;

  /// No description provided for @playbackStatsSeconds.
  ///
  /// In en, this message translates to:
  /// **'{seconds} s'**
  String playbackStatsSeconds(double seconds);

  /// Stats panel: playback paused until more torrent data arrives (follows the seconds, lower case).
  ///
  /// In en, this message translates to:
  /// **'waiting for data'**
  String get playbackStatsWaiting;

  /// No description provided for @playbackStatsDownload.
  ///
  /// In en, this message translates to:
  /// **'Download'**
  String get playbackStatsDownload;

  /// No description provided for @playbackStatsPeers.
  ///
  /// In en, this message translates to:
  /// **'Peers'**
  String get playbackStatsPeers;

  /// Stats panel: share of the playing file already downloaded.
  ///
  /// In en, this message translates to:
  /// **'On disk'**
  String get playbackStatsOnDisk;

  /// No description provided for @playbackStatsPercent.
  ///
  /// In en, this message translates to:
  /// **'{percent}%'**
  String playbackStatsPercent(int percent);

  /// Subtitle Sync tab button: fits the subtitle timing to the speech in the video.
  ///
  /// In en, this message translates to:
  /// **'Sync automatically'**
  String get subtitleAutoSync;

  /// Shown on the sync button while it works.
  ///
  /// In en, this message translates to:
  /// **'Listening to the dialogue…'**
  String get subtitleAutoSyncBusy;

  /// Under the sync button.
  ///
  /// In en, this message translates to:
  /// **'Matches the subtitles to the speech in the part of the video that is already downloaded.'**
  String get subtitleAutoSyncHint;

  /// Puts back the subtitle timing from before the automatic sync.
  ///
  /// In en, this message translates to:
  /// **'Undo sync'**
  String get subtitleAutoSyncUndo;

  /// No description provided for @osdSubtitlesSynced.
  ///
  /// In en, this message translates to:
  /// **'Subtitles synced: {offset}s'**
  String osdSubtitlesSynced(String offset);

  /// The subtitles were made for another frame rate (e.g. 25 fps) and were sped up or slowed down to match.
  ///
  /// In en, this message translates to:
  /// **'Subtitles synced: {offset}s, frame rate fixed'**
  String osdSubtitlesSyncedRate(String offset);

  /// No description provided for @osdSubtitlesAlreadyInSync.
  ///
  /// In en, this message translates to:
  /// **'The subtitles already match the dialogue'**
  String get osdSubtitlesAlreadyInSync;

  /// No description provided for @osdSubtitleSyncNoFit.
  ///
  /// In en, this message translates to:
  /// **'No better timing found for these subtitles'**
  String get osdSubtitleSyncNoFit;

  /// No description provided for @osdSubtitleSyncNotEnoughSpeech.
  ///
  /// In en, this message translates to:
  /// **'Too little dialogue here to sync. Try again during a conversation'**
  String get osdSubtitleSyncNotEnoughSpeech;

  /// No description provided for @osdSubtitleSyncNeedsDownload.
  ///
  /// In en, this message translates to:
  /// **'Let a few more minutes download around this point, then try again'**
  String get osdSubtitleSyncNeedsDownload;

  /// No description provided for @osdSubtitleSyncFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t sync the subtitles'**
  String get osdSubtitleSyncFailed;

  /// No description provided for @osdSubtitleSyncUndone.
  ///
  /// In en, this message translates to:
  /// **'Subtitle timing restored'**
  String get osdSubtitleSyncUndone;

  /// Settings section title
  ///
  /// In en, this message translates to:
  /// **'Recommendations'**
  String get settingsRecommendations;

  /// One-line description under the Settings > Recommendations heading
  ///
  /// In en, this message translates to:
  /// **'What shapes your personal picks on Home.'**
  String get settingsDescRecommendations;

  /// Scope chip: weights shared by movie and series picks
  ///
  /// In en, this message translates to:
  /// **'All picks'**
  String get recScopeShared;

  /// No description provided for @recScopeMovies.
  ///
  /// In en, this message translates to:
  /// **'Movies'**
  String get recScopeMovies;

  /// No description provided for @recScopeShows.
  ///
  /// In en, this message translates to:
  /// **'Series'**
  String get recScopeShows;

  /// No description provided for @recScopeFollowsShared.
  ///
  /// In en, this message translates to:
  /// **'Uses the settings for all picks.'**
  String get recScopeFollowsShared;

  /// No description provided for @recScopeOwn.
  ///
  /// In en, this message translates to:
  /// **'Own settings for this kind.'**
  String get recScopeOwn;

  /// No description provided for @recSharedMoviesOnly.
  ///
  /// In en, this message translates to:
  /// **'These weights apply only to movies. Series use their own settings.'**
  String get recSharedMoviesOnly;

  /// No description provided for @recSharedSeriesOnly.
  ///
  /// In en, this message translates to:
  /// **'These weights apply only to series. Movies use their own settings.'**
  String get recSharedSeriesOnly;

  /// No description provided for @recSharedNeither.
  ///
  /// In en, this message translates to:
  /// **'Movies and series both use their own settings. Select Movies or Series to change them.'**
  String get recSharedNeither;

  /// Button: drop the movie/series override
  ///
  /// In en, this message translates to:
  /// **'Use the settings for all picks'**
  String get recFollowShared;

  /// No description provided for @recSignalThemes.
  ///
  /// In en, this message translates to:
  /// **'Themes'**
  String get recSignalThemes;

  /// No description provided for @recSignalThemesDesc.
  ///
  /// In en, this message translates to:
  /// **'Subjects like heists, vampires or space.'**
  String get recSignalThemesDesc;

  /// No description provided for @recSignalGenres.
  ///
  /// In en, this message translates to:
  /// **'Genres'**
  String get recSignalGenres;

  /// No description provided for @recSignalGenresDesc.
  ///
  /// In en, this message translates to:
  /// **'The genres you watch most.'**
  String get recSignalGenresDesc;

  /// No description provided for @recSignalMakers.
  ///
  /// In en, this message translates to:
  /// **'Directors and creators'**
  String get recSignalMakers;

  /// No description provided for @recSignalMakersDesc.
  ///
  /// In en, this message translates to:
  /// **'People behind titles you watched.'**
  String get recSignalMakersDesc;

  /// No description provided for @recSignalCast.
  ///
  /// In en, this message translates to:
  /// **'Cast'**
  String get recSignalCast;

  /// No description provided for @recSignalCastDesc.
  ///
  /// In en, this message translates to:
  /// **'Actors you keep watching.'**
  String get recSignalCastDesc;

  /// No description provided for @recSignalEra.
  ///
  /// In en, this message translates to:
  /// **'Era'**
  String get recSignalEra;

  /// No description provided for @recSignalEraDesc.
  ///
  /// In en, this message translates to:
  /// **'Release years like the ones you watch.'**
  String get recSignalEraDesc;

  /// No description provided for @recSignalRating.
  ///
  /// In en, this message translates to:
  /// **'Rating'**
  String get recSignalRating;

  /// No description provided for @recSignalRatingDesc.
  ///
  /// In en, this message translates to:
  /// **'Ratings compared with what you usually pick.'**
  String get recSignalRatingDesc;

  /// No description provided for @recFamiliarity.
  ///
  /// In en, this message translates to:
  /// **'Familiarity'**
  String get recFamiliarity;

  /// No description provided for @recFamiliarityDesc.
  ///
  /// In en, this message translates to:
  /// **'Lesser-known titles or popular ones.'**
  String get recFamiliarityDesc;

  /// Signal weight step 0
  ///
  /// In en, this message translates to:
  /// **'Off'**
  String get recLevelOff;

  /// No description provided for @recLevelLess.
  ///
  /// In en, this message translates to:
  /// **'Less'**
  String get recLevelLess;

  /// No description provided for @recLevelStandard.
  ///
  /// In en, this message translates to:
  /// **'Standard'**
  String get recLevelStandard;

  /// No description provided for @recLevelMore.
  ///
  /// In en, this message translates to:
  /// **'More'**
  String get recLevelMore;

  /// No description provided for @recLevelMost.
  ///
  /// In en, this message translates to:
  /// **'Most'**
  String get recLevelMost;

  /// No description provided for @recFamiliarityLesser2.
  ///
  /// In en, this message translates to:
  /// **'Mostly lesser-known'**
  String get recFamiliarityLesser2;

  /// No description provided for @recFamiliarityLesser1.
  ///
  /// In en, this message translates to:
  /// **'More lesser-known'**
  String get recFamiliarityLesser1;

  /// No description provided for @recFamiliarityPopular1.
  ///
  /// In en, this message translates to:
  /// **'More popular'**
  String get recFamiliarityPopular1;

  /// No description provided for @recFamiliarityPopular2.
  ///
  /// In en, this message translates to:
  /// **'Mostly popular'**
  String get recFamiliarityPopular2;

  /// No description provided for @recPreview.
  ///
  /// In en, this message translates to:
  /// **'Preview'**
  String get recPreview;

  /// No description provided for @recPreviewHint.
  ///
  /// In en, this message translates to:
  /// **'Re-ranks the titles Home already found. After you apply, Home may find others too.'**
  String get recPreviewHint;

  /// No description provided for @recPreviewEmpty.
  ///
  /// In en, this message translates to:
  /// **'No picks yet. Watch or favorite something first.'**
  String get recPreviewEmpty;

  /// No description provided for @recPreviewCold.
  ///
  /// In en, this message translates to:
  /// **'No cached preview yet. Refresh to load candidates from your catalog.'**
  String get recPreviewCold;

  /// No description provided for @recPreviewRefresh.
  ///
  /// In en, this message translates to:
  /// **'Refresh preview'**
  String get recPreviewRefresh;

  /// No description provided for @recApply.
  ///
  /// In en, this message translates to:
  /// **'Apply'**
  String get recApply;

  /// No description provided for @recRestoreDefaults.
  ///
  /// In en, this message translates to:
  /// **'Restore defaults'**
  String get recRestoreDefaults;

  /// No description provided for @recNoticeSaved.
  ///
  /// In en, this message translates to:
  /// **'Saved. Home now uses these settings.'**
  String get recNoticeSaved;

  /// No description provided for @recNoticeRestored.
  ///
  /// In en, this message translates to:
  /// **'Defaults are staged. Apply to save them.'**
  String get recNoticeRestored;

  /// No description provided for @recNoticeConflict.
  ///
  /// In en, this message translates to:
  /// **'These settings changed elsewhere. Check them and apply again.'**
  String get recNoticeConflict;

  /// No description provided for @recNoticeNewer.
  ///
  /// In en, this message translates to:
  /// **'A newer version of the app saved these settings. They can\'t be changed here.'**
  String get recNoticeNewer;

  /// No description provided for @recNoticeNoContent.
  ///
  /// In en, this message translates to:
  /// **'Keep at least one of themes, genres, directors or cast on.'**
  String get recNoticeNoContent;

  /// No description provided for @recNoticeInvalid.
  ///
  /// In en, this message translates to:
  /// **'These settings can\'t be saved.'**
  String get recNoticeInvalid;

  /// No description provided for @recNoticeError.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t save. Try again.'**
  String get recNoticeError;

  /// No description provided for @recRecency.
  ///
  /// In en, this message translates to:
  /// **'Watching recency'**
  String get recRecency;

  /// No description provided for @recRecencyDesc.
  ///
  /// In en, this message translates to:
  /// **'Favor long-term favorites or what you watched lately.'**
  String get recRecencyDesc;

  /// No description provided for @recRecencyLongTerm2.
  ///
  /// In en, this message translates to:
  /// **'Mostly long-term'**
  String get recRecencyLongTerm2;

  /// No description provided for @recRecencyLongTerm1.
  ///
  /// In en, this message translates to:
  /// **'More long-term'**
  String get recRecencyLongTerm1;

  /// No description provided for @recRecencyRecent1.
  ///
  /// In en, this message translates to:
  /// **'More recent'**
  String get recRecencyRecent1;

  /// No description provided for @recRecencyRecent2.
  ///
  /// In en, this message translates to:
  /// **'Mostly recent'**
  String get recRecencyRecent2;

  /// No description provided for @recIntoMovies.
  ///
  /// In en, this message translates to:
  /// **'Series shaping movie picks'**
  String get recIntoMovies;

  /// No description provided for @recIntoMoviesDesc.
  ///
  /// In en, this message translates to:
  /// **'How much series you watch influence movie picks.'**
  String get recIntoMoviesDesc;

  /// No description provided for @recIntoShows.
  ///
  /// In en, this message translates to:
  /// **'Movies shaping series picks'**
  String get recIntoShows;

  /// No description provided for @recIntoShowsDesc.
  ///
  /// In en, this message translates to:
  /// **'How much movies you watch influence series picks.'**
  String get recIntoShowsDesc;

  /// No description provided for @recHistoryTitle.
  ///
  /// In en, this message translates to:
  /// **'History choices'**
  String get recHistoryTitle;

  /// No description provided for @recHistorySubtitle.
  ///
  /// In en, this message translates to:
  /// **'Pin favorites to emphasize them, or ignore titles watched for someone else.'**
  String get recHistorySubtitle;

  /// No description provided for @recHistoryManage.
  ///
  /// In en, this message translates to:
  /// **'Manage history'**
  String get recHistoryManage;

  /// No description provided for @recHistorySearchHint.
  ///
  /// In en, this message translates to:
  /// **'Search your library…'**
  String get recHistorySearchHint;

  /// No description provided for @recHistoryFilterAll.
  ///
  /// In en, this message translates to:
  /// **'All'**
  String get recHistoryFilterAll;

  /// No description provided for @recHistoryFilterPinned.
  ///
  /// In en, this message translates to:
  /// **'Pinned'**
  String get recHistoryFilterPinned;

  /// No description provided for @recHistoryFilterIgnored.
  ///
  /// In en, this message translates to:
  /// **'Ignored'**
  String get recHistoryFilterIgnored;

  /// No description provided for @recHistoryActionNormal.
  ///
  /// In en, this message translates to:
  /// **'Normal'**
  String get recHistoryActionNormal;

  /// No description provided for @recHistoryActionPin.
  ///
  /// In en, this message translates to:
  /// **'Pin'**
  String get recHistoryActionPin;

  /// No description provided for @recHistoryActionIgnore.
  ///
  /// In en, this message translates to:
  /// **'Ignore'**
  String get recHistoryActionIgnore;

  /// No description provided for @recHistoryCounts.
  ///
  /// In en, this message translates to:
  /// **'{moviePins}/{maxPins} movies pinned · {showPins}/{maxPins} series pinned · {ignored} ignored'**
  String recHistoryCounts(
    int moviePins,
    int showPins,
    int maxPins,
    int ignored,
  );

  /// No description provided for @recHistoryEmpty.
  ///
  /// In en, this message translates to:
  /// **'Nothing in your library yet.'**
  String get recHistoryEmpty;

  /// No description provided for @recHistoryNoMatches.
  ///
  /// In en, this message translates to:
  /// **'No titles match these filters.'**
  String get recHistoryNoMatches;

  /// No description provided for @recHistoryOriginFavorite.
  ///
  /// In en, this message translates to:
  /// **'Favorite'**
  String get recHistoryOriginFavorite;

  /// No description provided for @recHistoryOriginWatched.
  ///
  /// In en, this message translates to:
  /// **'Watched'**
  String get recHistoryOriginWatched;

  /// No description provided for @recHistoryOriginEpisodes.
  ///
  /// In en, this message translates to:
  /// **'Watched episodes'**
  String get recHistoryOriginEpisodes;

  /// No description provided for @recHistoryOriginProgress.
  ///
  /// In en, this message translates to:
  /// **'In progress'**
  String get recHistoryOriginProgress;

  /// No description provided for @recHistoryOriginStale.
  ///
  /// In en, this message translates to:
  /// **'Not in library'**
  String get recHistoryOriginStale;

  /// No description provided for @recHistoryHiddenBadge.
  ///
  /// In en, this message translates to:
  /// **'Hidden'**
  String get recHistoryHiddenBadge;

  /// No description provided for @recHistoryHiddenNote.
  ///
  /// In en, this message translates to:
  /// **'Titles hidden via Not interested stay out of picks even if pinned.'**
  String get recHistoryHiddenNote;

  /// No description provided for @recHistoryLoadMore.
  ///
  /// In en, this message translates to:
  /// **'Show more'**
  String get recHistoryLoadMore;

  /// No description provided for @recSeenPicks.
  ///
  /// In en, this message translates to:
  /// **'Seen picks'**
  String get recSeenPicks;

  /// No description provided for @recSeenPicksDesc.
  ///
  /// In en, this message translates to:
  /// **'Top picks you see for days without opening move down. Ones you keep opening move up. Phoenix remembers both on this device for up to 14 days.'**
  String get recSeenPicksDesc;

  /// No description provided for @recSeenPicksForget.
  ///
  /// In en, this message translates to:
  /// **'Forget seen picks'**
  String get recSeenPicksForget;

  /// No description provided for @recSeenPicksForgotten.
  ///
  /// In en, this message translates to:
  /// **'Forgotten. Home now ranks your picks without them.'**
  String get recSeenPicksForgotten;

  /// No description provided for @recSeenPicksFailed.
  ///
  /// In en, this message translates to:
  /// **'Couldn\'t forget them. Try again.'**
  String get recSeenPicksFailed;

  /// No description provided for @recRestoreConfirmTitle.
  ///
  /// In en, this message translates to:
  /// **'Restore default recommendations?'**
  String get recRestoreConfirmTitle;

  /// No description provided for @recRestoreConfirmBody.
  ///
  /// In en, this message translates to:
  /// **'This stages defaults and clears {weightOverrides} weight overrides, {pins} pinned titles and {ignores} ignored titles. Apply to save.'**
  String recRestoreConfirmBody(int weightOverrides, int pins, int ignores);

  /// No description provided for @recDiscardTitle.
  ///
  /// In en, this message translates to:
  /// **'Discard unsaved changes?'**
  String get recDiscardTitle;

  /// No description provided for @recDiscardBody.
  ///
  /// In en, this message translates to:
  /// **'You have unsaved recommendation settings. Leave without applying?'**
  String get recDiscardBody;

  /// No description provided for @recDiscardAction.
  ///
  /// In en, this message translates to:
  /// **'Discard'**
  String get recDiscardAction;

  /// No description provided for @recKeepEditing.
  ///
  /// In en, this message translates to:
  /// **'Keep editing'**
  String get recKeepEditing;

  /// No description provided for @recPreviewMovedUp.
  ///
  /// In en, this message translates to:
  /// **'Up {places}'**
  String recPreviewMovedUp(int places);

  /// No description provided for @recPreviewMovedDown.
  ///
  /// In en, this message translates to:
  /// **'Down {places}'**
  String recPreviewMovedDown(int places);

  /// No description provided for @recPreviewNew.
  ///
  /// In en, this message translates to:
  /// **'New'**
  String get recPreviewNew;

  /// Counts across the full preview compared with saved picks. New titles are not counted as moved.
  ///
  /// In en, this message translates to:
  /// **'Total {total} · New {added} · Moved {moved}'**
  String recPreviewChanges(int total, int added, int moved);

  /// No description provided for @recPreviewCoverage.
  ///
  /// In en, this message translates to:
  /// **'Using {profiled} of {eligible} library titles.'**
  String recPreviewCoverage(int profiled, int eligible);

  /// No description provided for @recPreviewCoveragePending.
  ///
  /// In en, this message translates to:
  /// **'Using {profiled} of {eligible} library titles so far. Phoenix is looking up the rest.'**
  String recPreviewCoveragePending(int profiled, int eligible, int pending);

  /// No description provided for @recNoticeTooManyPinsMovies.
  ///
  /// In en, this message translates to:
  /// **'At most {maxPins} movies can be pinned.'**
  String recNoticeTooManyPinsMovies(int maxPins);

  /// No description provided for @recNoticeTooManyPinsShows.
  ///
  /// In en, this message translates to:
  /// **'At most {maxPins} series can be pinned.'**
  String recNoticeTooManyPinsShows(int maxPins);

  /// No description provided for @recNoticeTooManyChoices.
  ///
  /// In en, this message translates to:
  /// **'Too many pinned or ignored titles.'**
  String get recNoticeTooManyChoices;

  /// No description provided for @recWhyTitle.
  ///
  /// In en, this message translates to:
  /// **'Why this pick'**
  String get recWhyTitle;

  /// No description provided for @upcoming.
  ///
  /// In en, this message translates to:
  /// **'Upcoming'**
  String get upcoming;

  /// On a movie's page: not released yet, with its release date.
  ///
  /// In en, this message translates to:
  /// **'Upcoming · {date}'**
  String upcomingOn(String date);

  /// Hint in the search field (TMDB mode, where themes can be searched).
  ///
  /// In en, this message translates to:
  /// **'Movies, series, themes…'**
  String get searchFieldHint;

  /// Search results from the user's own library.
  ///
  /// In en, this message translates to:
  /// **'Your titles'**
  String get searchYourTitles;

  /// Search before typing: subjects such as Time travel the user watches.
  ///
  /// In en, this message translates to:
  /// **'Themes you watch'**
  String get searchThemesYouWatch;

  /// Search before typing: subjects such as Time travel, shown when the app knows none the user watches.
  ///
  /// In en, this message translates to:
  /// **'Popular themes'**
  String get searchPopularThemes;

  /// Search results that mix themes, genres and studios to browse by.
  ///
  /// In en, this message translates to:
  /// **'Browse'**
  String get searchBrowse;

  /// Search results: film studios and networks.
  ///
  /// In en, this message translates to:
  /// **'Studios'**
  String get searchStudios;

  /// Search before typing: popular movies and series.
  ///
  /// In en, this message translates to:
  /// **'Trending'**
  String get searchTrending;

  /// At the end of a search result: it is a movie.
  ///
  /// In en, this message translates to:
  /// **'Movie'**
  String get searchTypeMovie;

  /// At the end of a search result: it is one series.
  ///
  /// In en, this message translates to:
  /// **'Series'**
  String get searchTypeSeries;

  /// Last row of the search: opens the search page for the typed text.
  ///
  /// In en, this message translates to:
  /// **'Search for “{text}”'**
  String searchFor(String text);

  /// How much of a started movie or episode is left.
  ///
  /// In en, this message translates to:
  /// **'{minutes} min left'**
  String searchMinutesLeft(String minutes);

  /// Asked after choosing a theme that has both.
  ///
  /// In en, this message translates to:
  /// **'Movies or series?'**
  String get searchMoviesOrSeries;

  /// Search page: shown above the titles this device knows when the online search failed.
  ///
  /// In en, this message translates to:
  /// **'Search didn\'t answer completely, so some titles may be missing.'**
  String get searchSomeMissing;

  /// Search button tooltip; shortcut is the key combination, e.g. Ctrl+S or ⌘S.
  ///
  /// In en, this message translates to:
  /// **'Search ({shortcut})'**
  String searchTooltip(String shortcut);

  /// Removes the theme that filters the Movies or Series page.
  ///
  /// In en, this message translates to:
  /// **'Remove theme'**
  String get removeTheme;

  /// Settings -> Recommendations switch label to hide likely anime series from discovery.
  ///
  /// In en, this message translates to:
  /// **'Hide anime'**
  String get recHideAnime;

  /// Settings -> Recommendations switch description explaining what Hide anime affects.
  ///
  /// In en, this message translates to:
  /// **'Hides likely anime series from browsing and recommendations. You can still find them in search and your library.'**
  String get recHideAnimeDesc;

  /// Button to load the next catalog pages when several pages in a row were filtered out.
  ///
  /// In en, this message translates to:
  /// **'Load more'**
  String get browseLoadMore;

  /// Restore defaults confirmation body when only Hide anime differs from its default.
  ///
  /// In en, this message translates to:
  /// **'Stages default recommendations and turns Hide anime back on. Apply to save.'**
  String get recRestoreConfirmHideAnimeOnly;

  /// Restore defaults confirmation body when both Hide anime and recommendation weights or history choices differ from defaults.
  ///
  /// In en, this message translates to:
  /// **'Stages defaults, turns Hide anime back on, and clears {weightOverrides} weight override(s), {pins} pinned, and {ignores} ignored title(s). Apply to save.'**
  String recRestoreConfirmBodyWithHideAnime(
    int weightOverrides,
    int pins,
    int ignores,
  );
}

class _AppLocalizationsDelegate
    extends LocalizationsDelegate<AppLocalizations> {
  const _AppLocalizationsDelegate();

  @override
  Future<AppLocalizations> load(Locale locale) {
    return SynchronousFuture<AppLocalizations>(lookupAppLocalizations(locale));
  }

  @override
  bool isSupported(Locale locale) =>
      <String>['de', 'en', 'es', 'fr', 'it'].contains(locale.languageCode);

  @override
  bool shouldReload(_AppLocalizationsDelegate old) => false;
}

AppLocalizations lookupAppLocalizations(Locale locale) {
  // Lookup logic when only language code is specified.
  switch (locale.languageCode) {
    case 'de':
      return AppLocalizationsDe();
    case 'en':
      return AppLocalizationsEn();
    case 'es':
      return AppLocalizationsEs();
    case 'fr':
      return AppLocalizationsFr();
    case 'it':
      return AppLocalizationsIt();
  }

  throw FlutterError(
    'AppLocalizations.delegate failed to load unsupported locale "$locale". This is likely '
    'an issue with the localizations generation tool. Please file an issue '
    'on GitHub with a reproducible sample app and the gen-l10n configuration '
    'that was used.',
  );
}
