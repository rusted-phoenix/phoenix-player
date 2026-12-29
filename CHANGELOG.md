# Changelog

What changed in each release of Phoenix Player, newest first. Each version's section is
also its release notes on GitHub.

## [Unreleased]

## [2.1.0] - Unreleased

### Added

- **Hide anime** in Settings → Recommendations (on by default). Hides likely anime series from Series browsing, Trending Series, personal series picks, and series More Like This, while keeping movies, search, details, New episodes, and your library intact. Turn it off and apply to bring them back.
- A new search that works the same everywhere. It finds movies and series from the first letter and forgives typos, and it knows your own titles: what you're watching, your favorites and what you've watched come first. Before you type, it suggests what you're in the middle of and the themes you watch most.
- Search for one of more than 200 themes, such as time travel, supernatural, true stories or sitcoms, for a genre or for a studio, and open Movies or Series with just that. The theme then stands next to the other filters, and one click removes it. Themes need TMDB.
- Windows and macOS: press **Ctrl+S** (**⌘S** on a Mac) or click the search icon to open the search over any page. The arrow keys pick a result and Enter opens it; on a theme, Enter opens Movies and **Shift+Enter** opens Series. If you haven't picked one, Enter shows everything that was found.
- iPhone and Android: the search has its own tab at the bottom.
- Android TV: the search page shows suggestions while the field is empty, and results from the first letter.

### Changed

- **Era** at More or Most gives more weight to release years like the ones you watch. Higher Rating settings and your choice of popular or lesser-known titles also have more influence on personal picks.
- **Cast**, **Directors and creators** and **Themes** at More or Most give familiar people and recurring subjects more influence on your picks and Hidden Gems.
- **More Like This** focuses on the movie or series you open. Only genres, themes, directors or creators, cast and rating help sort close matches. Era, Familiarity, Recency and influence between movies and series no longer change this row.
- **Familiarity** compares titles with the typical popularity of the available picks. Missing popularity data stays neutral. Higher **Themes** settings reward matches on two recurring subjects, and a favorite genre leaves room for cast and creators to break ties in More Like This.
- The recommendation preview follows your Movies or Series settings, shows release years, and counts new and reordered picks across the whole row.
- What you type is now searched on your device. It goes to TMDB (or Cinemeta) only when you press Enter, or when nothing on your device matches. For this, Phoenix loads a list of well-known titles in the background, about 4 MB the first time.
- **Show all movies** and **Show all series** now open the rest on the search page itself. Movies and Series no longer have a search of their own.

### Fixed

