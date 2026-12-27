# Changelog

## 0.26.0 – 2026-12-27

Articles prepared for reading, on the phone too.

- **DeepSeek** as a third provider beside Claude and Codex: V4.1 Flash with
  your own API key, on the desktop and on Android. Each provider keeps its own
  key; the budget counts both.
- **Android has its own AI:** settings → „KI“: provider, key, style, amount,
  what you use, budget. The key is encrypted with the Android Keystore and is
  in no backup, no sync folder and no log.
- **Android in the background:** fetches and prepares every 3 hours (or every
  hour, or never), only on Wi-Fi and not on a low battery.
- **Your style:** matter-of-fact, simple or casual; short, normal or detailed;
  and a wish of your own. For new articles.
- **Whole articles:** when a feed delivers only a teaser, Brisa fetches the
  article's page once and reads the text from there, also without AI.
- **Faster:** what is on the wall comes first, in small packets side by side.
- **Android tiles:** small tiles show the AI's sentence, and a title without
  AI is no longer cut after eight words. The card shows „Technisch erklärt“
  and the explained terms.

## 0.25.2 – 2026-12-26

- **Android, whose news is it:** each tile starts with the logo and the name
  of its source, above the picture; the age and the dot for unread stand
  below the name. The same line leads each row in „Farben“ and „Suche“, and
  the open card shows the logo, too.
- **What it is about:** the category carries its symbol, and there are eight
  category colors instead of five, so the sixth category no longer looks like
  the first. A tile without a picture shows the symbol of its category.
- **Logos of the sources**, on the phone and the desktop: Brisa takes the
  sharpest one a site offers instead of the first, also those a server sends
  under a wrong type (these were always lost). For a feed that comes from
  another service or links all over the web it asks the right site. White
  logos get a dark ground. Each source is asked once more after the update;
  one without a logo again every day instead of every week.
- **Pictures that stopped coming:** one site that did not answer held up the
  pictures of all others. Now only that site waits.
- **Android:** a site whose certificate comes with a very long revocation list
  (Fortinet) could end the app; it now has the memory for it.

## 0.25.1 – 2026-12-25

- **Android, sync folder in kDrive:** „Der Sync-Ordner ist nicht mehr da“
  right after choosing the folder, though it was there. Brisa asked kDrive for
  five of its six columns; when kDrive answers from its memory it needs all of
  them, failed inside and sent nothing. Brisa now asks as Android's own picker
  does.
- **No answer is not „gone“:** Brisa asks again a few times, then says that
  the folder does not answer. Only the phone's own storage can say that a
  folder is gone. Nothing is deleted in either case.
- **Details to copy** under the sentence on the page „Sync-Ordner“: versions,
  the cloud app, the step and the reason; no names of folders or accounts.
- If the cloud app ends while it is asked, Brisa no longer ends with it.

## 0.25.0 – 2026-12-23

The sync folder on Android: the phone reads what the computer prepared.

- **Settings → „Sync-Ordner“** on the phone: choose the folder in Android's
  own picker (kDrive, Nextcloud, the phone itself; no access to other
  files), „Übernehmen“ or „Zusammenführen“, the last sync, what is wrong in
  one sentence, the device's name, „Ausschalten“.
- **What syncs:** sources, read and unread, colors with their names, the
  settings that apply everywhere, and the AI results of the other devices –
  short titles, „In Kürze“ and „Dringend“ without a key on the phone. Lists
  the app does not show (Status, GitHub, Entwickler) stay untouched.
- **When:** on opening, after a fetch and on leaving the app.
- **Made for cloud apps:** they send files later, look empty without a
  network and list slowly. A file counts as written only once it was read
  back, an empty folder that had files counts as out of reach, and the
  phone's own files always go up whole.
- „Übernehmen“ on the phone does not send what the app had marked as read by
  itself.
- „Dringend“ says why it is empty: with a sync folder nothing concerns you,
  without one it needs a computer.
- In the core all access to the sync folder goes through one interface
  (`sync::Folder`). On the desktop one thing changes: an empty
  `quellen.toml` or `einstellungen.toml` counts as missing, never as
  „everything deleted“.

## 0.24.0 – 2026-12-22

Brisa for Android: an app to read with. On the desktop nothing changes.

- **The wall** in two columns, the big tile first, as on the desktop: the
  core chooses and orders. Rooms on top („Start“, „Leicht“, the
  categories), below „Start“, „Dringend“, „Farben“ and „Suche“. It never
  jumps by itself: what is new waits behind „N neue – zeigen“; pull to
  fetch. While the app is open it looks for news every few minutes, and
  without a connection until it is back.
- **The card** over the wall: picture, text, links, five colors, copy the
  link, open the article. Swipe for the next one in the wall's order; back
  leads to the same place, also after the system ended the app.
- **Colors and search**, with the same results as on the desktop.
- **Sources:** paste an address or share a page from the browser, tick its
  feeds; remove sources; import OPML.
- **Settings:** language, light or dark, sources.
- German and English, light and dark, large text, lying screens. No AI,
  sync folder or notifications yet, so „Dringend“ is mostly empty.
- **APK in the release**, signed in the release job with a key of its own
  (`scripts/make-android-signing-key.sh`), its certificate pinned in the
  repository. Every file Gradle loads is pinned by checksum.
- In the core for both interfaces: the sign of an article („ausgenutzt“,
  „betrifft dich“) and the symbol of a category.

## 0.23.0 – 2026-12-22

The core is ready for Android. On the desktop nothing changes.

- **Core without a desktop:** the feature `desktop` (on by default) holds
  what only a desktop has – the user's folders, the system keyring, opening
  other programs, the computer's name, the updater. Without it `brisa-core`
  builds for Android and gets the data folder, language and device name
  from outside; a missing data folder is an error, never the current
  folder.
- **`brisa-ffi`** (new): the core as a library for Kotlin (UniFFI):
  refresh, walls with „N neue – zeigen“, articles, read and unread, colors,
  search, pictures, sources by address and OPML. The walls come from the
  same functions as on the desktop. Android checks the certificates.
- **`android/`** (new): a probe app with one button and real headlines, to
  try the core on a phone. Not part of the release.
- Which feed of a site is ticked for you is now decided in the core
  (`discover::preselect`), for both interfaces.
- CI builds the library and the probe app for arm64 on every push.

## 0.22.5 – 2026-12-17

- **Restart after an update in the slim rail:** a waiting update now shows
  as a button at the bottom of the rail (tooltip with the version); a
  click restarts into the new version. Before, only the wide sidebar had
  „Jetzt neu starten“.
- **„Start“ in the rail:** a house button above „Betrifft mich“ leads back
  to „Start“ from anywhere (GitHub, Status, Entwickler, colors).
- **Fix:** the pill „N neue – zeigen“ on „Start“ promised articles the
  click did not bring: it counted every new article, also those without a
  picture (the wall shows only pictures by default) and those that did not
  make it into the tiles. It now counts only the tiles a new mix really
  adds.

## 0.22.4 – 2026-12-16

- **Fix:** GitHub pictures came slowly and then not at all.
  - Tidying the image cache (at every start) deleted every GitHub
    picture, while the database still called them loaded: the tiles stayed
    empty for good. The cache now keeps them, and pictures whose files are
    gone load again when the GitHub area opens.
  - Pictures waited until the pages and downloads of every project
    (hundreds in „Stöbern“) were read. Now each round loads the pictures
    still due first, so a tile shows its picture right after its page.
  - A picture refused with 403 or 429 (common for README pictures on other
    hosts) paused all of GitHub for 15 minutes. Now only that picture is
    skipped, and pictures load during a pause too.

