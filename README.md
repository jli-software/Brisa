# Brisa – a personal news reader

A desktop news reader for IT security, AI and Microsoft news, written in
Rust with [GPUI](https://www.gpui.rs/) (via gpui-kit). Not to be confused
with the JavaScript framework of the same name.

![Brisa](docs/screenshot.png)

- Spaces to browse: **Start** (everything fresh of the last two days, every source there, mixed from the AI ratings, newest first, the most important unread story of the last 12 hours big in front – how many and how much of what is yours to set), **Leicht** (one short line per story), **Dringend** (only what concerns you, as tiles), and one per category (an endless wall, newest first, a line per day) – as a wall of tiles, cards with the reader beside them, or one at a time (focus); a priority per source
- Calm walls: Brisa fetches in the background, but the wall never moves by itself – new stories wait behind „7 neue – zeigen“ (click or `r`); read ones stay where they are
- A click on a tile opens the article as a card over the wall: picture, the AI's summary, whether it concerns you, the links from the article and the text the feed gives; ← → page through the wall, Esc or a click beside goes back to the same place. Read stories stay where they are (pale, with a check mark) until something new comes in
- The same article from two feeds of one site (a site's „latest“ feed and its sections) is shown once, read once
- Your own sources in your own categories: paste a site's address and Brisa finds all its feeds (RSS, Atom, JSON Feed; also YouTube, GitHub, Mastodon, Bluesky, Substack, Medium), tick the ones you want; manage them as tiles with their state, OPML import and export (or drop the file on the window)
- Full-text search, light and dark theme, a command palette (Ctrl+K)
- In German or English (switch any time, per device), and every article readable in your language: what it means for you, hard terms explained, and a reading version of articles in another language (AI via Claude Haiku or DeepSeek with your own key, or your ChatGPT subscription through Codex)
- Two kinds of categories: **Sicherheit** rated by your own radar (🔴 critical · 🟡 relevant · ⚪ info, with a reason), **News** rated on the merits (⭐ important, marks like „Neues Modell“)
- **GitHub**: discover the projects of the day, week or month as a wall of their own pictures, browse hundreds of fresh projects by area (AI agents, skills and MCP, frameworks, tools, self-hosted, apps), save what interests you, and follow projects you use – Brisa shows their important versions only, with what is new in your language
- **Status and ticker**: one light per service you depend on (Claude, GitHub, Cloudflare, Azure, Microsoft 365 … or any status page you paste), open incidents at a glance, and one ticker of what just happened – fast sources, status events, your watch words; notifications only if you switch them on
- Microsoft 365 Service Health and Message Center (with sign-in, later)

Status: **0.20.0** – runs on Windows, Linux (x86_64, aarch64) and macOS
(Apple Silicon) and updates itself from signed GitHub releases. Fetching feeds and reading them works, every article
shows a picture, and the AI (Claude Haiku 5.5, with your own API key) gives
the articles of the last 7 days a title in your language and a rating –
security news by your radar, AI news on the merits – and helps reading
them: „Für dich“ (For you) or „Kurz gesagt“ (In short), „Technisch erklärt“
(Technically explained) for news, „Kurz erklärt“ (Explained briefly) and a
reading version. You manage sources and categories yourself, search all
articles, choose light, dark or the system theme, keep several devices in
step through a sync folder, and use Brisa in German or English. Microsoft
365 follows.

## Language / Sprache

Brisa speaks **German** (the main language, Swiss spelling) and
**English**. On the first start it follows the system: German if the
system's preferred language is German, otherwise English. Settings →
General → **Language** („Sprache“: *As the system* · *Deutsch* · *English*)
switches at once, without a restart – the window, open dialogs, the command
palette and the key hints; the palette also has „Switch language“. The
choice stays on this device and never goes into the sync folder.

The AI writes in the **target language** (settings, „AI“); left empty it
follows the interface. With English as target, English articles get no
reading version and German ones do. Not translated: the names of sources
and categories (also the start categories „Security“, „KI“, „Microsoft“),
article texts beyond what the AI writes, and log messages.

![Brisa in German, light](docs/screenshot-de.png)

All interface texts live in `core/locales/de.toml` and `en.toml`, one key
each, with placeholders and singular/plural forms; a test checks that both
files have the same keys and placeholders and that every key in the code
exists. Another language is a third file plus one more `Lang` in
`core/src/i18n.rs` (code, own name, table).

## Install

**Linux and macOS** – from the latest release, no root needed; run it again
to update:

```bash
curl -fsSL https://raw.githubusercontent.com/jli-software/Brisa/main/install.sh | bash
```

`--uninstall` removes Brisa again (`… | bash -s -- --uninstall`); articles,
settings and the AI key stay. Linux: `~/.local/bin/brisa` plus an entry in
the app menu; macOS: `/Applications/Brisa.app`.

**Windows** – `brisa.exe` from the
[latest release](https://github.com/jli-software/Brisa/releases/latest), a
portable program; put it in a folder of your own (e.g.
`%LOCALAPPDATA%\Programs\Brisa`).

<a id="android"></a>**Android** (9 or newer, arm64) – `brisa-android-arm64.apk` from the
[latest release](https://github.com/jli-software/Brisa/releases/latest). For
updates, add `https://github.com/jli-software/Brisa` in
[Obtainium](https://obtainium.imranr.dev). The SHA-256 fingerprint of its
certificate, for a check with AppVerifier (`io.github.jli_software.brisa`):

```
89:DF:B2:3E:6D:27:99:5D:58:64:EB:87:D1:23:8D:E6:E6:FA:80:6E:70:F7:2E:07:48:66:5A:0A:44:2C:01:5E
```

The app is for reading: the wall, the card, colors, search and your sources.
With a [sync folder](#sync-folder) it also shows what the AI on your computer
found. With a key of its own (settings → „KI“, Claude or DeepSeek) the phone
prepares articles itself, after each fetch. **In the background** it fetches
and prepares every 3 hours (or every hour, or never), only on Wi-Fi and not
on a low battery; Android decides the exact moment. For this the app asks for
`RECEIVE_BOOT_COMPLETED` (the round survives a restart) and
`ACCESS_NETWORK_STATE` (to wait for Wi-Fi). Notifications, GitHub, Status and
Entwickler are on the desktop only for now.

**Updates** – Brisa looks for a new release shortly after the start and
every 24 hours, downloads it in the background and replaces itself; the new
version runs after the next start (or „Jetzt neu starten“). Every package is
signed (see below); Brisa and `install.sh` install nothing without a valid
signature, and never a lower version. Settings → „Nach Updates
suchen“ looks right away; „Automatisch aktualisieren“ turns the automatic
look off; a Brisa built from source or in a folder it
cannot write to never updates itself.

## Updates and signatures

Each release file comes with up to two minisign signatures, both over the
file and the trusted comment `brisa <version> <file>` (so an older signed
package cannot pass as a newer one, nor a Linux package as `brisa.exe`):

| File | Scheme | Public key |
|---|---|---|
| `<file>.minisig` | Ed25519 (classic) | `RWT9HqG9gsUxWuPMpgcPnJliEIqLFPWAlRzK+ILYjklmxvev4Oq5Mar9` |
| `<file>.minisig2` | SLH-DSA-SHA2-128s (post-quantum, hash-based, FIPS 205), since 0.12.1 | `U0yWT4vZf7ES1KOhKWiu3VwK7GyJPapgjjz8l80bzU1UA1e/FhHzZTXj` |

Every Brisa checks `.minisig`; a Brisa that knows the post-quantum key
requires `.minisig2` as well, so forging the classic signature alone (one
day with a quantum computer) is not enough to ship code to it. Older
versions ignore `.minisig2` and keep updating. `install.sh` checks
`.minisig` with `minisign` or OpenSSL 3, and `.minisig2` with minisign 2 or
OpenSSL 3.5 – on a machine with neither it says so and relies on the
classic one; the installed Brisa checks both from then on.

Check a file yourself:

```bash
minisign -Vm brisa-linux-x86_64.tar.gz -P RWT9HqG9gsUxWuPMpgcPnJliEIqLFPWAlRzK+ILYjklmxvev4Oq5Mar9
minisign -Vm brisa-linux-x86_64.tar.gz -x brisa-linux-x86_64.tar.gz.minisig2 -P U0yWT4vZf7ES1KOhKWiu3VwK7GyJPapgjjz8l80bzU1UA1e/FhHzZTXj   # minisign 2
sha256sum -c SHA256SUMS.txt --ignore-missing
gh attestation verify brisa-linux-x86_64.tar.gz --repo jli-software/Brisa   # built by this repository's CI
```

## Build

Requirements: [rustup](https://rustup.rs/) (the toolchain in
`rust-toolchain.toml` is installed automatically); on Windows the MSVC build
tools; on Linux a C compiler and these development files (Debian/Ubuntu):

```
sudo apt-get install build-essential pkg-config libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev \
  libvulkan-dev libfontconfig-dev libfreetype-dev libasound2-dev \
  libssl-dev libzstd-dev
```

```
cargo build --release          # target/release/brisa(.exe)
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

On Linux, `./scripts/install-from-source.sh` builds Brisa and installs it
for the current user (`~/.local/bin/brisa` and an entry in the app menu);
run it again to update, `--uninstall` removes it (the data stays). A
self-built Brisa does not update itself from releases.

Releases: pushing a tag `v<version>` (matching `Cargo.toml`) builds, tests
and packages every platform in GitHub Actions, signs each file with the
secrets `MINISIGN_KEY` (Ed25519) and – once set up with
`scripts/make-pq-signing-key.sh` – `MINISIGN_KEY_PQ` (SLH-DSA, through
`cargo run -p brisa-core --example sign`), checks the signatures with the
updater's own code and publishes the release with `SHA256SUMS.txt` and a
build provenance attestation. Every action is pinned to a commit, and
`cargo deny --all-features check` (`deny.toml`) guards advisories, licenses
and sources on every build.

### Android app

The same core as a library, an interface in Kotlin and Jetpack Compose. No
library beyond AndroidX, Kotlin and JNA; `gradle/verification-metadata.xml`
pins the checksum of every file Gradle loads. After a change of versions:
`./gradlew --write-verification-metadata sha256 assembleRelease`, and for
`aapt2` the sums of both the `-osx` and the `-linux` file.

Requirements: JDK 17 or newer, the Android SDK with `platforms;android-37.2`,
`build-tools;36.0.0` and `ndk;29.0.14206865` (`ANDROID_HOME` set), and

```
rustup target add aarch64-linux-android
cargo install cargo-ndk --locked
cd android && ./gradlew assembleRelease   # app/build/outputs/apk/release/
```

Gradle builds the library with Cargo and lets UniFFI write its Kotlin side;
neither is checked in. The core alone, as Android gets it:
`cargo test -p brisa-core --no-default-features` and
`cargo test -p brisa-ffi`.

A local build is signed with a debug key. The release job signs with the key
that the maintainer made once with `scripts/make-android-signing-key.sh`
(secrets `ANDROID_KEYSTORE` and `ANDROID_KEYSTORE_PASSWORD`) and checks the
result against `android/signing-certificate.txt`; Gradle never sees that key.
Without the secrets everything builds, only the release has no APK.

## Layout

- `core/` – crate `brisa-core`: database (SQLite), fetching (`reqwest`),
  parsing (`feed-rs`), HTML → plain text with block marks, images (find,
  load, shrink, cache), topics, settings, the keyring, the AI (provider
  trait, Claude over HTTP, prompts, answer checks, background work, safety
  net). No GUI code.
- `app/` – crate `brisa`, binary `brisa`: the interface.
- `ffi/` – crate `brisa-ffi`: the core as a library for Android (UniFFI),
  without the desktop parts (feature `desktop` of `brisa-core`). The app
  hands in the access to its sync folder (`SyncStore`).
- `android/` – the Gradle project of the Android app.
- `testdaten/` – feeds, a page, small images and hand-written AI answers
  (`ki/`) for the tests; no test touches the network.

## Quellen hinzufügen (adding sources)

Copy a site's address in the browser – `golem.de`, `heise.de`,
`microsoft.com` – and press **Ctrl+V** (Cmd+V) in Brisa outside a text
field. „Quelle hinzufügen“ opens and lists every feed Brisa finds, the best
one ticked, each with its entries per day and a category suggestion (one
with ≈ 40 a day or more is marked yellow and not ticked). Tick more, pick
another category if you like, „3 hinzufügen“. Feeds you already have are
greyed out; nothing found says „Kein Feed gefunden“. Ctrl+N and the field
„Adresse einfügen“ in „Quellen verwalten“ do the same.

Where Brisa looks, in this order (in parallel, about a second):

- the address itself, if it is a feed (RSS 0.9x/1.0/2.0, Atom, JSON Feed);
- a small built-in list of sites whose feeds are hard to find
  (`core/src/directory.toml`: Golem, heise, Microsoft – with the services
  that need a sign-in, shown as „kommt bald“);
- the feeds the page announces (`<link rel="alternate">`), and links on the
  page that look like feeds or a page listing feeds (same site only);
- the feed of known services from the address: YouTube channel, GitHub
  releases and tags, Mastodon (`@user`), Bluesky profile, Medium,
  Substack (Reddit switched its feeds off in November 2026);
- the usual paths (`/feed`, `/rss`, `/rss.xml`, `/atom.xml`, `/feed.xml`,
  `/index.xml`) when nothing else turned up.

Comments, podcast and empty feeds come last. No AI is involved: Brisa only
fetches the site and the candidates.

„Quellen verwalten“ shows the categories on the left and the sources of
one as tiles: icon, articles per week, a dot (green works, yellow nothing
new for 3 days, red the last fetch failed – the reason on hover), the
priority arrow. Hover a tile to edit, set its priority or delete it.
Dropping an `.opml` file on the window imports it.

## Data

One SQLite file, `brisa.db`, the image cache `bilder/`, `settings.toml`
(only what differs from the defaults) and, with a sync folder, `sync/`
(the last synced state) in the data folder of the system:

| System  | Folder                                  |
|---------|-----------------------------------------|
| Windows | `%APPDATA%\Brisa`                       |
| Linux   | `~/.local/share/brisa`                  |
| macOS   | `~/Library/Application Support/Brisa`   |

Brisa fetches every 5 minutes (per source: 5, 30, 60 or 360 minutes,
„Quellen verwalten“) and asks with ETag/Last-Modified, so an unchanged feed
costs almost nothing. A new source marks entries older than 3 days as
read; articles older than 60 days are deleted with their AI result and
picture (both in the settings, 0 = never) – colored ones stay.

`BRISA_DATA_DIR` points Brisa to another folder, `BRISA_NO_REFRESH=1`
starts without fetching (and without looking for updates),
`BRISA_NO_UPDATE=1` never updates.

## AI

Brisa works with one of three providers, chosen per device in the settings
(KI / AI, „Anbieter“ / Provider): **Claude Haiku 5.5** (the default) or
**DeepSeek V4.1 Flash**, each with your own API key, or your **ChatGPT
subscription** through the sign-in of the Codex app (see below; desktop
only). All get the same requests and the same checks, and Brisa never
switches between them by itself.

**How it writes** („Aufbereitung“ / Preparation): the style (matter-of-fact,
simple or casual), how much („Kurz“, „Normal“, „Ausführlich“) and a wish of
your own in one sentence. A change applies to new articles.

**The whole article:** many feeds deliver only a teaser. When an article is
opened or gets a reading help and its text is short, Brisa fetches its web
page once and takes the text from there. That text stays on the device.

**First what you see:** the articles on the wall come first, in small packets
sent side by side.

### Claude (API key)

Brisa uses Claude Haiku 5.5 with your own Anthropic API key (a Claude
Console account with credit; a normal month costs well under one franc).
Enter the key in the settings (Ctrl+,); it lives only in the system keyring
(Windows: Credential Manager, macOS: Keychain, Linux: the Secret Service –
gnome-keyring or KeePassXC with Secret Service integration; entry „Brisa“).
Without a keyring (e.g. a bare sway session) the settings say so and Brisa
runs without AI. Without a key Brisa works as
before, and security articles naming a product from your radar
(„Produkte“) in a title about security are still marked.

- Every **category** has a style (settings, „Kategorien“): **Sicherheit**
  (default for Security and Microsoft) or **News** (default for KI and new
  categories), plus a free „Worauf achten“ hint for the AI (prefilled for
  KI). Changing the style never re-prepares silently: Brisa asks above the
  list, with an estimate of the cost.
- The **overview** rates every article of the last 7 days: a title in the
  target language (see Language) and one sentence why. It also **puts the
  article into the category that fits**, whatever category its source sits
  in: a download or a tip from a security feed lands under news, a
  vulnerability from a news feed under security (the source's category
  stays the fallback). And it gives each article a **significance** 1–3
  that lifts it in the mix. Sicherheit: 🔴 critical · 🟡 relevant · ⚪ info by
  your radar. News: ⭐ important or not, on the merits, and up to two
  marks (Neues Modell, Neue Funktion, Forschung, Sicherheit, Firmen & Geld,
  Recht).
- The **reading help** comes automatically for 🔴, 🟡 and ⭐, for the rest
  when you open the article: **„Für dich“** for 🔴/🟡 (what it means for
  you: servers or clients, public or internal, how urgent, what to do),
  **„Kurz gesagt“** for ⚪ and news (the hard facts), **„Technisch
  erklärt“** for news, **„Kurz erklärt“** (up to three hard terms) and, for
  articles in another language, a **reading version** of the whole
  text. `t` switches between it and the original. Articles in the target
  language are only assessed, not translated (when a feed names no language, Brisa
  recognises it).
- **Safety net:** a product from „Produkte“ in a title **about security**
  (a vulnerability, an attack, a patch, a CVE …) lifts the article to at
  least 🟡, whatever the AI says. A product name alone is not enough: „Start
  menu tool for Windows 11“ is no reason to worry.
- **Firmen** (settings, „Radar“): service providers, partners and makers you
  depend on. A security incident at one of them (hacked, data leaked, an
  outage) is 🔴 and lands in Dringend.
- **Stichwörter** (settings, „Radar“): a word from this list
  in a title about security lifts a security article to at least 🟡, like a
  product – but the list stays on your computer and never goes to the AI.
- **„Nur Betroffenes zeigen“** (per category, „Kategorien“): rated ⚪
  articles of that category fold into one line above the list; one click
  shows them.
- **„Betrifft mich“** in the sidebar shows 🔴 and 🟡 only; **„Wichtig“**
  shows ⭐, and each mark has its own filter (only with news categories).
- A **monthly budget** (default 5 francs, Claude and DeepSeek together, per
  device) stops all requests when it is used
  up; the settings (KI) show the cost of the month. The status line names
  the AI only when it needs a hand (no key, an error).

Your radar („Produkte“, „Firmen“, „Brisant“), the names of your categories and the title and text of the articles (up to 15 000
characters) go to the provider (Anthropic, DeepSeek in China, or OpenAI) with every request: do
not enter internal server names, IP addresses or personal data.

### DeepSeek (API key)

Choose „DeepSeek“ on the AI page and enter a key from
[platform.deepseek.com](https://platform.deepseek.com/api_keys); the account
needs credit. The key lives in the same place as the one for Claude, beside
it. Brisa uses `deepseek-flash` without its thinking mode. DeepSeek charges
double at its peak hours; Brisa's estimate knows them. The texts go to a
company in China.

### ChatGPT subscription (Codex)

With a ChatGPT plan that includes Codex, Brisa needs no API key: sign in
once with the Codex CLI (`codex login`, ChatGPT account), then choose
„ChatGPT-Abo (Codex)“ / „ChatGPT subscription (Codex)“ on the AI page.
Brisa reads the sign-in Codex left in `~/.codex/auth.json` (`$CODEX_HOME`
if set) and renews it there when it runs out, the way Codex does: it reads
the file again first, takes Codex' own lock files, writes back only if
nothing changed meanwhile, atomically and with the file's permissions.
Tokens never go into `settings.toml`, the database, the sync folder, a log
or an error message. (If Codex keeps its sign-in in the keyring instead of
the file, Brisa cannot see it and says so.)

- **Model:** the list Codex offers (from its model cache); default
  `gpt-6-luna`, fast and easy on the plan's limit. The model, like the
  provider, stays on the device.
- **No budget:** the subscription costs nothing per request; the AI page
  counts the requests of the month instead of francs. When the plan's limit
  is reached, Brisa waits until it is free again.
- **Unofficial:** OpenAI documents the ChatGPT sign-in for Codex itself,
  not its backend for other programs. It may change or stop working at any
  time; then switch back to Claude.

## Weiterfragen (ask an AI app)

From an article, **„Weiterfragen“** (button next to „Im Browser öffnen“, key
`a`, or the command palette) opens an AI app with a question about it
already in the prompt field. Nothing is sent: you read the question there
and send it yourself.

- **Targets:** Claude (default) and ChatGPT. Brisa tries the desktop app
  first (`claude://claude.ai/new?q=…`, `codex://threads/new?prompt=…`,
  both documented by their makers) and opens the web page
  (`https://claude.ai/new?q=…`, `https://chatgpt.com/?q=…`) when the app
  is missing. If nothing opens, the question lands in the clipboard.
- **Questions:** „Erklär mir das.“, „Betrifft mich das, und was muss ich
  tun?“, „Erklär mir das technisch genau.“ – editable in the settings
  („Weiterfragen“; `{titel}` and `{link}` place title and link) – plus an
  own question in the menu of the arrow.
- **Own targets:** a name and an address template with `{frage}` (also
  `{titel}`, `{link}`). Only `https://`, `claude://` and `codex://`, the
  placeholders only after the host, never a shell command. Without
  `{frage}` Brisa opens the address and puts the question into the
  clipboard.

**What goes along:** your question, the title and the link (the AI fetches
the article itself). With „Text mitgeben“ (settings, off by default) also
the reading version, cut to at most 6 000 characters and to what fits a
safe address (8 KB). **Never** your radar („Produkte“, „Firmen“,
„Brisant“, „Stichwörter“).

## GitHub (Entdecken, Stöbern, Folgen)

The GitHub icon in the left rail opens an area of its own; nothing of it
loads before you open it, so Start stays as fast as before.
Settings → **GitHub** hides it.

**Entdecken** (Discover) is GitHub's trending list – today, this week or
this month – as a wall of the projects' own pictures: the picture a
project chose for sharing, else the first real picture of its README (a
screenshot or logo, never a badge), else the owner's avatar on a plate.
GitHub's generated text card is never used. Logos sit whole on a plate
that fits them; screenshots fill the tile. „Nur Software“ (on by default)
shows only projects with downloads to install, and the platform buttons
narrow it to Windows, macOS, Linux, Android, iOS or other downloads. A click opens
the project as a card: description, stars, language, licence, latest
version, platforms, „Auf GitHub“, the project's website and „Folgen“. If
the trending page cannot be read, Brisa quietly shows the week's new
projects from GitHub's search (50 stars or more) instead.

**Stöbern** (Browse): fresh, popular projects of all kinds – not only
programs to install – in areas: KI-Agenten · Skills & MCP · Frameworks &
Modelle · Werkzeuge · Self-hosted · Apps (pills on top, „Alles“ for all).
Brisa asks GitHub's search for projects created in the last 90 days with
100 stars or more, one topic at a time (`ai-agents`, `mcp`,
`agent-skills`, `llm`, `cli`, `self-hosted`, `desktop-app` …), the most
stars first, and keeps the 60 with the most stars per area. Without a
GitHub key the search allows 10 questions a minute, so Brisa asks one
every 7 seconds, each topic at most every 12 hours, and only once you
opened „Stöbern“ (the first full round takes about two minutes; every
area has projects after the first six). The area of a project comes from
its topics, else its description; the AI decides only the unclear ones,
in the same request as its short title. „Neu mischen“ mixes the wall
anew – popular projects tend to come first, and a project found later
slots in without moving the others. Settings → GitHub hides areas.

To keep a project, give it a color (see **Farben** below): it stays even
when it falls out of every list. („Gemerkt“ of 0.18–0.20 became red.)

**Folgen** (Follow): follow a project from its card, by pasting its
address (Ctrl+V anywhere offers „Folgen (wichtige Versionen)“) or in the
settings. Per project a level:

| Level | Shows |
|-------|-------|
| Alle | every finished version |
| Wichtige (default) | versions with new features; the AI decides unclear ones |
| Nur grosse | big leaps only |

Previews (beta, rc, nightly, canary …) and deploy tags never show. The code
decides first: a new major version always shows, a minor or calendar
version and – at „Wichtige“ – a patch go to the AI with the shortened
release text, which rates it 1–3 and writes „Was ist neu“ in your
language. Without AI a minor version shows and a patch does not. Several
versions of one project in a row become one tile. The follow list syncs
with `quellen.toml`.

Brisa reads GitHub's public pages and release feeds like a browser, one
project after another, and needs no GitHub account or key. Only
„Stöbern“ and the search fallback use GitHub's API; if GitHub asks for a
pause, Brisa waits (a pause of the search stops only the search).

## Farben (colors)

Five fixed colors – Rot, Orange, Gelb, Grün, Blau – for articles and
GitHub projects alike; one item can carry several.

- **Mark:** right-click a tile or card – the row of five circles on top
  switches a color on or off (a check and a ring: set). Keys `1`–`5`
  switch a color of the chosen article or project (the open card, the
  cursor, else the tile under the pointer), `b` the color used last (red
  at first). In a text field the keys stay letters.
- **See:** round dots top right on the picture, one per color; the
  tooltip names it.
- **Find again:** below the areas in the left rail (in the list view in
  the sidebar) one dot per color in use. A click opens its wall:
  articles and projects mixed, newest coloring first, pills of the colors
  in use with their counts on top. Click the big name to rename the color
  (Enter saves, empty = its own name again); the name travels to your
  other devices.
- Colored articles are never deleted after 60 days, nor their pictures.
- „Betrifft dich“ of the AI stays apart: colors are only yours.

## Status und Ticker

The pulse in the left rail opens **Status**, before GitHub (Settings →
**Status und Ticker** hides it). Nothing of it is fetched before you add
a service.

**Lage** (overview): one light per service – green in order, blue
maintenance, yellow degraded, red outage – the open incidents with their
last update, and a short history. A click on a service shows its
components; the bell beside one mutes it (it still shows its light and
stays in the history, but no longer reaches the ticker or a
notification). Details sit in tooltips.

**Dienst hinzufügen** (add service): paste the address of a status page,
or click a preset (Claude, OpenAI, GitHub, Cloudflare, npm, crates.io,
Proton, Tailscale, Google Cloud, Azure, Microsoft 365). Brisa recognises
Statuspage, incident.io and Instatus pages by their headers and HTML and
reads their public summary (with ETag, never more than needed); Google
Cloud, Azure and the public Microsoft 365 page have their own readers.
Any other page is followed through its history feed. Services are looked
at every 5 minutes, every 2 while something is open (±20 % so not all
ask at once); after errors Brisa waits longer, and a `Retry-After` is
honoured. Services and muted components travel in `quellen.toml`
(`[[status]]`).

**Ticker**: one list of what just happened – new entries of sources you
marked as ticker (the broadcast button in „Quellen verwalten“; fetched
every 2 minutes, 1 or 5 in the settings), status events (new, worse,
resolved), articles with one of your **watch words** (Settings → Status
und Ticker, from all sources) and important articles. The first fetch
never floods it.

**Benachrichtigungen** (notifications) are off by default. Settings →
Benachrichtigungen switches them on for this device and sets a threshold
per kind – Aus / Hoch / Ab Mittel / Alles. High is an outage or 🔴; middle
is degraded, 🟡, significance 3 or a watch word; low everything else new.
What stays below the threshold you see only in Brisa. Several entries of
one source become one notification, never more than three at once. On
macOS notifications need the installed app (a bundle); on Linux a
notification daemon.

Status pages are untrusted like feeds: their text is shown as plain text,
shortened, without control characters or markup; links open only as
`http`/`https` in the browser; a status page is never in your own
network. No AI reads them.

## Entwickler (developer changes)

The `</>` button in the left rail – after Status, before GitHub – opens
**Entwickler** (Settings → Status und Ticker hides it). It answers one
question: what changed in the tools I build on, and do I have to act?
Nothing is fetched before you follow a maker.

**Änderungen** (changes): one tile per maker. The most pressing entry of
the last two weeks is big, two more small, with counters per grade;
a red border means something breaks. Each entry is graded **Breaking**
(something to do: a removal, a deprecation, a change with a date),
**Neu** (worth knowing) or **Nebensache** (a fix, a patch version).
Rules decide first (version numbers, words like “removed” or
“deprecated”, a date ahead in the text, the page's own tags); only
unclear entries go to the AI, in the same call as a short title. The
nearest deadlines stand above the tiles as chips. A click opens an entry
as a card with its text, grade, date and **Original öffnen** – every
entry keeps the link to the page it came from.

**Fristen** (deadlines): shutdown dates from the makers' deprecation
pages with a countdown – orange within 30 days, red within 7. A deadline
that comes within 30 days is reported once as high.

**Hersteller** (makers): presets for OpenAI, Anthropic, Gemini, Mistral,
GitHub, Microsoft Graph, Rust and Apple. One click follows all channels
of a maker (changelog pages, deprecation pages, SDK releases, CLI
releases, blogs); single channels can be switched off. Filters are part
of the presets (Codex: only entries with “Codex” in the title; SDK
releases without alpha, beta or nightly). Or paste any address: a
Markdown or HTML page with dated headings, a feed, or a page with tables
of shutdown dates – Brisa finds out which.

Channels are looked at every 45 minutes (±20 %), longer after errors;
`Retry-After` and ETag are honoured, pages are limited to 12 MiB and
never in your own network. The first look of a channel shows its
entries but never reports them. New entries go to the ticker; as
notifications only from „Hoch“ on by default (Breaking and near
deadlines; Settings → Benachrichtigungen → Entwickler). Followed makers
and switched-off channels travel in `quellen.toml` (`[[dev]]`).

Changelog pages are untrusted like feeds: Markdown is never rendered,
text is shown plain, links open only as `http`/`https` in the browser;
the AI gets the entries in marked blocks and answers only in a fixed
schema.

<a id="sync-folder"></a>

## Auf mehreren Geräten (sync folder)

Settings → **„Sync“** → „Ordner wählen …“: pick a folder
that your cloud client (kDrive, OneDrive, Nextcloud, Dropbox …) brings to
your other devices. Brisa keeps a folder `Brisa/` in it:

| File | What |
|------|------|
| `einstellungen.toml` | every setting that differs from the defaults (theme, fetching, updates, AI profile and styles, budget, „Weiterfragen“) |
| `quellen.toml` | categories in order, their sources and intervals, followed GitHub projects with their level, status services, followed makers of „Entwickler“ with their switched-off channels; lists of later versions (and the `[[github_saved]]` of 0.18–0.20) are kept as they are |
| `gelesen/<device>-YYYY-MM.txt` | read / unread, one file per device and month |
| `ki/<device>-YYYY-MM.jsonl` | AI rating and reading help: another device takes them instead of paying again |
| `farben/<device>.txt` | colors on and off, the colors' names; never pruned (the newest change of any device wins) |
| `konflikte/` | merged conflict copies of the cloud client, kept 30 days |

Both TOML files carry `format = 1` and can be edited by hand. `<device>` is
the computer's name plus a short random id. Device files of `gelesen/`
and `ki/` older than 60 days are deleted. Update every device to 0.21 or
later before you start coloring: older versions do not read `farben/`.

**Never in the folder:** the API key or any other key or login (they stay
in each device's keyring), the database, articles, images, and the sync
folder setting itself. The budget is synced as a setting; each device
counts its own spending.

**On the next device** choose the same folder: Brisa asks „Übernehmen“
(this device takes the folder's state) or „Zusammenführen“ (both together;
on equal entries the folder wins). Then changes arrive without a restart –
at the start, when the window gets the focus, every 2 minutes, after a
refresh and a few seconds after a change.

**Conflicts:** every device writes only its own `gelesen/` and `ki/` files,
so those never collide. The two shared files are written atomically and
merged three ways against the last synced state: different changes on two
devices both stay, a source deleted on one device and edited on another
stays. Only the same setting changed on two devices takes the newer
change; the page „Sync“ says which. Conflict copies the cloud
client makes (`quellen_conflict_…`, `quellen (conflicted copy …)`,
`quellen-PC.toml` …) are merged too and moved to `konflikte/`.

A missing folder (cloud not connected), a broken or too large file or one
from a newer Brisa leaves the device as it is and shows one line in the
sidebar; the settings say what is wrong. „Ausschalten“ stops syncing on
this device and leaves the files. Without a sync folder nothing changes.

**On Android** (0.25 or later): settings → „Sync-Ordner“ → „Ordner wählen“
opens Android's folder picker; choose the same `Brisa/` folder in your cloud
app (or the folder above it). Brisa may then open that folder and nothing
else. It syncs on opening, after a fetch and on leaving the app – not while
it is closed, except in the background round (see Android). The cloud app uploads in its own
time: if it holds back a change of the sources or settings for long and a
computer changes the same file meanwhile, the later upload wins; the version
history of the cloud has the other one.

## Keys

| Key                | Action                       |
|--------------------|------------------------------|
| Ctrl+R, F5         | Refresh everything and show what came (due sources also every 5 min) |
| r                  | Show the new stories („N neue – zeigen“) |
| j / ↓, k / ↑       | Next / previous article      |
| → / ←              | On the wall: next / previous card |
| m                  | Toggle read / unread         |
| o, Enter           | Open in the browser          |
| t                  | Reading version / original   |
| a                  | Weiterfragen: ask the default AI app about the article |
| 1 – 5              | Color Rot / Orange / Gelb / Grün / Blau on or off |
| b                  | The color used last on or off (red at first) |
| Ctrl+C (Cmd+C)     | Copy the selected text (select with the mouse, double/triple click for word/paragraph) |
| Esc                | Clear the selection, close the card |
| Ctrl+K             | Command palette (every command) |
| Ctrl+F             | Search (Enter opens the first hit, Esc clears) |
| Ctrl+N             | Add a source                 |
| Ctrl+V (outside a field) | Add the address from the clipboard |
| Ctrl+,             | Settings                     |
| Ctrl+Q             | Quit                         |

On macOS Cmd replaces Ctrl.

## Tools

- `cargo run -p brisa-core --example probe [url …]` fetches and parses
  feeds with Brisa's own code (without URLs: all start sources);
  `-- --find <address> …` lists all feeds of a site like „Quelle
  hinzufügen“ (`BRISA_TRACE=1`: every request);
  `-- --into <brisa.db>` fills a test database and loads its images;
  `-- --github trending | browse [<topic> …] | repo <owner/name> … |
  follow <owner/name> … | fill <brisa.db> [--browse] [--save <owner/name>]
  [<owner/name> …]` reads GitHub with Brisa's own code (lists, the
  searches of „Stöbern“ with projects per area and time, a project page,
  releases with their levels, or a whole test database with pictures,
  „Stöbern“, saved and followed projects).
- `cargo run -p brisa --features screenshot` with
  `BRISA_SCREENSHOT=shot.png` renders the window into a PNG without showing
  it (`BRISA_SHOT_OPEN=<n>` opens article n first).
  `BRISA_SHOT_OPEN_TITLE=<part>`, `BRISA_SHOT_FILTER=mine|wichtig|mark-<key>`
  and `BRISA_SHOT_SETTINGS=1|allgemein|umfeld|ki|kategorien|weiterfragen|github`
  (`BRISA_SHOT_STYLE=<category>` switches its style there),
  `BRISA_SHOT_ASK=1|<target>` (the menu of „Weiterfragen“),
  `BRISA_SHOT_SYNC=<folder>|1` (with `BRISA_SHOT_SETTINGS=allgemein`: the
  section „Sync-Ordner“; a folder is set up, so never a real cloud folder),
  `BRISA_SHOT_GITHUB=entdecken|stoebern|stoebern-karte|gemerkt|folgen|karte|version`
  (the GitHub area, `BRISA_SHOT_GITHUB_PERIOD=heute|woche|monat`,
  `BRISA_SHOT_GITHUB_AREA=agents|skills|frameworks|tools|selfhosted|apps`),
  `BRISA_SHOT_VIEW=wand|liste|fokus`, `BRISA_SHOT_SIDEBAR=1`,
  `BRISA_SHOT_BUNDLE=<source>` (opens its bundle), `BRISA_SHOT_READER=0`,
  `BRISA_SHOT_MENU=x,y` (right click there: priority of a source),
  `BRISA_SHOT_ORIGINAL=1` and
  `BRISA_SHOT_SCROLL=<px>` show other views; `BRISA_FAKE_AI=1` uses
  invented AI answers without network (`BRISA_FAKE_AI=<title part>` declines
  those, `BRISA_FAKE_AI=schreibt` leaves the reading help unwritten).
- `cargo run -p brisa-core --example ai_probe -- <brisa.db>` runs the AI for
  real on a (copy of a) database, with `ANTHROPIC_API_KEY` from the
  environment; `--ping` only tests the key. It costs a little money.
  `--codex [--model <slug>]` uses the ChatGPT subscription through the
  Codex sign-in instead (no key needed).
- `BRISA_MEASURE=1 BRISA_QUIT=1 brisa` prints the time to the first frame
  (the window opens off screen).

## Security

Connections use TLS through rustls with aws-lc-rs and offer the hybrid
post-quantum key exchange X25519MLKEM768 first (with classic X25519 next to
it): AI keys and tokens sent to Anthropic or OpenAI, and the update
downloads from GitHub, stay closed even if recorded now and attacked with a
quantum computer later. Servers that do not know it answer classically.
Certificates are checked by the operating system (Keychain, Windows
certificate store, the system CA bundle on Linux).

Feed content is untrusted: HTML is converted to text and never rendered,
only `http`/`https` links open (in the system browser), every request has a
timeout, a size limit and a neutral user agent. Images are loaded by Brisa
itself (raster formats only, no SVG, size and pixel limits), shrunk and
shown only from the local cache; tracking pixels are dropped.

Looking for feeds never reaches into your own network: candidates, pages
and images on `localhost`, private, link-local or `.local`/`.lan` addresses
are refused, and a redirect may not lead there (nor to anything but
`http`/`https`, nor more than 5 times). Only an address you type yourself
may be local (a feed on your own server). Feeds cannot pull in files or
other addresses through XML entities, a compressed answer counts after
unpacking (5 MB), item links other than `http`/`https` are dropped, and an
OPML file is read up to 5 MB and 2000 feeds, web addresses only.

Article text sent to the AI is untrusted too: it goes in marked blocks, the
AI has no tools, and its answer must match a JSON schema and is checked
again before anything is stored. The reading version is shown as
plain text with the reader's own marks, never as HTML. A manipulated rating cannot hide a
security article that names one of your products or companies (safety
net). An API key is only
in the system keyring (on Android encrypted with a key of the Android
Keystore, outside the backup), never in `settings.toml`, the database, a log or an
error message. The Codex sign-in stays in Codex' own `auth.json`; Brisa
only reads it and renews it in place (see AI).

„Weiterfragen“ hands the system only addresses with `https`, `claude` or
`codex` and a host, built from templates whose placeholders sit after the
host; the article text is cleaned (control and invisible characters
removed), cut and percent-encoded into the query, and opened without a
shell (`open`, `xdg-open`, `url.dll`). The address is checked again right
before it opens.

GitHub content is untrusted like feeds: names, descriptions and release
texts are shown as plain text, pictures go through the same image checks,
and project links open only on `https://github.com`. Release texts go to
the AI in marked blocks, its answer has a strict schema. Projects whose
name or description point to adult content never reach the wall.

Files in the sync folder are untrusted as well: size limits (1 MB for the
shared files, 20 MB per device file), only `http`/`https` feed addresses,
names and texts cut and cleaned, AI results checked like the AI's own
answers. A file Brisa cannot use is left alone and named in the settings.

## License

MIT, see `LICENSE`. Third-party components (GPUI and gpui-kit under
Apache-2.0, Phosphor icons under MIT, Lucide icons under ISC, the fonts Inter and Noto Sans under the
SIL Open Font License) are listed in `THIRD-PARTY-LICENSES.md`.