- The recommendation preview switches to the row your change affects. All picks explains when movies or series have their own settings, and tapping the current level no longer creates separate settings by accident.
- Windows and macOS: the buttons at the top of the window react at once. Every click used to wait a third of a second.
- A favorite no longer disappears from Favorites after a Trakt sync just because you watched it. Trakt takes watched titles off your watchlist by itself, a series after a single episode, and Phoenix took that for a removal. This also happened when you marked a favorite as watched by mistake and undid it. Favorites that are already gone don't come back by themselves.
- A title you remove on one device and add again on another stays. The next Trakt sync of the first device used to remove it everywhere, and sometimes the two devices went on adding and removing it at every sync.
- Phoenix starts again after its library file was damaged in a way that used to keep it from opening at all. A copy of the damaged file is kept.
- Windows: the library is written out to the disk before it takes the place of the old one, so a power cut just after a change can't damage it.
- A film or episode whose stream breaks off midway, because nobody had the rest for minutes, is no longer marked watched and started over. Phoenix keeps your place, waits there and goes on when the rest arrives.
- When your internet connection was gone for a few minutes, the film goes on within seconds of it being back. It could take several more minutes before.
- Continue Watching no longer shows a black screen without any sign of life while the spot where you stopped is still being downloaded. The loading ring is there again, and so is the offer to switch to another source when nothing arrives.
- A film nobody had any data of for a long time starts once there is some, instead of loading forever.
- The last seconds are also saved when you leave the player by picking another title on the TV's home screen.
- Closing Phoenix during a film saves your place to the second, and so does leaving the app on a phone. It could be up to five seconds back.
- Trakt takes only one change per second. When Phoenix sent several at once, Trakt could refuse some until the next sync, or lose that you finished a movie. Phoenix now sends them one after another in the order you made them, and again if Trakt asks to wait.
- With Trakt, your last tap counts. A favorite you took off again right away, or a series you marked and unmarked as watched, could come back, and what you changed while a sync was running, or without a connection, could be undone by it.
- Trakt no longer counts a movie or episode twice because a sync ran while you were watching its last minutes, or because you restarted Phoenix shortly after.
- Top picks, Hidden gems and New episodes no longer disappear from Home when your PC, phone or TV wakes up on a new day before its network is back. They stay, and Phoenix asks for the new ones again shortly after.
- Home shows the new day's Spotlight, Top 10, New Releases and Top rated when Phoenix stays open overnight or your phone was asleep at midnight. They used to change only after a restart.
- New episodes no longer leaves out a series for the rest of the day because its episode list didn't load once. Phoenix asks for it again shortly after.
- Without a network, pages say to check your internet connection. They used to show a technical message with a web address, which for an addon could include your personal key.
- Keyboards no longer change what you type into Settings (addon addresses, keys and names), or into the search on Android TV with the TV's own keyboard, where "severa" became "several".
- Series that came from Trakt no longer say "0 seasons" in Favorites and Watched on Windows and macOS.
- A double-click or double tap on a poster no longer presses a button of the page it opens. It could mark a movie as watched or add it to Favorites without you noticing. The same goes for menus and for the search window, which closed again at once.
- Double-clicking a heart or eye button in Favorites, Watched or Rediscover no longer removes or marks a second title that shares the same name and missing or identical artwork.
- Quickly switching between episodes or sources and returning to the first one no longer starts playback as if you had double-clicked it.
- Double-clicking buttons that shrink or close a sheet, dialog or filter chip no longer presses the button that slides underneath, opens the player twice, closes the page behind it or stacks confirmation dialogs.
- Removing or pausing a download now updates the Downloads list right away and ignores repeat clicks or older list refreshes until the updated list arrives.
- Windows and macOS: a double-click on something that goes away no longer takes the next one with it. On the trash can of a download it deleted two downloads with their files. The heart in Favorites, the eye in Watched and Rediscover, the **✕** in Continue Watching and the one of an addon did the same.
- Windows and macOS: Phoenix follows the double-click speed you set in the system, also for playing an episode or a source with a double-click.
- An episode whose sources take a while no longer starts by itself over what you opened meanwhile, such as the search, or when you come back later. A movie from Favorites, Watched or Continue Watching no longer opens over what you did meanwhile, or twice.
- Favorites and watched titles from Trakt show up even if you leave Settings while the sync runs, for example right after you connected your account. The same goes for an account you signed out of and an emptied cache.
- Addons imported from a link are no longer lost when you close the import window before it is done.
- The heart and the eye do what they show, also while Phoenix syncs with Trakt. A title the sync had just brought looked unmarked until the sync was through, and pressing its heart then took it off your Favorites, here and on Trakt. What a sync brought now also shows up when the sync breaks off.
- Windows and macOS: **Cancel** in the window that waits for your Trakt sign-in closes only that window. It closed Settings too.
- A window that gets its answer while you close it, such as the one that adds an addon on Android TV, no longer closes the page behind it.
- Windows and macOS: when you quit VLC or mpv while Phoenix shows Downloads, that page stays open. It closed, and left a black player that nothing closed.
- Windows and macOS: a download no longer reports an error when you leave the page before its torrent has answered.
- Windows and macOS: on the Downloads page, the files of a torrent that answers late no longer appear under the one you opened after it.
- Windows and macOS: every season of a long series can be picked. The season buttons ran out of the window when there were many, so the later ones were out of reach.
- Android TV: the eye and heart no longer cover the name of a title that has no picture.
- Android TV: the remote reaches every source that plays, also when a dozen above it don't play on this TV or don't fit. The list opens on the source that Play would use, however far down it is.
- iPhone and Android: scrolling is less work for the phone. For every piece of glass, such as the header, its buttons and the bar at the bottom, it copied and blurred the whole screen in every frame. Now it only draws and blurs what is behind the glass.
- iPhone and Android: the top of a page is clear again when its list gets short or empty, for example after switching from a long Favorites to an empty Watched. It used to stay frosted.
- macOS: scrolling is less work for the Mac, for the same reason: each glass bar at the top used to blur the whole screen in every frame.
- iPhone and Android with large text: the names of buttons, tabs, filters and pages are no longer cut off or written over what is next to them.
- iPhone and Android: when a page is empty or can't load, such as Home without a network, all of its text and buttons can be reached, also with large text or with the phone on its side. **Retry** could lie behind the bar at the bottom.
- iPhone and Android with large text: the names **Movies** and **Series** no longer shrink to nothing beside the sort button.
- iPhone and Android: themes, genres and studios in the search always show their whole name. On small phones and with larger text, long ones ended in "…" or broke in the middle of a word. Where there isn't enough room, **Movies** and **Series** now stand below the name.
- All platforms: the card that appears when a stream is stuck fits its buttons in every language. In Spanish, French and Italian one of them stuck out of the card.
- Every text of the app can now be read whole, in every language and also with large text: headings, the descriptions and buttons in Settings, the facts of a source, the episode list, the questions Phoenix asks and the controls while casting. Some were cut off or ended in "…", on small phones and in **Settings** on a TV even at normal size.
- Windows: starting Phoenix while it's already open brings its window to the front, and a `.torrent` file you double-click opens there. A second copy used to open and could undo what the first one saved, such as favorites or your place in a film. If the open one doesn't answer, Phoenix says so instead of opening another.
- Windows: when the graphics driver hangs, Phoenix now always offers to restart. When it happened right after a click on a quiet page, the window just stayed frozen. Closing the frozen window while Phoenix asks no longer starts Phoenix again.
- Windows: closing Phoenix with the **✕** in its window no longer ends in a crash that Windows records. Closing it with Alt+F4 or from the taskbar was fine.
- Windows and macOS with large text: the buttons of a movie or series no longer cover what is below them, and menus and buttons stay in the window. So does everything on the Downloads page.
- Legacy mode: the year menu of Movies and Series is back once your network is. When Phoenix had started without one, it stayed away until a restart.
- A title whose sources couldn't be looked up, for example without a network, looks for them again when you open it again. It used to say for three minutes that there were none.
- Movies and Series no longer end early, or say that nothing was found, when TMDB doesn't answer for a moment. Scrolling on loads the rest.
- A series whose episodes can't be loaded, for example without a network, no longer says "Finding streams…" on its button. On a TV the page now also says in plain words what is wrong, and the remote starts on **Retry**.
- Windows and macOS: the blurred background of a page, and the one under the text of Home's big card, no longer stays missing when the graphics card was too busy for a moment. A new title's background also shows when the window changes its size just then.