## 0.22.3 – 2026-12-15

- **Fix:** pictures blinked (or stayed away, the big tile among them) in a
  tall, wide window – 0.22.1 kept pictures by time, so after a pause
  between frames one new picture dropped those still on screen, each of
  them loading anew and dropping the next. The picture cache now counts
  frames: a picture drawn in this frame or the one before stays.

## 0.22.2 – 2026-12-15

- **Copy link:** a link button in the head of the card and the reader,
  next to „Im Browser öffnen“, copies the article's address; it shows a
  check for a moment.

## 0.22.1 – 2026-12-15

- **Fix:** pictures on the wall vanished in a tall, wide window (e.g. a
  window snapped to a screen half on Windows): one frame drew more tiles
  than the picture cache keeps, so every picture was dropped before it
  had loaded. A picture drawn in the current frame is no longer dropped.

## 0.22.0 – 2026-12-15

Entwickler: what changed in the tools you build on, and whether you have
to act.

- **Entwickler** (new area in the left rail, after Status, before
  GitHub): a tile per maker with the most pressing entry big, two more
  small, counters per grade and a red border when something breaks; the
  nearest deadlines as chips above. Each entry opens as a card with its
  text, grade, date, deadline and „Original öffnen“ – every entry keeps
  its link.
- **Grades:** Breaking / Neu / Nebensache. Rules decide first (versions,
  removal and deprecation words, a date ahead, the page's tags); the AI
  only grades unclear entries, in the same call as a short title.
- **Fristen:** shutdown dates from deprecation pages (OpenAI, Anthropic,
  Gemini) with a countdown, orange within 30 days, red within 7; coming
  within 30 days is reported once as high.
- **Hersteller:** presets for OpenAI, Anthropic, Gemini, Mistral,
  GitHub, Microsoft Graph, Rust and Apple – one click follows all
  channels, single channels can be switched off; filters are part of the
  presets (Codex only, SDK releases without previews).
- **New source kind „Änderungsseite“:** Markdown or HTML changelogs
  without a feed are cut into entries at their dates (also Markdoc and
  HTML cards with their own links); deprecation tables in Markdown and
  Markdoc. Paste any address, Brisa finds out the kind.
- **Fetching:** every 45 minutes ±20 %, backoff after errors,
  `Retry-After`, ETag, 12 MiB at most, never local addresses. The first
  look of a channel stays silent.
- **Ticker and notifications:** new entries go to the ticker; a new kind
  „Entwickler“ in Benachrichtigungen, default „Hoch“ (Breaking, near
  deadlines).
- **Sync:** followed makers and switched-off channels travel in
  `quellen.toml` as `[[dev]]`, merged three ways.
- Database schema 16 (`dev_vendors`, `dev_channels`, `dev_entries`).

## 0.21.0 – 2026-12-15

Colors: mark articles and GitHub projects in five colors and find them
again in one place.

**Update every device first, then color:** devices before 0.21 do not
read the colors in the sync folder (they lose nothing, they just do not
see them).

- **Five colors** – Rot, Orange, Gelb, Grün, Blau – for articles and
  GitHub projects alike, several on one item.
- **Mark** with a right click on a tile or card (a row of five circles
  above the menu, a check and a ring on the set ones), with keys `1`–`5`
  on the chosen article or project (never in a text field), or `b` for
  the color used last (red at first).
- **Dots** top right on every tile's picture, the large tile, the card
  and GitHub tiles; the tooltip names the color.
- **Color wall:** below the areas in the left rail (in the list view in
  the sidebar) a dot per color in use; a click shows its articles and
  projects mixed, newest coloring first, with pills of all colors in use
  and their counts. An emptied wall stays open until you go elsewhere.
  Click the big name to rename the color; empty gives its own name back.
- **Kept:** colored articles never fall out of the 60 days, and their
  pictures stay in the cache.
- **GitHub „Gemerkt“ is now red:** the tab and the bookmark are gone;
  saved projects became red on update, `[[github_saved]]` of older
  devices turns red once it arrives, and stays in `quellen.toml` for
  them.
- **Sync:** each device appends its colors and names to
  `farben/<device>.txt` (never pruned); the newest change of any device
  wins, a removed color too.
- Database schema 15 (`marks`, `mark_names`, `local_state`); a test keeps
  the earlier migrations unchanged.

## 0.20.0 – 2026-12-14

Status and ticker: see at a glance whether the services you depend on
work, and get what just happened in one list.

- **Status** (new area in the left rail, before GitHub): one light per
  service, the open incidents with their last update, a short history.
  Add a service by pasting its status page or with a preset (Claude,
  OpenAI, GitHub, Cloudflare, npm, crates.io, Proton, Tailscale, Google
  Cloud, Azure, Microsoft 365). Brisa recognises Statuspage, incident.io
  and Instatus; Google Cloud, Azure and the public Microsoft 365 page
  have their own readers; any other page is followed by its history
  feed. Looked at every 5 minutes, every 2 while an incident is open,
  ±20 %, longer after errors, `Retry-After` honoured, ETag.
- **Mute** a component with the bell: it keeps its light but no longer
  reports to the ticker or as a notification.
- **Ticker:** sources marked as ticker („Quellen verwalten“, broadcast
  button) are fetched every 2 minutes (1 or 5 in the settings, per
  device) and every new entry goes to the ticker; status events, articles
  with a **watch word** and important articles too. The first fetch
  never floods it.
- **Notifications** (off by default, per device): a threshold per kind
  (status, ticker sources, watch words, important articles): Aus / Hoch /
  Ab Mittel / Alles. Bundled per source, at most three at once; a click
  opens the Status area.
- **Sync:** status services with their muted components travel in
  `quellen.toml` as `[[status]]`, the ticker switch as `ticker = true` on
  a source, watch words in `einstellungen.toml`; the ticker interval and
  notifications stay on each device.
- Database schema 14 (`status_*`, `ticker`, `notify_marks`,
  `notified_articles`, `sources.ticker`); a test keeps the earlier
  migrations unchanged.

## 0.19.1 – 2026-12-14

- **Reddit:** Reddit switched its RSS feeds off in November 2026 (every
  `…/.rss` answers 404). Pasting a Reddit address no longer offers a feed
  that cannot work; existing Reddit sources show their error as before.
- **GitHub, Stöbern and Gemerkt:** only the visible rows are drawn. „Alles“
  holds about 360 projects; drawn at once they asked for all their pictures
  while the tile cache keeps 40, so pictures pushed each other out and
  stayed empty.

## 0.19.0 – 2026-12-14

GitHub: browse many fresh projects by area and save what interests you.

- **Stöbern** (new tab in the GitHub area): fresh, popular projects of
  every kind – AI agents, skills and MCP servers, frameworks and models,
  tools, self-hosted services, apps – not only programs to install.
  Pills on top choose the area („Alles“ shows all), „Neu mischen“ mixes
  the wall anew. Brisa asks GitHub's search for projects created in the
  last 90 days with 100 stars or more, topic by topic, and keeps the 60
  with the most stars per area (about 360 in all; measured 14.12.2026:
  17 searches in under two minutes). Without a key GitHub allows 10
  searches a minute: Brisa asks one every 7 seconds, each topic at most
  every 12 hours, and only after you opened „Stöbern“. Until a project's
  page is read its tile shows the owner's avatar.
- **Areas by code first:** a project's topics (`mcp`, `ai-agents`,
  `self-hosted`, `tauri` …) decide its area, else words of its
  description; the AI decides only the unclear ones, in the same request
  as the short title (no extra request).