## [2.0.1] - 2026-12-26

### Changed

- Movies and episodes start much sooner, and jumping to a part that isn't downloaded yet takes a moment instead of many seconds. Phoenix now downloads from the point you're watching onwards, and only then the rest. Everyone who shares the video helps with the part you need next, and when one of them is slow, another takes over.
- After a jump, Phoenix also loads the last few seconds before that point, so a short skip back plays at once.
- Long movies in MP4 format start a little sooner.
- Some videos took ten seconds longer to open than others, because Phoenix first waited for people who had long gone offline. They now open just as fast.
- Continue Watching opens right where you stopped. The opening of the video no longer shows up for a moment first.
- The addresses of your addons, which can contain a personal key, are now stored where your sign-ins are: in Windows Credential Manager, the iOS Keychain, or private app storage on Android and macOS. Your addons move over by themselves. On Android they are no longer part of the phone's backup, so on a new phone add them again or import them.

### Fixed

- Playback could stop for a long time when a single slow connection was in charge of the next part of the video, or when someone sent damaged data. Whoever sends damaged data is now dropped.
- The result of a Trakt sync is no longer cut off. Desktop, phone and Android TV now show all of it below the buttons, including which titles Trakt doesn't have and why.
- The Trakt section in **Settings → Accounts** said that a sync never deletes anything. It now says what really happens: a title you remove on one device or on Trakt is removed everywhere.
- When you skipped through most of a movie or episode, watching it once could count as watching it twice, which gave it too much weight in your picks.

## [2.0.0] - 2026-12-25

### Added

- TV: paste your own TMDB token on your phone. The TV checks it and starts using it.
- Connecting Trakt now comes with step-by-step instructions, and one button copies everything Trakt's form needs. The same Client ID works on your computer, phone and TV.
- Tune your picks in **Settings → Recommendations** on desktop, phone and Android TV. Adjust how much themes, genres, directors, creators, cast, era, ratings and recent viewing matter. Choose how much movies influence series picks and vice versa, or steer your picks toward lesser-known or popular titles.
- Pin up to eight movies and eight series to give them more influence, or ignore titles you watched for someone else. Preview new and moved picks before applying changes. You can restore the defaults at any time.
- **New episodes** on Home shows what to watch next when a new episode airs. It follows your favorite series and shows you watched in the past three months, including season premieres for favorites you haven't started. Series pages show the next air date and let you hide a show from this row.
- Choose TMDB, your own TMDB token or Cinemeta under **Settings → Sources & addons → Metadata source**. Phoenix checks your token with TMDB and saves it in secure storage.
- With TMDB, **Hidden gems** highlights highly rated, lesser-known films on Home and explains why each fits your taste. Movie pages show other films in the same collection in release order. More Like This leaves those films out.
- With TMDB, sort movies and series by Popular, Top rated, Newest or Oldest. Filter by genre, studio or network, and year or decade to find picks like top-rated horror from the 1980s.
- The first time Phoenix looks up a large library, a small progress line next to **Top picks for you** shows how many titles your picks already learn from.
- Movies that aren't out yet carry an **Upcoming** badge on every poster, on desktop, phone and Android TV. Their page also shows the release date when it's known, and the badge disappears on release day. When a movie is postponed or brought forward, its page and every poster of it follow, including the ones already on screen. Dates of saved movies are kept up to date.
- When a metadata source stops responding, Home names the service and offers a retry, a shortcut to settings and, for Cinemeta, a quick switch to TMDB.

### Changed