- **Merken:** a bookmark on every tile of „Entdecken“ and „Stöbern“ and in
  the card, or `b` with the card open. **Gemerkt** (new tab) shows the
  saved projects as a wall, newest first, with a pill per area and its
  count, and „Folgen“ / „Folge ich“ on each tile. Unsaving there leaves
  the tile in place (bookmark empty) until you leave the tab. Saved
  projects stay even when they fall out of every list, and get their
  page, picture and downloads like followed ones.
- **Sync:** saved projects travel in `quellen.toml` as `[[github_saved]]`
  and are merged three ways like the rest. Lists a later Brisa adds to
  `quellen.toml` now survive this version. Update Brisa on every device
  before saving: 0.18 and older drop the saved list when they write.
- **Settings → GitHub:** areas of „Stöbern“ on or off; the saved projects
  as a list with a button to remove each.
- A „too many“ from the search pauses only the search; pages, pictures
  and followed projects go on.
- Database schema 13 (`gh_browse`, `gh_saved`, areas of projects).

## 0.18.0 – 2026-12-13

GitHub in Brisa: discover new software as a wall of pictures, follow the
projects you use and see only their big versions.

- **GitHub area** (icon in the left rail; Settings → „GitHub“ hides it).
  It loads only when you open it – Start stays as fast as before.
- **Entdecken:** GitHub's trending projects of today, the week or the
  month as an image wall. Each tile shows the project's own picture: its
  sharing picture, else the first real picture of its README, else the
  owner's avatar on a plate – never GitHub's text card. Logos sit whole
  on a plate that fits them (light logos on a dark one), screenshots fill
  the tile. „Nur Software“ shows only projects with downloads, the
  platform buttons narrow it to yours. A click opens a card with the
  facts, „Auf GitHub“, the website and „Folgen“. If the trending page
  cannot be read, the week's new projects from GitHub's search come
  instead. Projects with adult content never reach the wall.
- **Folgen:** follow a project from its card, by pasting its address
  („Folgen (wichtige Versionen)“) or in the settings, with a level per
  project: Alle · Wichtige (default) · Nur grosse. Previews and deploy
  tags never show; big versions always; the AI rates the unclear ones
  from their release text and writes „Was ist neu“ in your language.
  Several versions in a row become one tile, unread ones are counted on
  the icon. The release text is shown cleaned (no links, checksums or
  headings).
- **Sync:** followed projects and their levels travel in `quellen.toml`.
  Update Brisa on every device before following: an older Brisa does not
  know them and may drop them at the next sync.
- No GitHub account or key needed: Brisa reads the public pages and
  release feeds and waits when GitHub asks for a pause.

## 0.17.3 – 2026-12-12

- **The same article from two feeds comes once.** A site's „latest“ feed
  and its sections (SRF „Das Neueste“ and „Aktuelle News“, „Kultur“ …)
  carry the same articles; Brisa showed them twice. Now an article with
  the same address (without tracking parameters) is shown once –
  everywhere: Start, categories, list, counts. Read in one feed is read
  in the other, on every device. Remove one of the feeds and its
  articles are back through the other. Duplicates already stored are
  found with the update.

## 0.17.2 – 2026-12-12

- **„Start“ shows the newest first.** Which tiles come stays as mixed;
  they now run from new to old. The big tile in front is the most
  important story you have not read yet, at most 12 hours old – none: the
  newest. Once read, a story leaves the top at the next mixing and stands
  at its time like any other; while you look nothing moves.

## 0.17.1 – 2026-12-12

Feeds that are not news stay out, and the reading help gets a second try.

- **Pasting a site ticks only its news.** Side feeds – videos, picture
  galleries („Screenshots“), downloads, comments, podcasts, top lists,
  deals – and feeds whose entries are only a title are marked in the list
  („Videos“, „Bilder“, „nur Titel“ …), sorted last and never ticked. If a
  feed of the site is already a source, nothing is ticked: you add what is
  missing. A new feed of a site you already read goes to that source's
  category.
- **„Quellen verwalten“** shows a source that gives only titles with a
  yellow dot and „nur Titel“.
- **An entry that is only a title** (like WinFuture's galleries: „iOS 27.3
  (Weiter lesen)“) gets no reading help from the AI – there is nothing to
  explain; the card says „Der Feed liefert nur den Titel“.
- **A reading help that failed is asked once more by itself**; after the
  second unusable answer the card offers **„Nochmal versuchen“**. Those
  that failed in the last 7 days get their second try with the update.
- **The card is calmer:** for news the line with „Wichtig · Neues Modell“
  and the one-line gist is gone (it repeated the text); ⭐ sits first in
  the head line. „Betrifft dich“ for security stays.
- Settings: the update line no longer runs under „Nach Updates suchen“ –
  the version is the name, the state a small line below it.

## 0.17.0 – 2026-12-12

Walls: a calm front page, endless categories, news behind a pill.

- **„Start“ instead of „Wichtigste“** (English „Home“): everything fresh of
  the **last two days** and nothing older – if little is new, the wall is
  shorter. **Every source with something fresh is there**, a quiet Linux
  feed as much as the loud security one; importance decides size and
  order, not whether a story is in. **60 tiles** by default, the slider
  goes up to **150**. The end line points to the categories for older news.
- **„Quellen abwechseln“** replaces „Höchstens 2 pro Quelle“: every source
  gets a tile before any gets a second one, and so on. Off: after each
  source's first tile, the best fill the rest.
- **A category is an endless wall:** strictly by time, newest first, a line
  per day („Heute“, „Gestern“, „Donnerstag“), no bundles per source, read
  ones stay where they are.
- **The red frame only for what is brisant and new:** a security category,
  the story concerns you or is exploited, and it is younger than 48 hours.
  Older ones keep the small „● ausgenutzt“.
- **„Dringend“ is a wall of tiles** like „Start“ (with or without a
  picture); the line about exploited vulnerabilities elsewhere stays below.
- **The wall never moves by itself:** Brisa fetches in the background
  (now **every 5 minutes** by default) and the pill „7 neue – zeigen“
  counts what came in; a click or `r` mixes it in. The AI rating a story
  afterwards moves nothing either. „Jetzt abrufen“ and Ctrl+R show the new
  stories at once; an empty wall fills at once.

## 0.16.0 – 2026-12-12

Sorting: every article in the right place, „Betrifft dich“ only when it does.

- **The AI chooses the category** of every article in the same request as
  its rating (no extra cost): a download, a tip, a guide or an offer from a
  feed filed under security lands under news; a vulnerability from a news
  feed under security. The source's category stays the fallback (no AI,
  an unknown name, a deleted category). Lists, spaces, counts and the
  wall all use the chosen category; the reader still names the source.
- **„Betrifft dich“ only for real security news:** the safety net lifts a
  product from „Produkte“ (or a word from „Stichwörter“) only in a title
  that also speaks of security – a vulnerability, an attack, a patch, a
  CVE. „Start11 Download – Startmenü von Windows 11 anpassen“ is no longer
  🟡 „Betrifft dich: Windows 11“. The AI is told the same: a product name
  alone is never enough.
- **New in „Radar“: „Firmen“** – service providers, partners and makers you
  depend on. A security incident at one of them (hacked, data leaked, an
  outage) is 🔴 and goes to Dringend, from the AI and from the safety net.
- **Short titles of urgent items say what happened** („Exchange: Lücke
  wird aktiv ausgenutzt“, not „Exchange-Update“).
- **Significance 1–3** for every article from the AI; in the mix 2 adds
  25 points and 3 adds 50, so big news rises above small news of the same
  rating.
- Old articles keep their rating; „Neu einstufen“ (settings, KI) sorts the
  last 7 days again, with a cost estimate first.
- Category and significance travel through the sync folder. Database
  schema 9 (`ai_category_id`, `significance`), migrated on start.
- The cost estimate counts a little more output per packet (3000 instead
  of 2500 tokens), for the two new fields.

## 0.15.0 – 2026-12-12

Settings: always fit, clear names, one look.

- **The dialog fits every window:** its height follows the window, only
  the page scrolls, „Speichern“ and „Abbrechen“ always stay visible – also
  at 900×480 (GPD). Before, a fixed height pushed the end of a page out of
  reach in small windows.
- **Pages in a sidebar on the left** with icons: Allgemein, Radar, KI,
  Kategorien, Weiterfragen, Sync. In a window narrower than 760 px they
  become a row on top.
- **„Mein Umfeld“ is now „Radar“**, with three parts: „Produkte“,
  „Brisant“, „Stichwörter“. A badge says where the words go („an KI“ or
  „lokal“).
- **Sync has its own page**; the sync line in the sidebar opens it.
- **One look on every page:** groups as cards, the name left, the control
  right, choices as one segmented control. Explanations sit behind (i)
  instead of on the page; help texts are short.
- **Privacy is one short line** above the buttons (Radar, KI,
  Weiterfragen) instead of a box at the end; „mehr“ shows all of it.
- Screenshots: `BRISA_SHOT_SIZE=<w>x<h>` sets the window size;
  `BRISA_SHOT_SETTINGS` knows `radar` and `sync`.

## 0.14.0 – 2026-12-12

Reading: a card over the wall instead of a panel beside it.

- **A click on a tile opens a card over the wall:** the picture, a small
  head line (source · category · time · reading time, icons with a hint
  and their key), the title, the AI's summary as a lead, one calm line
  „Betrifft dich: …“ only when it applies, the **links from the article**
  (up to 5, the word before them as their name, no share buttons or
  pictures) and then the text the feed gives. „Artikel öffnen“ (o) and
  „Weiterfragen“ (a) at the end. The wall stays dimmed behind it.
- **← → page in the order of the wall**, the big story first; past the last
  one „Du bist durch“ with „Jetzt abrufen“. Esc, × or a click beside goes
  back to the same place on the wall, the card's story marked.
- **Read stories stay where they are:** pale with „✓ gelesen“, until a
  fetch brings something new, the day changes or you change the mix.
  Before, a read story sank at once and the wall moved under your hand.
  A tested function in `brisa-core` (`mix::Hold`).
- **The reader is tidied up**, also beside the list, Leicht and Dringend:
  no rating chip, no headings, no doubled „Kurz gesagt:“; „Technisch
  erklärt“ and „Kurz erklärt“ folded below the text.
- Screenshots: `BRISA_SHOT_STEP=<n>` pages on in the card,
  `BRISA_SHOT_CLOSE=1` closes it.

## 0.13.0 – 2026-12-11

The most important first: spaces instead of bands, short titles, calm
vulnerabilities, new icons.

- **A row of spaces on top** replaces the bands of 0.9: „Wichtigste“ (Top
  stories, the start), „Leicht“ (Light), „Dringend“ (Urgent, with a number
  only when something concerns you) and one button per category. Search,
  the sidebar's filters and the views (wall, list, focus) stay.
- **Wichtigste:** one page, the biggest story big. Brisa mixes it from the
  AI ratings it already has (no extra AI call): what concerns you, ⭐
  important, new models, fresh before old, read ones last. „Mischung“
  (Mix) at the top right: how many tiles (15 by default, 4–40), how much of
  each category (barely · a little · some · a lot), and three switches –
  only with a picture, the same story only once (the same CVE number),
  at most 2 per source. Changes show while you drag and travel to your
  other devices through the sync folder. The mix is a tested function in
  `brisa-core` (`mix.rs`).
- **Leicht:** one line per story – source, short title, source · time,
  under „Heute“, „Gestern“ and the weekday. No pictures, no red, no
  vulnerabilities.
- **Dringend:** only what concerns your profile, usually 0–3 cards; the
  same CVE from several sources is one card („3 Quellen“). Each card says
  „Betrifft dich: … → what to do“. Below, calmly: „N more exploited
  vulnerabilities do not concern you → Security“.
- **Short titles:** the AI writes a short title (at most 8 words, in your
  reading language) in the same pass as before. Tiles, Leicht and
  Dringend show it, the reader the full title; without one Brisa cuts the
  title. Claude and Codex (strict schema) both require the field; it
  travels through the sync folder with the other AI results.
- **Vulnerabilities stay calm:** no banner on the picture any more; a
  fine, soft red frame and „● ausgenutzt“ / „● betrifft dich“ small below.
- **„Jetzt abrufen“ (Fetch now)** at the end of a space, in an empty one
  and after the last card of the focus („Du bist durch“).
- **Phosphor icons** (MIT) instead of Lucide everywhere, filled when
  chosen; the kit's own symbols follow. Listed in
  `THIRD-PARTY-LICENSES.md`.
- In a category, what concerns you of the last 7 days stays on top (as the
  urgent band did), then newest first; floods are still bundled.

## 0.12.1 – 2026-12-11

- **Updates now carry two signatures:** the post-quantum key is set
  (`PUBLIC_KEY_PQ`, SLH-DSA-SHA2-128s). Every release file comes with
  `.minisig` (Ed25519) and `.minisig2` (SLH-DSA); from this version on
  Brisa installs an update only if both are valid. `install.sh` checks
  both where minisign 2 or OpenSSL 3.5 is available.

## 0.12.0 – 2026-12-11

Hardening: post-quantum where it matters, a faster start, a guarded supply
chain.

- **Post-quantum connections:** TLS now runs on rustls with aws-lc-rs
  (reqwest 0.13) and offers the hybrid key exchange X25519MLKEM768 first,
  with classic X25519 next to it. Anthropic, OpenAI/ChatGPT and the GitHub
  downloads agree on it, so AI keys, tokens and updates stay closed even if
  recorded now and attacked with a quantum computer later; other servers
  answer classically as before. A test reads Brisa's own ClientHello on a
  local socket to make sure.
- **Certificates checked by the system** (`rustls-platform-verifier`)
  instead of loading every root at start: the window appears in ≈ 105 ms
  instead of ≈ 190 ms (Mac, release build), building a client takes under
  a millisecond instead of ≈ 80 ms.
- **One place for HTTP clients** (`core/src/net.rs`): feeds, updates and
  both AI providers use the same builder, so the TLS choice lives there.
- **Second, post-quantum update signature (prepared):** releases can carry
  `<file>.minisig2` (SLH-DSA-SHA2-128s, minisign 2) next to `.minisig`
  (Ed25519, unchanged). Once its public key is set in the code
  (`scripts/make-pq-signing-key.sh`, by the maintainer, secret
  `MINISIGN_KEY_PQ`), every Brisa built with it requires both signatures;
  older versions keep checking `.minisig` and update as before.
  `install.sh` checks `.minisig2` with minisign 2 or OpenSSL 3.5.
  `cargo run -p brisa-core --example sign` makes and checks the signature
  with the updater's own code. Until the key exists nothing changes.
- **Supply chain:** every GitHub Action pinned to a commit, a `deny` job
  (`cargo deny`: advisories, licenses, sources; `deny.toml`), a build
  provenance attestation on every release file
  (`gh attestation verify <file> --repo jli-software/Brisa`), and the
  release checked with the updater's code before it is published.
- README: new section „Updates and signatures“ (both keys, how to check a
  file yourself) and TLS under Security.

## 0.11.0 – 2026-12-11