- TV: the setup page on your phone has a new look and updates by itself, and the TV shows each step as you finish it. The Trakt button opens Trakt with the code filled in.
- On iPhone and iPad, movie and series pages and Settings slide in like in other iOS apps, and a swipe from the left edge goes back.
- Recommendations match your main tastes more closely. A few unrelated titles in your history no longer count as an interest of their own, while small interests such as two films by the same director still do.
- With TMDB, More Like This is much more precise. It looks for titles that share the rare, telling subjects of the one you opened instead of a famous actor, a common word or popularity. A drama about a stage actor no longer leads to superhero films. It also compares what the stories are about, so one shared keyword or a broad genre such as Drama no longer decides alone, and fame only helps titles that are really alike. Films from the same era as a classic come first. It also finds titles that TMDB's lists miss through what Wikidata knows about them, so Casablanca now leads to To Have and Have Not. That information comes with the app and needs no extra requests. Related genres count too: a crime film that TMDB doesn't also tag as a thriller is no longer held back by that.
- With Cinemeta, More Like This is more precise too. It picks from many more titles, compares the finer genres and subjects Wikidata knows about them, and gives the rare ones more weight than a broad genre or a high rating. Spin-offs and other titles of the same franchise appear even when their names have nothing in common. Facts about the best-known 33,000 films and series now come with the app, so the row is good the first time you open a title, appears faster and asks Wikidata far less often.
- With Cinemeta, Top picks fit much better too. Phoenix compares your favorites with those built-in facts on your device to find titles about the same subjects, also between movies and series. As before, Wikidata never learns what you watch.
- With TMDB, Top picks searches for titles that share distinctive subjects with your favorites, so more picks fit what you like. A subject few titles share now counts more than a common one. When several favorites share a subject, such as courtroom films, picks lean on it instead of famous titles of the same genre. Each of your interests is searched for, and a smaller one gets its place in the row with titles that really fit it, not just any title of the genre.
- Captions under Top picks are more honest. "Because you watched" names a title only when the pick has something real in common with it, never for a broad genre such as Drama alone. Picks can also name many more subjects, such as World War II, magic or the Wild West, and subjects are called what their titles really have in common.
- With TMDB and a large library, Top picks now also notices subjects you keep coming back to anywhere in your library, not only among your strongest favorites. It looks for more titles about them and ignores subjects that turn up in every big collection, such as superheroes.
- With TMDB, series you like now also find movies about the same subjects for Top picks, and movies find series. You choose how much one influences the other in the recommendation settings.
- TMDB is now the default source for titles, artwork, descriptions and ratings. In this mode, Top rated uses TMDB user scores. Phoenix still ranks recommendations on your device and normally keeps the episode numbers your addons and watch history use.
- Top picks and More Like This no longer suggest movies that aren't out yet. They join in on their release day. When Phoenix learns of a release date while a row is loading or already showing, the next title takes the movie's place, and so it does in the preview under Settings → Recommendations. You still find them in search, lists, collections and your favorites.
- **Forget seen picks** in **Settings → Recommendations** replaces **Reset recommendations** in Storage & cache. Top picks you see for days without opening move down, and this brings them back. It works at once and keeps everything Phoenix has learned from your library.
- With Cinemeta, Featured now follows Popular in the Sort menu.
- On Android TV, **Movies**, **Series**, **Favorites** and **Watched** are made for the big screen: six posters a row, with the selected title's backdrop, rating and synopsis on top. Sorting and filters are behind one **Filters** button, Up from the first row. Back returns to the first title from anywhere in the list, and hold OK on a poster for quick actions.
- On Android TV, search results use the same big posters and details, movies first and series below. While you type, the first results show above the keyboard.
- On Android TV, Home also shows the synopsis of a series.
- Updating takes one press now. **Update now** opens a window with what's new and the progress, and Phoenix restarts into the new version by itself once it's ready. On macOS the separate update window is gone. Close the window and the download goes on: Phoenix tells you when it's ready. It never restarts while something is playing, and Android still asks before it installs.
- **What's new** in the update notice and in **Settings → Updates** shows a version's release notes (in English), on Windows, macOS, phones and tablets. The notice can be closed and waits while you're in the player.
- On Android TV, a new version is now a button at the top right of Home: press Up from the first row, then OK. The same button shows the download and installs it. It replaces the bar at the bottom, which the remote couldn't reach from Home and which stayed on screen.
- On Android TV, holding Left or Right in the player now keeps speeding up: 10 and 30 seconds a step, then 1, 2, 3 and up to 5 minutes. A two-hour film takes about 12 seconds to cross instead of 26. A single press still moves 10 seconds.
- On Android TV, **Sources & addons**, **Updates** and **About** in Settings are made for the remote: one row per addon, setting or action, with details in a side panel. Down scrolls on through the credits, and license texts can be read with the remote too.

### Removed

- Phoenix ignores custom catalog addresses from earlier versions and imported bundles. Your stream and subtitle addons carry over.
- Windows releases now use the installer only. It works without admin rights, keeps your settings, library and downloads, and supports in-app updates.

### Fixed

- TV: after you allow Trakt on your phone, the TV adds your Trakt history right away and says what it added.
- TV: the setup page on your phone no longer closes while you're using it, and the TV's screen stays on meanwhile.
- Signing in to Trakt with a code no longer stops when the connection drops for a moment or Trakt has a short outage.
- **Sync now** names the movies and series it can't find on Trakt and how many episodes that affects, instead of showing only a number. Phoenix also no longer sends them again on every sync: it retries once a week, in case Trakt has added them.
- Back from a movie or series you opened in **More Like This** or a collection returns to the title you came from, one by one, instead of skipping straight to Home or the list.
- Movie and series pages no longer stay without **More Like This** and the collection row after the device slept or the connection dropped for a moment. Phoenix notices a dead connection within seconds, opens a new one and asks again while the page is open.
- When TMDB briefly limits requests, Phoenix waits a few seconds instead of three minutes.
- On Android TV, a search opened with "Show all" in Movies or Series can be cleared again.
- On Android TV, the quality filters in the sources panel are only as wide as their names, and the list no longer runs under the key hints.
- On Android TV, the frame around a selected poster on movie and series pages is no longer cut off at the bottom of the screen.
- On Android TV, the highlighted row in the player's Audio & subtitles panel is no longer cut off at its left and right edges.
- Reopening the app no longer changes your picks when nothing else has changed. Before, nearly equal titles could swap places, and with a large library several picks could differ depending on what loaded first. More Like This keeps its order too.
- A signal you turn off, such as genres, era or ratings, no longer influences your picks at all: not when Phoenix groups the titles you've watched, not when it searches for new ones and not in the captions.
- More like this is complete again moments after a failed request instead of missing titles for half an hour. A title you unwatch or no longer hide returns to the row right away.
- A garbled answer from TMDB or Cinemeta is no longer kept and shown again for up to a week. Phoenix asks again, and also replaces such answers saved by earlier versions.
- Captions under picks no longer shorten a title like "Mission: Impossible - Dead Reckoning" to "Mission".
- Recommendations now learn from your whole library, including titles synced from Trakt, not only the 40 that matter most. Phoenix looks up large libraries once in the background and remembers them after a restart.
- Posters in the recommendation preview are sharp.
- Recommendation previews use cached posters and recover after a failed save or an expired preview.
- On Android TV, discarding recommendation changes now closes Settings without freezing.
- Retrying a failed playback save no longer counts a first viewing as a rewatch. Launching playback with a valid IMDb ID also saves progress.
- Playing a fully downloaded title with "Keep sharing downloaded files" off could, rarely, leave its stream stuck paused.
- On very narrow phones, the buttons on the featured movie no longer run over the edge in Spanish.