Adding sources, the easy way: paste a site's address, Brisa finds its
feeds, one click.

- **Paste and go:** Ctrl+V (Cmd+V) outside a text field opens „Quelle
  hinzufügen“ with the address from the clipboard and searches at once;
  Ctrl+N and the new field „Adresse einfügen“ in „Quellen verwalten“ too.
- **All feeds of a site:** the sheet lists every feed found – golem.de 7,
  heise.de 11, NZZ 13, SRF 23 – with entries per day, a category
  suggestion per feed and the best one ticked; floods (≈ 40 a day or more)
  are marked and not ticked, feeds you already have are greyed out.
  „N hinzufügen“ adds the ticked ones. Nothing found: „Kein Feed gefunden“.
- **Where Brisa looks:** the feed itself (RSS, Atom, JSON Feed), a small
  list of sites with hidden feeds (Golem, heise, Microsoft – the Microsoft
  services that need a sign-in show as „kommt bald“), feeds announced
  anywhere on the page, feed links and pages listing feeds on the same
  site, YouTube channels, GitHub releases, Reddit, Mastodon, Bluesky,
  Medium, Substack, and the usual paths. In parallel, about a second; no
  AI.
- **„Quellen verwalten“ new:** categories on the left, the sources of one
  as tiles on the right – icon, articles per week, a state dot (works,
  nothing new, error with the reason on hover), priority arrow; edit,
  priority and delete on hover, priority also by right click.
- **Drop an OPML file** on the window to import it.
- **Safer fetching:** no request into the local network unless you typed
  that address yourself, redirects only to public `http`/`https` and at
  most 5, item links only `http`/`https`, OPML at most 5 MB and 2000
  feeds; tests prove XML entity and gzip bombs are harmless.
- **Fixed:** a feed with an empty `<![CDATA[]]>` element (a common podcast
  plugin writes it) no longer fails as a whole.

## 0.10.1 – 2026-12-11

- **Tiles without a picture** (wall and focus) show the source's icon on a
  white field with its name, on a calm gradient in the category color –
  instead of a flat colored block that stood out among the pictures.

## 0.10.0 – 2026-12-11

The start view: news as bite-sized pieces to browse, sorted by the AI –
urgent first, floods of one source bundled.

- **Three views**, switched top right (or palette, settings): **Wand**
  (wall of tiles: picture, kind, title, source), **Liste** (cards with
  picture and one sentence, the reader beside them) and **Fokus** (one
  article at a time, big, with ← → and story bars per band). Wand is the
  default; the choice stays on the device.
- **Bands:** Dringend (🔴 or actively exploited, last 7 days), Gerade eben
  (last 3 hours, no revisions), Wichtig für dich (🟡, ⭐, priority high),
  Was sonst noch war, Älter. Newest first within a band; a click on the
  header closes a band.
- **Bundles:** per band at most 3 articles of a source (its most important),
  then „+N weitere von X, davon M dringend“. j/k stop on a bundle, Enter or
  a click opens it. Dringend is never bundled. Search and a single source
  still show everything in order.
- **Priority per source** (right click on a source, card, tile or bundle,
  or the palette): Hoch (never bundled, counts as important), Normal, Tief
  (only the newest). Synced through `quellen.toml` (`priority = "high"` or
  `"low"`, normal left out; `format = 1` stays).
- **Detection:** „aktiv ausgenutzt“ by words in title and text (both
  languages) and by the AI (new field `exploited` in the security
  overview); revised advisories (Cisco `pubVersion`, MSRC `Revision`,
  „Revised on“, „Updated:“) are marked and never count as „Gerade eben“.
- **AI:** the overview also writes one sentence per article for the cards
  (`gist_de`, both prompts, strict schema); it travels through the sync
  folder like the other results.
- **Sidebar** hidden by default: a slim rail with the main filters, add,
  manage, refresh and settings; one click brings the full sidebar in (per
  device).
- **Pictures:** tiles use a new medium size (480 px); older images get it
  in the background on the first start.
- Database schema 7 (`sources.priority`, `articles.revised`, `exploited`,
  `gist_de`); stored articles are checked for „aktiv ausgenutzt“ once.
- **Tests:** bands, order and bundling with priority, display order,
  detection, revised feeds, migration, priority sync, start view settings
  per device, and UI tests for wall, rail, bundles with j/k/Enter, the
  priority menu, focus and English. Sorting and bundling 3000 articles
  takes ≈ 0.4 ms.

## 0.9.0 – 2026-12-11

The ChatGPT subscription as second AI provider, through the sign-in of the
Codex app – no API key needed.

- **„Anbieter“ / Provider** on the settings page KI / AI: *Claude
  (API-Schlüssel)* or *ChatGPT-Abo (Codex)*. The choice and the model stay
  on the device (`[ai] provider`, `codex_model` in `settings.toml`) and
  never go into the sync folder. Claude stays the default.
- **Codex sign-in:** Brisa reads `auth.json` of the Codex CLI (`codex
  login`) and renews it like Codex: read again before renewing, one renewal
  at a time, Codex' lock files, write back only if unchanged, atomically
  with the same permissions, symbolic links followed, read-only and
  hard-linked files left alone. A refused renewal stops the AI until
  `auth.json` changes or the settings are saved. Tokens never appear in a
  file of Brisa, a log, an error or `Debug` output.
- **Same work, same checks:** overview, reading help and „Neu einstufen“
  go through the Responses backend Codex uses, with the same strict JSON
  schema; the answer is checked exactly like Claude's. Refusals, cut-off
  answers, the plan's limit (Brisa waits until it resets), a plan without
  Codex and an unknown model each get a clear message.
- **Settings:** sign-in status with „Verbindung testen“, model chips from
  Codex' list (default `gpt-6-luna`), requests of the month instead of
  francs, no budget. The status line says „KI aus: Codex-Anmeldung prüfen“
  when the sign-in is missing or refused.
- **Usage** is counted per provider; the Claude budget only counts Claude.
- **Unofficial:** the backend is not documented for other programs and may
  change; README section AI says so.
- `ai_probe -- <db> --codex [--model <slug>]` for a real run by hand.
- Overload messages no longer name Anthropic („KI-Dienst überlastet“).
- **Tests:** a local server stands in for the backend and the sign-in
  server (renewal, refused renewal, changed file, read-only and linked
  file, broken or missing `auth.json`, API-key mode, stream without or with
  wrong JSON, limits, refusals); every schema is checked for strict mode;
  UI tests switch the provider, run Codex without budget, show the missing
  sign-in in German and English.

## 0.8.0 – 2026-12-11

German and English: every label, message, question and hint in both
languages.

- **„Sprache“ / Language** in the settings (Allgemein / General): *As the
  system* · *Deutsch* · *English*. The first start follows the system
  (German if the preferred language is German, otherwise English). The
  switch applies at once, without a restart: window, open dialogs, the
  command palette, key hints, status line. The palette has „Sprache
  wechseln“ / „Switch language“. The choice stays on the device
  (`[view] language` in `settings.toml`) and never goes into the sync
  folder.
- **AI in the target language:** the „Zielsprache“ / target language (KI /
  AI page) left empty now follows the interface (was: always German). The
  instructions to the AI exist in German and English; with English as
  target, English articles get no reading version and German ones do. The
  reader says „Deutsche Fassung“ / „English version“ when the AI writes in
  the interface language, else „Lesefassung“ / „Reading version“. The
  safety net is unchanged.