## [1.7.0] - 2026-12-19

### Added

- Home has a Rediscover row: movies and series you added to your favorites a while ago and haven't started yet, the ones saved longest ago first.
- When a stream stalls, the next-best source gets ready in the background, and the stall card says when the backup is ready. Switch source then plays at once instead of starting over. If you press it earlier, the switch happens as soon as the backup is ready. If the stalled stream picks up again, or you choose Keep waiting, the backup is closed and what it downloaded is deleted.
- While a stream buffers or is still opening, your other downloads and sharing slow down so it gets the bandwidth. They speed up again once playback has run smoothly for 10 seconds.

### Fixed

- Sync automatically now works on iPhone and Android. Before, it couldn't read the audio there and every attempt gave up.
- Casting from an iPhone or Android phone to a Chromecast no longer fails when the sound has to be converted.

## [1.6.0] - 2026-12-17

### Added

- The seek bar shows in green which parts of the video are already downloaded, including parts further ahead after you skip forward. Partly downloaded stretches look fainter, and what the player has already loaded stays white.
- Press I in the player on Windows and macOS for playback stats: resolution, codec, hardware decoding, dropped frames, how much video is buffered ahead, download speed, peers and how much of the file is downloaded.
- Subtitles can sync themselves to the dialogue. In the Sync tab of the subtitles panel (on TV, under the subtitle delay), Sync automatically listens to the part of the video that is already downloaded and shifts a downloaded or local subtitle file until it matches the speech. It also fixes subtitles made for a different frame rate, which drift further off as the video goes on. Undo puts the old timing back, and choosing another subtitle does the same.

### Fixed

- On TV, the subtitle delay moves in the 0.25 second steps it shows and can be lowered again after raising it. Before, it jumped in half seconds and stuck at +0.5 s.
- On Android TV, a thin green line no longer shows along the bottom or right edge of the picture, and the picture is no longer slightly zoomed to hide it.
- On Android TV, the Audio delay and Dialogue boost rows in Audio & subtitles no longer run into each other.

## [1.5.0] - 2026-12-17

### Added

- Audio delay fixes sound that runs ahead of or behind the picture, for example over Bluetooth headphones or a receiver. Shift it up to 2 seconds either way in the Audio panel.
- Each series remembers the audio track and subtitles you choose, including subtitles off, so the next episode starts the same way. Phoenix looks for the same language first, then the same track name, and uses the track's position when a file labels neither.
- The player shows when the video will end, taking playback speed into account. On Android TV it was already there.
- Mini player on Windows and macOS: keep watching in a small window that stays on top of other apps, then go back to the full window where you left it.
- Drag a magnet link from your browser onto the window on Windows and macOS to open it in Downloads, the same as a .torrent file.
- Copy a troubleshooting report from Settings → About to help us investigate problems. Personal information and addon details stay out of the report and the optional diagnostic console. The app removes older text logs when it starts.

### Fixed

- On Android TV, Audio & subtitles sometimes opened with nothing selected when a video had several audio tracks, and the remote did nothing until you pressed Back. It now always opens on the subtitle that is on.
- When an addon sends only web links (debrid or HTTP streams), which Phoenix doesn't play, the sources list now names that addon instead of just saying no torrents were found.
- Each movie and episode shows its own source search results. When one addon is rate-limited and another sends only web links, you can see both explanations.
- When a torrent or magnet link can't be opened in Downloads, the error is now a short message instead of a long technical trace.
- Errors elsewhere in the app, such as on Home, in Browse, in Settings, on a series page and when online subtitles fail to load, are now short messages too, all shown the same way. Errors that aren't tied to one spot, such as a download that won't start or a change that couldn't be saved, appear in one notice at the bottom of the window.

## [1.4.0] - 2026-12-16

### Added

- Dialogue boost makes voices easier to hear in the built-in player. Choose Low, Medium or High in the Audio panel. Phoenix remembers your choice and mixes 5.1 and 7.1 sound to stereo while boost is on. Turn off audio passthrough to use it.
- Choose “Not interested” to hide a movie or series from recommendations on this device. You can undo it on the title’s page or from the TV card menu.
- Volume boost up to 200% for quiet films. Every video still starts at 100%. On a computer, turn it up past 100% with the volume slider, the mouse wheel or the Up arrow key. On a phone, use the Volume row in the Audio panel or swipe up on the right half of the video. On Android phones and TV boxes, pressing volume up when the volume is already at maximum boosts it further.
- Subtitle files from your computer now have their own Local files list in Audio & subtitles. Load one with the folder button or drop it on the player, and switch back to it any time.

### Changed

- Top Picks balances recent viewing with long-term interests separately for movies and series. It rotates fresh matches, including lesser-known titles and stories that combine your interests, with more specific explanations.
- To reduce repeats, Phoenix remembers which personal picks you see or open on this device for up to 14 days. Reset recommendations clears this activity and keeps your hidden titles.
- More Like This looks for shared storylines and themes, gives low-rated copies less prominence, and shows more variety across directors. Your preferences help sort similar titles.

### Fixed

- Top Picks no longer fills the list with unrelated titles based only on popularity, year or rating. Cached recommendations can load while other titles are still being fetched.
- Picking another subtitle while an online one is still downloading now works. Before, the new pick could be ignored, or the slower download could replace it a moment later.
- On a Mac, the file pickers now open: a .torrent file in Downloads, a subtitle file in the player and the download folder in Settings.

## [1.3.1] - 2026-12-15

### Added

- Torrents also connect over uTP, the connection most other BitTorrent apps prefer, so
  streams find more people to download from and shared downloads reach more people.

### Fixed

- Top picks on Home learn from everything you've watched again, including what came
  from Trakt. Settings → Reset recommendations used to make the picks ignore all your
  earlier history; it now only works the picks out again from scratch. If you reset
  before, your earlier history counts again after this update.
- Trakt: a movie, episode or bookmark removed on one device is now removed on Trakt and
  then on your other devices, instead of coming back at the next sync. A title removed
  while offline is removed from Trakt at the next sync.
- Watched and Bookmarks sort by the date Trakt has for each title, so "Recently added"
  shows the same order on every device. Titles added at the same moment are sorted by
  name.
- Saved downloads stay protected if the download list is missing or damaged.
- Trakt sync defers changes when history is incomplete. Removing an episode no
  longer causes the whole show to be sent again. Recommendations use the
  original watch dates when Trakt supplies them.
- Episode selection recognizes underscores. If a numbered pack lacks a match,
  the player asks which file to use. Moving to a preloaded episode releases the
  previous stream, including when both episodes share a torrent.
- Playback saves run in the background. A failed save is reported and can be retried.
- A disconnected TV stops advancing watch progress. A failed cast can fall back
  to local playback, and closing the player during connection stops the late cast.
- Seeking during cast conversion does less disk work. If conversion cannot
  start, the player gets an immediate error.
- Changing unrelated settings preserves cached results. Removed providers can
  no longer refill the cache, and subtitle choices are consistent across searches.
- Browse drops repeated results, stops on duplicate pages and releases old searches.
- Android prevents repeated install attempts while the system prompt is open.
- The download page shows the version and checksum links for the files offered
  even when a platform's latest build is from an earlier release.
- Downloading an episode from a season pack that has no file named for it asks which
  file to download, as the player does, instead of failing.
- Entering a catalog address with accented letters no longer crashes the app.
- On Windows, saving your library no longer fails when a virus scanner briefly holds
  the file.

## [1.3.0] - 2026-12-14

### Added

- Updates now install from inside the app on Windows, Android and macOS. "Update now"
  (in the update notice or Settings → Updates) downloads the new version, checks that it
  really comes from Phoenix Player, and installs it: Windows closes the app, updates it
  and opens it again; Android shows its install prompt (the first time it asks you to
  allow installs from Phoenix Player); macOS opens its update window. On iPhone and with
  the portable Windows zip, the button still opens the download page.

### Changed

- More Like This no longer shows movies and series you've already watched (marked
  watched, or movies you played to the end). Movies you're partway through still show.
- More Like This now knows what a title is about, not only its genres: a vampire film
  brings up other vampire films, a heist film other heists, a zombie series other zombie
  series. To learn these themes the app asks Wikidata about the titles in the public lists
  you browse and the title you open (nothing about you), and remembers the answers, so the
  suggestions show up as quickly as before.
- Your movie and series picks on Home now notice the themes you keep coming back to: watch
  a few vampire films or heist films and more of them show up, with the film they're like
  named under each one. This uses only what the app has already learned on your device;
  nothing about your history is sent anywhere.