- **Per language:** placeholders, singular and plural, dates and times
  (`11.12.2026, 14:32` / `11 Dec 2026, 14:32`), francs (`0.42 Fr.` /
  `CHF 0.42`), the default questions of „Weiterfragen“ / „Ask further“ and
  their placeholders (`{frage}`, `{titel}` or `{question}`, `{title}`;
  both work in either language).
- **Sync files:** the header comments of `einstellungen.toml` and
  `quellen.toml` are in both languages; the format stays `format = 1`, no
  key or file name changes.
- **Not translated:** names of sources and categories (also the start
  categories), article texts beyond the AI's, logs.
- **Under the hood:** all texts in `core/locales/de.toml` and `en.toml`
  (454 keys), read by a small module `core/src/i18n.rs` (`t!`, `tn!`);
  tests check that both tables have the same keys and placeholders, none
  empty, no ß, and that every key in the code exists and every key is
  used. New UI tests in English (status line, settings, the question
  above the list, „Ask further“, palette) and for switching without a
  restart; `BRISA_LANG=de|en` picks the language for screenshots.
- README: section „Language / Sprache“, screenshots in English and German.

## 0.7.0 – 2026-12-11

Sync folder: the same Brisa on every device.

- **„Sync-Ordner“** in the settings (Allgemein): choose a folder that a
  cloud client (kDrive, OneDrive, Nextcloud, Dropbox …) brings to your
  other devices. Brisa keeps a folder `Brisa/` there with
  `einstellungen.toml` (every setting that differs from the defaults,
  `[ask]` included), `quellen.toml` (categories in order with their
  sources and intervals), and per device and month `gelesen/` (read
  status) and `ki/` (AI rating and reading help: another device does not
  pay for them again). Device files older than 60 days go.