- The reason under a pick is shorter ("Like Demon Slayer" instead of "Because you watched
  Demon Slayer: Kimetsu no Yaiba"), so you can read which title it means. Hover it on a
  computer for the full sentence.
- A series and its episodes now stay in step. Marking a series watched also marks all
  its episodes that are out, and watching (or marking) the last one you hadn't seen
  marks the whole series watched. Un-marking an episode takes the series' mark away.
  Series you marked watched before get their episodes checked when you next open them.
- Your movie and series picks on Home now show 30 titles each instead of 20.

### Fixed

- "Keep sharing downloaded files" now really shares: finished movies and episodes upload
  to other people again instead of sitting at 0 connected peers. The app also checks back
  with people it already knows every few minutes.
- Phones and the TV home screen now mark watched and favorite titles on posters the same
  way as the computer app: a watched poster is dimmed with a check mark, and the eye and
  heart show in its corner.

## [1.2.1] - 2026-12-13

### Added

- Trakt: a show you've watched to the end on Trakt (or on another device) is now marked
  watched here too, and a show you mark watched as a whole is sent to Trakt by sync.
- Trakt: the app now syncs in the background while it's open (every 30 minutes and when
  you come back to it), so changes from your other devices show up without restarting.
  Phones and tablets now sync on their own too; before, only computers and TVs did.

### Changed

- macOS: the app no longer asks for access to your keychain when it starts or after an
  update. Your Trakt and OpenSubtitles.com sign-ins are now kept in the app's own private
  storage. After this update macOS may ask one last time while they're moved over; if
  you decline, sign in again in Settings.

### Fixed

- Trakt: watched episodes never came over from Trakt, so series watched on another
  device didn't show up. Trakt changed how it lists watched shows, and the app now asks
  for the episodes the new way.
- Trakt: a sync sent your watched episodes to Trakt again every time, adding extra plays
  to your Trakt history. Marking a whole show watched now adds only the episodes you
  haven't watched yet, and only ones that have aired.
- Trakt: pausing near the end of a film or episode and then closing the player didn't
  mark it watched on Trakt.
- Trakt: films and episodes you cast to a TV or Chromecast now show on Trakt as you
  watch them and count as watched when you finish, like in the player; before, Trakt
  only heard about them at the next sync.
- Trakt: un-marking a show you had marked watched now clears its episodes too, like on
  Trakt; before, the next sync marked it watched again.
- Trakt: when your Trakt sign-in expires, Settings now shows you're signed out and asks
  you to connect again, instead of every sync failing.

## [1.2.0] - 2026-12-13

### Added

- Android TV: sources and addons can be set up from your phone too. The phone page from
  Set up from your phone (now also in Settings → Sources & addons) adds an addon by its
  address, imports a sources bundle (pasted JSON or its address), and lists what's
  installed with a Remove button each.
- Android TV: what you're watching now shows on the TV's own home screen, in the "Play
  next" / "Continue watching" row, and picking it there resumes it in the app. Google TV
  shows that row only for apps Google has approved, so there it may stay empty.

### Changed

- Android TV: "Download next episode in advance" and "Keep sharing downloaded files" are
  gone from TV Settings and always off on TVs. A TV deletes a video when you leave the
  player, so they did little there but add load.
- Casting to a Chromecast starts up to 3 seconds sooner: the TV gets its player ready
  while the film is still being checked.
- When a TV needed a converted copy of a film, the next film of the same kind goes
  straight to the version that played there, without the failed tries first.

### Fixed

- Chromecast: pausing, resuming or jumping no longer fails with "Invalid request
  (INVALID_MEDIA_SESSION_ID)", and the time shown no longer freezes, when the TV had started
  the video anew (for example after a subtitle change). Cast errors now show a short message
  instead of a technical dump.
- Casting: when the TV stops the video by itself (Back or Home on the TV remote, another
  app cast to it, standby, or the film ended), the app now shows it as paused, and Play
  or a jump starts the video on the TV again where you were, instead of showing an
  error.
- Casting: the app no longer hangs on pause, play or jump when the Chromecast stops
  answering (switched off or gone from the Wi-Fi); it gives up after a short wait.
- Casting: quick repeated jumps no longer interrupt each other on the TV.
- Casting a film with 5.1 surround sound to a TV with Chromecast built in failed or took
  very long to start: such TVs refuse surround AAC. The TV now gets the picture as it is
  with the sound mixed down to stereo, and starts playing within seconds.
- A cast no longer stops when the TV drops the connection while a film is loading: it
  tries again, then moves on to a version the TV can play.
- The subtitle Sync tab is no longer cut off on a phone on its side: it scrolls, and
  phones no longer mention keyboard keys there.
- The cast remote on a phone no longer slides under the player's top bar (most of all with
  the phone on its side), and the download status shows once instead of twice.
- Casting an MP4 film whose sound had to be converted: the TV's own progress bar started
  at 0:00 where you began casting and couldn't go back. The TV now shows the whole film
  with the real time, and starts and seeks faster.

## [1.1.0] - 2026-12-11

### Added

- Casting works with videos your Chromecast or TV can't play by itself: Phoenix
  converts them on the fly on Windows and Mac (using the graphics card when it can), and if a
  device still refuses a video it automatically tries a more compatible version. While a
  converted or repackaged video is casting to a Chromecast, the TV shows the film's own
  time and you can jump anywhere in it. DLNA TVs that support it jump within a converted
  video too, also with the TV's own remote; on other DLNA TVs a jump takes a few
  seconds. TVs with Chromecast built in first get HEVC and 4K video in its own quality,
  and a converted version only if they can't play it.
  On a computer whose graphics card can do it, 4K and HDR videos stay 4K and HDR on
  devices that play them.
  Android phones and iPhones now convert too, with the phone's own hardware encoder;
  on Android phones, converted videos are 1080p (videos that only need repackaging keep
  4K and HDR).
- While you cast, your phone's or computer's screen stays on: the video goes to the TV
  from your device, and a phone that locks itself would stop the cast. Keep Phoenix open
  while casting from a phone.
- Subtitles show on Chromecasts and DLNA TVs: the subtitle you chose in the player goes
  to the TV in the forms TVs look for, and a cast panel button lets you switch or turn
  off subtitles while casting. For subtitles built into the video, a downloaded
  subtitle in the same language is sent instead.
- Android TV: sources whose video your TV box can't decode (for example 10-bit HEVC,
  4K, AV1 or Dolby Vision on boxes without the matching decoder) are greyed out and
  marked "Won't play on this TV", and are never picked automatically.
- Chromecasts and TVs are also found on networks that block the usual discovery
  messages, and on iPhone and iPad, through the system's own device search (allow
  Phoenix to find devices on your local network when asked).
- On phones, press and hold a Continue Watching poster to resume it, open its details or
  remove it from the row.
- Settings → Subtitles shows a preview of how subtitles will look in the player, and it
  changes right away as you pick a size, color or style.
- Settings → Network → "Keep sharing downloaded files" (off by default): films and
  episodes that are fully downloaded keep uploading to other people after you stop
  watching and after Phoenix restarts, within your upload limit. The VPN kill switch
  still pauses them. Only offered while "Allow seeding while streaming" is on.
- Android TV: set up Trakt and OpenSubtitles.com from your phone. Settings → Accounts →
  Set up from your phone shows a QR code; scan it and type the details with the phone's
  keyboard instead of the remote. Trakt then signs in with a short code you enter on
  trakt.tv/activate. On TVs, Accounts now just shows whether each account is connected.

### Changed

- Casting 4K HDR videos to a Chromecast or TV that needs them converted is faster, so playback
  and seeking keep up better on slower computers.
- Android TV: the on-screen keyboard uses the QWERTY layout.
- Addon and catalog addresses can be typed without `https://`; it is added for you (on
  computers, phones and TVs).
- Android TV: in the player's Audio & subtitles panel, audio tracks and the subtitle size
  and timing come first, above the subtitle lists, so you no longer scroll past every
  subtitle to reach them.

### Fixed

- Seeking in 4K videos is faster, and pressing skip forward or back several times in a
  row adds up instead of losing presses while the picture catches up.
- Subtitles move up above the controls while they show, and sit a little higher
  otherwise.
- On Windows and Mac, the subtitle color, size and background settings now apply in the
  built-in player.
- On phones and TVs, subtitles use the color, size and background from Settings.
- Player messages such as "+10s" no longer cover the loading spinner.
- On Mac, iPhone, iPad and Android, frosted glass (dialogs, menus, sheets, the top bar,
  the player controls) no longer looks blocky or pixelated.
- Android TV: typing with the remote works on every TV. Search and the text fields in
  Settings open the app's own on-screen keyboard, which the arrows move over; Search
  shows results as you type. A key on it still opens the TV's own keyboard (for voice or
  other languages).
- Casting to a Chromecast no longer fails at once with a long technical error.
- MKV files cast to a DLNA TV are now labelled with both MKV file types that TVs
  use, so TVs that rejected them may play them without conversion.
- Subtitle files saved in older text encodings (such as Windows-1252) are no longer
  left out when casting.
- Full screen on Windows 11 no longer leaves a thin grey line along the screen edges.
- Trakt sync now shows how many items Trakt actually added, says when Trakt couldn't find a
  title, and writes "1 episode" instead of "1 episodes".
- Trakt sync with more than 100 watched movies, shows or watchlist titles no longer sends the
  same titles again on every sync, and now brings in everything from Trakt, not just the first 100.
- Trakt sync no longer sends the same watched episode again on every sync when Trakt lists its
  show under a different ID.
- Downloaded movies and episodes are remembered when you close Phoenix: Continue Watching opens
  them straight away instead of looking for peers first, their Cached badge stays, and they
  still show in Downloads. Downloads that were running carry on when you start Phoenix again.
  With "Keep downloaded files" off, videos you only streamed are cleaned up at the next start.
- On phones, the sources list shows the site a torrent comes from and no longer shows
  "0 peers" for sources that only report seeds, as on Windows and Mac.
- A background download that has finished no longer keeps uploading until you quit
  Phoenix; it now stops like a film you've finished watching (unless you turn on sharing).
- Casting a video that needs converting no longer drops a split second of sound where playback
  runs on into a part converted earlier (for example after seeking back), and the sound is no
  longer a hair behind the picture.
- Importing a sources configuration (Settings → Sources & addons → Import JSON / URL) no
  longer ends in an error screen when the dialog closes.
- Android TV: posters and backdrops on many TVs no longer turn into coloured blocks, and
  the app no longer crashes while you scroll along a row.
- Android TV: 4K films play instead of showing a green picture. Compatibility video mode
  is now on by default on TVs; turn it off only if videos look wrong with it on.

### Removed

- The Cast button on movie and show pages. Start the video and cast from the player
  instead: it sends the subtitle you picked there (including subtitles built into the
  video) and the spot you're at.

## [1.0.0] - 2026-12-04

First public release.