- **Never in the folder:** the API key and other keys or logins (they stay
  in each device's keyring), the database, articles, images, the sync
  folder itself. The budget is a setting like the others; each device
  counts its own spending.
- **Second device:** a folder with Brisa's data asks first –
  „Übernehmen“ (this device takes the folder's state) or
  „Zusammenführen“ (both together, the folder wins on equal entries).
- **Changes from other devices arrive without a restart:** at the start,
  when the window gets the focus, every 2 minutes, after each refresh and a
  few seconds after a change here.
- **Conflicts:** three-way merge against the last synced state; only a
  real contradiction (the same setting changed on two devices) takes the
  newer change and says so in the section. Conflict copies of the cloud
  clients are merged and moved to `Brisa/konflikte/` (kept 30 days).
  Files are written atomically (temp file, then rename).
- **Foreign data:** files from the folder are checked like feed content –
  size limits, only `http`/`https` feeds, a broken or too large file or one
  from a newer Brisa leaves this device's state as it is and says why.
- The status line stays short; a sync problem shows as one line in the
  sidebar only when there is one. „Ausschalten“ stops syncing on this
  device and leaves the files.
- Without a sync folder Brisa works exactly as before.

## 0.6.0 – 2026-12-11

Weiterfragen: ask an AI app about an article.

- **„Weiterfragen“** in the reader (next to „Im Browser öffnen“), key `a`
  and in the command palette: opens Claude (default) or ChatGPT with a
  question, the title and the link already in the prompt field – nothing
  is sent automatically. The arrow next to the button chooses the target
  and the question, or takes an own question.
- Desktop app first (`claude://`, `codex://`), the web page when the app is
  missing, the clipboard when nothing opens („mit Ctrl+V einfügen“, on the Mac ⌘V).
- New settings page **„Weiterfragen“**: default target, „Text mitgeben“
  (the reading version, cut to 6 000 characters, for paywalls), the
  question templates (`{titel}`, `{link}`) and own targets (name + address
  template with `{frage}`, only `https`, `claude`, `codex`). Stored in
  `settings.toml` under `[ask]`, only where it differs from the defaults.
- The profile and own keywords never go along.
- After „Speichern“ in the settings the keys (j/k/a, Ctrl+,) work again
  without a click first.

## 0.5.2 – 2026-12-11

- **„Nach Updates suchen“** in the settings (Allgemein → Updates): looks
  for a new version right away, also with „Automatisch aktualisieren“ off;
  the line next to it says „ist aktuell“ or which update waits.
- **Shorter status line**: „Aktualisiert 12:05 · 3 neu“. The AI line
  (open articles, cost of the month) is gone; it shows only when the AI
  needs a hand (no key, no keyring, an error). The cost stays in the
  settings.

## 0.5.1 – 2026-12-11

- **Dates without a time zone** (`2026-11-06 14:21:13.0`, as one vendor's
  advisory feed writes them) are read as UTC. Before, such entries got the
  time Brisa fetched them: they all looked brand new, sat on top of the
  list and escaped the first-fetch rule.
- Articles already stored that way take their real date at the next
  fetch; older than the first-fetch limit (3 days), they count as read.

## 0.5.0 – 2026-12-11

Managing sources, search, themes.

- **Add a source** (Ctrl+N, „+“ in the sidebar): an address is enough –
  Brisa checks it, finds the feed named in the head of a web page, suggests
  its title and stores the first entries at once. Choose the category.
- **„Quellen verwalten“**: rename, move to another category, fetch interval
  per source (standard, 5, 30, 60, 360 min), delete (asks first; removes
  the articles, AI results and pictures). Categories: add, rename (style and
  hint go along), order, delete (empty, or with confirmation). Articles
  without an AI result take the topic of their new category.
- **OPML** import (folders become categories, known feeds are skipped:
  „OPML: N neu, M schon da“) and export.
- **Search** (Ctrl+F, field above the list): full text over title, German
  title, text and reading version (SQLite FTS5, schema 6), umlauts and
  accents ignored, every word must occur.
- **Eigene Stichwörter**: part of the safety net, a whole-word hit in a
  title gives at least 🟡; never sent to the AI.
- **„Nur Betroffenes zeigen“** per category (off by default): rated ⚪
  articles fold into one line above the list.
- **Themes**: light, dark or like the system (follows a change of the
  system at once). New light palette; all colors through theme roles,
  contrast checked by a test.
- **Settings** in pages: Allgemein (theme, fetch interval, first fetch,
  keeping), Mein Umfeld, KI, Kategorien. `settings.toml` still stores only
  what differs.
- **Fetching**: every 15 min only the sources that are due, with
  ETag/Last-Modified (304 = nothing to do). A new source marks entries
  older than 3 days as read. Articles older than 60 days are deleted.
- **Command palette** (Ctrl+K) for every command.
- New start sources: SecurityWeek, SANS ISC.
- `probe --find <address>` shows which feed Brisa finds on a page.

## 0.4.1 – 2026-12-11

- **Windows icon**: `brisa.exe` now carries the Brisa icon (Explorer,
  taskbar, window) and version information (`app/build.rs`, `winresource`,
  `packaging/icons/brisa.ico`). CI checks that both are embedded.

## 0.4.0 – 2026-12-11

Linux, releases, self-update, open source.

- **Releases** from GitHub Actions on a tag `v*`: `brisa-linux-x86_64.tar.gz`,
  `brisa-linux-aarch64.tar.gz` (built on Ubuntu 22.04 for an older glibc),
  `brisa-macos-arm64.tar.gz` and `.dmg` (ad-hoc signed, not notarized),
  `brisa.exe`, each with a minisign signature (`.minisig`, trusted comment
  „brisa <version> <file>“), and `SHA256SUMS.txt`.
- **install.sh** for Linux (x86_64, aarch64) and macOS, straight from
  GitHub: installs the latest or a given release for the current user
  (`~/.local/bin/brisa` with icon and app menu entry, or `Brisa.app`), checks
  the signature first (minisign or OpenSSL 3), runs again as an update,
  `--uninstall` removes the program and keeps the data.
- **Self-update** (`brisa_core::update`): 20 seconds after the start and
  every 24 hours Brisa asks the GitHub API for the latest release (no
  login), downloads the package for its platform, checks the signature
  and that it was made for exactly this version and file, and replaces
  itself – atomic rename on Linux, the whole `Brisa.app` on macOS,
  `brisa.exe` → `brisa.old.exe` on Windows (removed at the next start).
  Never a downgrade, pre-releases only with `[update] prerelease = true`,
  never from a cargo build or a folder Brisa cannot write to. The status
  line says „Update 0.4.1 installiert – beim nächsten Start aktiv“ with
  „Jetzt neu starten“; settings, section „Updates“: „Automatisch
  aktualisieren“ (on by default), the version and the last result.
  `BRISA_NO_UPDATE=1` turns it off.
- **Own fonts**: Inter (interface and reading) is embedded, so Brisa looks
  the same everywhere; Noto Sans is embedded as well, because GPUI checks
  for one of its fallback fonts at the start and panicked on Linux systems
  without any of them.
- **Select and copy text** in the reader: drag, double click (word), triple
  click (paragraph), across blocks in reading order; Ctrl+C / Cmd+C or the
  context menu „Kopieren“ copies, Esc clears. j/k, m, o and t pause while
  something is selected.
- Brisa's own **icon**, MIT license, `THIRD-PARTY-LICENSES.md`, an English
  README with install and update instructions.

## 0.3.5 – 2026-12-10

AI news prepared as news (the KI articles were rated like security
news – „betrifft dich nicht“ – instead of on the merits).

- Every category has a **style**: „Sicherheit“ (as before, by the profile)
  or „News“ (on the merits). Defaults: Security and Microsoft are
  Sicherheit, KI and new categories News. Settings, section „Kategorien“:
  the style per category and a free „Worauf achten“ hint for the AI
  (prefilled for KI, at most 400 characters, one line); `settings.toml`
  only holds deviations. The hint goes into the system text, which stays
  the same for the same settings (prompt cache).
- **News**: ⭐ important or normal, a factual reason without „du“, up to
  two marks from a fixed list (Neues Modell, Neue Funktion, Forschung,
  Sicherheit, Firmen & Geld, Recht – unknown ones are dropped). Reading
  help: „Kurz gesagt“ (2–3 sentences of hard facts), „Technisch erklärt“
  (2–4 sentences), „Kurz erklärt“ and the reading version. ⭐ get it
  automatically. No profile, no safety net.
- **Sicherheit**: ⚪ articles get „Kurz gesagt“ (the facts) instead of „Für
  dich“, and no „Betrifft dich“ line.
- List: ⭐ „Wichtig“ and mark badges („Neues Modell“ in the accent color),
  ⭐ sorted with 🟡. Sidebar: „Wichtig“ and one filter per mark, only when
  there is a news category.
- Overview packets hold one style (Sicherheit first).
- Changing a style (and KI on the first start with 0.3.5): the articles of
  the last 7 days stay as they are until the user answers the question above
  the list („Neu aufbereiten“ with the estimated cost, or „Nicht jetzt“).
  An opened article without reading help comes in the new style.
- Language: when a feed names none (heise), Brisa recognises German
  itself; German articles get no reading version.
- Database schema 5 (style, importance, marks, „Technisch erklärt“ per
  article); articles prepared before count as Sicherheit.
- Cost estimate includes „Technisch erklärt“; the fake provider answers
  both styles.

## 0.3.4 – 2026-12-10

Linux runs (first part of stage 4).

- Builds and passes all tests on Linux (checked on Debian 13, x86_64).
- Keyring: on Linux the AI key lives in the Secret Service (gnome-keyring,
  KeePassXC). Without one Brisa does not fail: the status line says „KI
  aus: kein Schlüsselbund“, the settings explain what is missing and keep
  the key field disabled; the safety net keeps working. The settings name
  the keyring of the system instead of always Windows.
- Linux: the window has the app id `brisa` (Wayland/X11), so launchers and
  window rules find it.
- `scripts/install-from-source.sh`: builds Brisa and installs it for the
  current user on Linux (`~/.local/bin/brisa`, app menu entry); again =
  update, `--uninstall` removes it.

## 0.3.3 – 2026-12-10

- Reader: the picture is on top again, followed by everything else in one
  run of text – rating and reason, headline, „Für dich“, „Kurz erklärt“,
  source, buttons and the article. Text, picture, text was confusing.

## 0.3.2 – 2026-12-10

German reading version (feedback after the first real run: the short
summary was hard to read; the article itself should be readable in German,
with what it means for the reader).

- The reading help replaces the 2–3 sentence summary, with the same
  triggers (🔴/🟡 automatically, the rest when opened): **„Für dich“**
  (2–4 sentences on what the article means for the user's profile – what
  is affected: servers or clients, reachable from the internet or internal,
  which role; how urgent; what to do), **„Kurz erklärt“** (0–3 hard terms,
  one sentence each) and, for sources in another language, a **German
  reading version** of the whole article, structured with the reader's
  marks (`## ` heading, `• ` item, `> ` quote). Sources in the target
  language get no reading version; their text stays the original.
- Reader: „Für dich“ is the subtitle under the headline, „Kurz erklärt“ a
  small quiet block below it, the reading version replaces the article
  text. A button „Original (t)“ / „Deutsch (t)“ (key `t`) switches; every
  newly opened article starts in German. While the reading version is being
  written the original is shown with the note „Deutsche Fassung wird
  geschrieben …“. A label above the text says which one it is.
- The AI now gets up to 15 000 characters of the article (6000 for sources
  in the target language) and `max_tokens` 12 000 (13 000 together with
  the overview; 3000/4000 without a reading version); HTTP timeout 180 s.
  The reading version is the last field of the JSON schema (`serde_json`
  with `preserve_order`), so an answer cut off at `max_tokens` still saves
  „Für dich“ and „Kurz erklärt“ and shows the original.
- Checks in code: „Für dich“ up to 900 characters, at most 3 terms (more
  are dropped) of up to 80/300 characters, reading version up to 30 000
  characters, no HTML (it is dropped, the original shown), Markdown the AI
  might still write is turned into the reader's marks, Swiss spelling.
- Database schema 4: `assessment_de`, `glossary` (JSON list),
  `reading_de`. Articles of the last 7 days with an old summary are queued
  again to get the new form; `summary_de` stays for older ones.
- Cost estimate before „Neu einstufen“ counts a reading version (≈ 3000
  tokens in, 2000 out) for a third of the articles: ≈ 0.13 Fr. for a week.
- The fake provider writes all three parts; `BRISA_FAKE_AI=schreibt` keeps
  the reading help open (screenshots while it is written),
  `BRISA_SHOT_ORIGINAL=1` and `BRISA_SHOT_SCROLL=<px>` show more views.
- Fixed: a picture of another shape than 16:9 painted over the text below
  it; it is now cut at its frame.

## 0.3.1 – 2026-12-10

- Reader laid out like a newspaper (chosen from three samples): the
  rating and „Betrifft dich: …“ on top, then the headline, the original
  title, the AI's text as the subtitle, source and date, the buttons, and
  only then the picture and the article. Everything that matters is
  visible without scrolling; the tinted box above the picture is gone.
- The rating appears as a pill in the rating color (theme roles `danger`,
  `warning`).

## 0.3.0 – 2026-12-10

Third stage: AI. German titles, a rating by the user's own profile and short
summaries, with Claude Haiku 5.5.

- AI provider behind a trait in `brisa-core` (`ai::Provider`); the first one
  is Claude Haiku 5.5 (`claude-haiku-5-5`) over the Messages API by plain
  HTTP (`reqwest`, blocking): structured output with a JSON schema
  (`output_config.format`), effort `low`, no thinking settings, no sampling
  parameters, the system prompt as one cached block. The answer is the first
  `text` block (a thinking block may come first); `stop_reason` `refusal`
  and `max_tokens` are handled before reading. Errors: 401 invalid key (no
  retry), 402 no credit, 429 rate limit or the Console's spending limit
  (`enforced_spend_limit_reached`), 529/5xx wait with growing pauses
  (`retry-after` respected), network errors wait for the next refresh.
- Overview in the background after every refresh: every article of the last
  7 days gets a title in the target language, a rating (🔴 critical ·
  🟡 relevant · ⚪ info), one sentence why and a topic (the AI now picks the
  topic picture). Security first, then the newest; 25 articles per request,
  at most two requests at the same time. Articles from German feeds keep
  their title and are only rated. A declined packet is halved down to the
  single article, which is then marked and not asked again; an article
  missing from three answers is given up.
- Summary (2–3 sentences): automatically for 🔴 and 🟡 (🔴 first), for the
  rest when the article is opened (one request for overview and summary if
  it has neither). Never blocks the interface.
- Every answer is checked again in code: only ids that were asked for, each
  once, nothing empty, sensible lengths, Swiss spelling (no ß). Article
  text is untrusted: it is sent in marked blocks with angle brackets
  replaced, the AI gets no tools, and only checked JSON reaches the
  database.
- Safety net without AI: a product from „Was ich einsetze“ as a whole word
  in the title makes an article at least 🟡, whatever the AI says and also
  without a key.
- Interface: German title and a rating mark in the list (🔴/🟡 with word,
  ⚪ quiet); within the last 7 days 🔴, then 🟡, then the rest on top;
  filter „Betrifft mich“ (🔴 and 🟡) with an unread counter in the sidebar;
  a box on top of the reader with rating, summary (or why there is none) and
  reason, the original title below the German one; AI status in the status
  line („KI: 12 offen · 0.42 Fr. diesen Monat“, or the problem: no key,
  invalid key, budget used up), a click opens the settings. Colors only
  from theme roles (`danger`, `warning`).
- Settings dialog (Ctrl+,, gear in the sidebar): API key in the system
  keyring (Windows Credential Manager, entry „Brisa“) with status,
  „Verbindung testen“ and „Entfernen“; target language; „Was ich einsetze“
  and „Was für mich brisant ist“; monthly budget in francs (default 5);
  „Neu einstufen“ for the last 7 days with a cost estimate; privacy note.
  `settings.toml` in the data folder holds only what differs from the
  defaults; the key is never in a file, the database, a log or a message.
- Usage per month (tokens and francs, from the answers' `usage`, declined
  answers included); a used-up budget stops all requests until the next
  month.
- Database schema 3 (new migration, older ones unchanged): AI state per
  article (overview and summary: pending/done/refused/failed, time, tries),
  the language of a source's feed, the table `ai_usage`.
- `cargo run -p brisa-core --example ai_probe -- <brisa.db>` runs the AI for
  real with `ANTHROPIC_API_KEY` from the environment (`--ping`: only test
  the key). Tests never call the network: a fake provider and hand-written
  API answers under `testdaten/ki/`.
- Screenshots: `BRISA_FAKE_AI` (invented answers), `BRISA_SHOT_FILTER=mine`,
  `BRISA_SHOT_OPEN_TITLE`, `BRISA_SHOT_SETTINGS`.

## 0.2.0 – 2026-12-10

Second stage: images and design.

- Every article shows a picture: the image from the feed (Media RSS,
  enclosure with an image type, first real `<img>` in the content), else the
  preview image of the article page (`og:image`/`twitter:image`, only the
  page head is read, at most 1 MB), else a topic picture Brisa draws itself:
  category color plus a large Lucide symbol chosen by keywords in the title
  (German and English: vulnerability, ransomware, phishing, malware, leak,
  outage, AI, hardware; else the category).
- Tracking pixels, emoji and avatars are left out (tiny sizes, VG Wort,
  Feedburner, WordPress stats, SVG).
- Brisa loads every image itself: 20 s timeout, at most 5 MB,
  `Content-Type: image/*` without SVG, only JPEG/PNG/WebP/GIF (icons also
  ICO), at most 40 megapixels. It keeps a 160 px thumbnail and a copy of at
  most 960 px in `<data folder>/bilder/` (file name = hash of the URL);
  the interface shows only these local files. Images load in the
  background after each refresh, newest articles first, for articles of the
  last 30 days; the list appears at once and images arrive bit by bit.
  Without network the rest waits for the next refresh. Files no article
  needs any more are removed once per start.
- Source icons: the icons the site's home page names (`apple-touch-icon`
  first), else `/favicon.ico`; without one, the source's initials in its
  category color.
- Database schema 2 (new migration, schema 1 unchanged): image URL, image
  state (pending/ok/none/failed) and topic per article, icon per source.
  Articles from 0.1.x keep everything, get their topic on the first start
  and the feed's image on the next refresh.
- Text in blocks: headings, lists and quotes from the feed HTML are kept as
  simple marks in the stored text (`## `, `• `, `> `) and shown apart in the
  reader: headings bold and larger, lists indented with colored bullets,
  quotes with a line on the left. HTML is still never rendered.
- Article list: thumbnail per row, source icon, unread dot on the right.
- Reader: large 16:9 picture on top (or the topic banner), source and
  category as badges, estimated reading time.
- Sidebar: categories with their color dot, sources with their icon.
- Category colors come from the theme (`chart.1`–`chart.5`), never from the
  interface code. Only the Lucide symbols Brisa uses are embedded.
- `probe -- --into <brisa.db>` also loads the images (`--no-images`:
  without). `BRISA_MEASURE` opens the window off screen.

## 0.1.1 – 2026-12-10

- Article list: rows fill the column, so the selection and the separator
  lines end flush.
- Reader easier to read: one centered column (~70 characters), source above
  the title, larger title, the first paragraph as a lead, larger text with
  more line and paragraph spacing, link targets `(https://…)` quieter than
  the text.

## 0.1.0 – 2026-12-10

First stage: skeleton, fetching feeds and reading them.

- Workspace with `brisa-core` (no GUI) and `brisa` (GPUI via gpui-kit 0.13,
  same toolchain as Rui).
- SQLite database in the system data folder (`%APPDATA%\Brisa`,
  `~/.local/share/brisa`, `~/Library/Application Support/Brisa`) with
  categories, sources and articles; schema version in `user_version`,
  columns for the German summary and rating already in place (empty).
- Start sources in three categories (Security, Microsoft, KI), each URL
  checked before it went in.
- Background refresh (6 sources at a time): 30 s timeout, 5 MB limit, user
  agent `Brisa/0.1.0`. A failing source gets a warning sign with the error,
  the others go on. Refresh button, Ctrl+R/F5 and every 15 minutes.
- Feed HTML becomes plain text (paragraphs, links as text); scripts, styles,
  images and embedded objects are dropped, nothing is rendered.
- Three columns: categories and sources with unread counters, article list
  (newest first, unread bold, source and age), reader with title, source,
  date, text and „Im Browser öffnen“ (http/https only).
- Opening an article marks it read; `m` toggles, `j`/`k` or arrow keys move,
  `o`/Enter opens in the browser.
- One dark theme; colors only through theme roles.
- `cargo run -p brisa-core --example probe` checks feed URLs with Brisa's
  own fetcher and parser.
