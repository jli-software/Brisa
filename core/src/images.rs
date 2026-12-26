//! Images: find one per article, load it, shrink it, keep it in the cache.
//!
//! Order per article: an image from the feed ([`from_entry`]), else the
//! preview image of the article page (`og:image`, [`step`]), else the
//! interface draws a topic picture. Brisa loads every image itself
//! ([`crate::fetch::Kind::Image`]: timeout, 5 MB, `image/*` without SVG),
//! decodes only JPEG/PNG/WebP/GIF (icons also ICO) within a pixel limit,
//! stores a small and a large copy under `<data folder>/bilder/` (name =
//! hash of the URL) and the interface shows only those local files.

use std::collections::HashSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use sha2::{Digest as _, Sha256};

use crate::db::{Db, ImageState};
use crate::fetch::{FetchFn, Kind};
use crate::{html, links};

/// Thumbnail for the list: a square, cut to fill.
pub const SMALL_SIDE: u32 = 160;
/// Tiles of the wall and the focus (0.10.0): at most this wide and high,
/// aspect kept – a quarter of the memory of the reading size.
pub const MEDIUM_SIDE: u32 = 480;
/// Reading size: at most this wide (and high), aspect kept. The reader
/// column is 640 px wide; 960 is sharp up to 150 % scaling.
pub const LARGE_SIDE: u32 = 960;
/// JPEG quality of the copies.
pub const JPEG_QUALITY: u8 = 80;
/// Only articles of the last 30 days get their image looked for and
/// loaded; older ones keep the topic picture (a feed like OpenAI's reaches
/// back years).
pub const MAX_AGE: i64 = 30 * 86_400;
/// Source icons in a line of text (desktop): at most this large.
pub const ICON_SIDE: u32 = 64;
/// Logos on the cards of the phone, three pixels per point: at most this large.
pub const LOGO_SIDE: u32 = 192;
/// Sharp enough for a card; below, Brisa looks for a larger one.
pub const LOGO_GOOD: u32 = 96;
/// Most addresses Brisa tries for the logo of one site.
const LOGO_TRIES: usize = 5;
/// Most pixels Brisa decodes (against decompression bombs).
pub const MAX_PIXELS: u64 = 40_000_000;
/// Longest side Brisa decodes.
pub const MAX_SIDE: u32 = 12_000;
/// Smaller article images are icons or emoji, not pictures.
pub const MIN_SIDE: u32 = 48;
/// After a failed icon, try again after this many seconds (a day: often
/// the site was only out of reach).
pub const ICON_RETRY: i64 = 86_400;
/// After a site that did not answer while others did.
const ICON_AWAY: i64 = 6 * 3600;

/// Work for one [`step`]: how much to do before the interface reloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Batch {
    /// Article pages to look at for `og:image`.
    pub lookups: usize,
    /// Images to load.
    pub downloads: usize,
}

impl Default for Batch {
    fn default() -> Self {
        Self {
            lookups: 12,
            downloads: 24,
        }
    }
}

/// What a [`step`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StepResult {
    pub looked_up: usize,
    pub stored: usize,
    pub failed: usize,
    pub icons: usize,
    /// No network: the rest waits for the next refresh.
    pub offline: bool,
}

impl StepResult {
    /// Did the step do anything (worth another one)?
    pub fn worked(&self) -> bool {
        self.looked_up + self.stored + self.failed + self.icons > 0
    }
}

// ---- Finding ------------------------------------------------------------------

/// The image of a feed entry: Media RSS (`media:content`, then
/// `media:thumbnail`), an enclosure with an image type, else the first real
/// `<img>` in `html` (the entry's content). Relative URLs are resolved
/// against `link` (the article), else `feed_url`. Tracking pixels are left
/// out.
pub fn from_entry(
    entry: &feed_rs::model::Entry,
    html: &str,
    link: Option<&str>,
    feed_url: &str,
) -> Option<String> {
    let base = link.unwrap_or(feed_url);
    // RSS enclosures arrive in `media` as content, too.
    let media = entry.media.iter().flat_map(|m| {
        let contents = m.content.iter().filter_map(|c| {
            let url = c.url.as_ref()?.as_str();
            let typed = c
                .content_type
                .as_ref()
                .map(|t| t.to_string().to_ascii_lowercase());
            let is_image = match typed.as_deref() {
                Some(t) => t.starts_with("image/") && !t.contains("svg"),
                None => looks_like_image_file(url),
            };
            is_image.then(|| (url.to_string(), c.width, c.height))
        });
        let thumbs = m
            .thumbnails
            .iter()
            .map(|t| (t.image.uri.clone(), t.image.width, t.image.height));
        contents.chain(thumbs).collect::<Vec<_>>()
    });
    let from_media = media
        .filter(|(url, w, h)| !is_tracker(url, *w, *h))
        .find_map(|(url, _, _)| resolve(&url, feed_url));
    from_media.or_else(|| first_image(html, base))
}

/// The first real image in feed HTML, as an absolute URL.
pub fn first_image(html: &str, base: &str) -> Option<String> {
    html::images(html)
        .into_iter()
        .filter(|img| !is_tracker(&img.src, img.width, img.height))
        .find_map(|img| resolve(&img.src, base))
}

/// The preview image of an article page (`og:image`, `twitter:image`).
pub fn from_page(page: &[u8], page_url: &str) -> Option<String> {
    let text = String::from_utf8_lossy(page);
    html::preview_image(&text)
        .filter(|url| !is_tracker(url, None, None))
        .and_then(|url| resolve(&url, page_url))
}

/// Is this image a tracking pixel, an emoji or an avatar rather than a
/// picture? Tiny sizes (≤ 2 px: pixel, < [`MIN_SIDE`]: icon), known
/// counting services (VG Wort, Feedburner, WordPress stats), SVG files.
pub fn is_tracker(url: &str, width: Option<u32>, height: Option<u32>) -> bool {
    if width.is_some_and(|w| w < MIN_SIDE) || height.is_some_and(|h| h < MIN_SIDE) {
        return true;
    }
    let lower = url.to_ascii_lowercase();
    const HOSTS: &[&str] = &[
        "vgwort.de",
        "feeds.feedburner.com",
        "feedproxy.google.com",
        "pixel.wp.com",
        "stats.wp.com",
        "doubleclick.net",
        "google-analytics.com",
        "googletagmanager.com",
        "gravatar.com",
        "s.w.org/images/core/emoji",
        "feedsportal.com",
        "scorecardresearch.com",
        "ioam.de",
    ];
    const NAMES: &[&str] = &[
        "/pixel.",
        "/pixel?",
        "spacer.gif",
        "blank.gif",
        "1x1.",
        "/tracking/",
        "/count?",
    ];
    let path = lower.split(['?', '#']).next().unwrap_or("");
    HOSTS.iter().any(|h| lower.contains(h))
        || NAMES.iter().any(|n| lower.contains(n))
        || path.ends_with(".svg")
        || path.ends_with(".svgz")
}

fn looks_like_image_file(url: &str) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    [".jpg", ".jpeg", ".png", ".webp", ".gif"]
        .iter()
        .any(|e| path.ends_with(e))
}

/// Absolute http/https URL, or `None`.
fn resolve(url: &str, base: &str) -> Option<String> {
    let url = url.trim();
    // Protocol-relative (`//cdn.example/x.jpg`): https.
    let absolute = if url.starts_with("//") {
        Some(format!("https:{url}"))
    } else {
        links::absolute(url, base)
    }?;
    links::safe_link(&absolute)
}

// ---- Cache --------------------------------------------------------------------

/// The image folder (`<data folder>/bilder/`). File name = hash of the
/// URL; the content is JPEG (or PNG with transparency), GPUI recognizes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cache {
    dir: PathBuf,
}

impl Cache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The cache inside a data folder.
    pub fn in_data_dir(data_dir: &Path) -> Self {
        Self::new(data_dir.join("bilder"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Thumbnail of `url` for the list.
    pub fn small(&self, url: &str) -> PathBuf {
        self.dir.join(format!("{}-klein", hash(url)))
    }

    /// Tile size of `url` (see [`ensure_medium`] for older images).
    pub fn medium(&self, url: &str) -> PathBuf {
        self.dir.join(format!("{}-mittel", hash(url)))
    }

    /// Reading size of `url`.
    pub fn large(&self, url: &str) -> PathBuf {
        self.dir.join(format!("{}-gross", hash(url)))
    }

    /// Icon of a source.
    pub fn icon(&self, url: &str) -> PathBuf {
        self.dir.join(format!("{}-icon", hash(url)))
    }

    /// The same icon, large ([`LOGO_SIDE`]).
    pub fn logo(&self, url: &str) -> PathBuf {
        self.dir.join(format!("{}-logo", hash(url)))
    }

    fn has_article_image(&self, url: &str) -> bool {
        self.small(url).is_file() && self.large(url).is_file()
    }

    /// Deletes files no article or source needs any more. Returns how many.
    pub fn prune(&self, keep_urls: &[String]) -> usize {
        let keep: HashSet<String> = keep_urls.iter().map(|u| hash(u)).collect();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return 0;
        };
        let mut removed = 0;
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(stem) = name.split('-').next() else {
                continue;
            };
            // Half-written files of a running step are left alone.
            if name.ends_with(".tmp") || keep.contains(stem) {
                continue;
            }
            if std::fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}

/// Hex hash of a URL (first 16 bytes of SHA-256): file names in the cache.
pub fn hash(url: &str) -> String {
    let digest = Sha256::digest(url.as_bytes());
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

// ---- Decoding -----------------------------------------------------------------

/// Decodes an image Brisa accepts: JPEG, PNG, WebP, GIF (first frame);
/// with `icon` also ICO. Never SVG. Checks the size before decoding.
pub fn decode(bytes: &[u8], icon: bool) -> Result<DynamicImage, String> {
    let format =
        image::guess_format(bytes).map_err(|_| crate::t!("image.unknown_format").to_string())?;
    let allowed = matches!(
        format,
        ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Gif
    ) || (icon && format == ImageFormat::Ico);
    if !allowed {
        return Err(crate::t!(
            "image.format_not_allowed",
            format = format!("{format:?}")
        ));
    }
    let (width, height) = ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .map_err(|e| crate::t!("image.unreadable", error = e))?;
    if width > MAX_SIDE || height > MAX_SIDE || width as u64 * height as u64 > MAX_PIXELS {
        return Err(crate::t!("image.too_large", width = width, height = height));
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_PIXELS * 4 + 64 * 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| crate::t!("image.unreadable", error = e))
}

/// Shrinks to the two copies and writes them (small first, large last: a
/// large file means both are there).
pub fn store_article_image(cache: &Cache, url: &str, image: &DynamicImage) -> Result<(), String> {
    if image.width() < MIN_SIDE || image.height() < MIN_SIDE {
        return Err(crate::t!(
            "image.too_small",
            width = image.width(),
            height = image.height()
        ));
    }
    let small = image.resize_to_fill(
        SMALL_SIDE,
        SMALL_SIDE,
        image::imageops::FilterType::Triangle,
    );
    let large = if image.width() > LARGE_SIDE || image.height() > LARGE_SIDE {
        image.resize(
            LARGE_SIDE,
            LARGE_SIDE,
            image::imageops::FilterType::CatmullRom,
        )
    } else {
        image.clone()
    };
    write_image(&cache.small(url), &small)?;
    write_image(&cache.medium(url), &shrink(&large, MEDIUM_SIDE))?;
    write_image(&cache.large(url), &large)
}

/// At most `side` wide and high, aspect kept.
fn shrink(image: &DynamicImage, side: u32) -> DynamicImage {
    if image.width() > side || image.height() > side {
        image.resize(side, side, image::imageops::FilterType::Triangle)
    } else {
        image.clone()
    }
}

/// Makes the tile size of an image stored before 0.10.0 from its reading
/// size. `Ok(true)`: made now; `Ok(false)`: there already or no image.
pub fn ensure_medium(cache: &Cache, url: &str) -> Result<bool, String> {
    let (medium, large) = (cache.medium(url), cache.large(url));
    if medium.is_file() || !large.is_file() {
        return Ok(false);
    }
    let bytes = std::fs::read(&large).map_err(|e| crate::t!("image.unreadable", error = e))?;
    let image = decode(&bytes, false)?;
    write_image(&medium, &shrink(&image, MEDIUM_SIDE))?;
    Ok(true)
}

/// Writes the two sizes of a source icon (the large one last: it means both
/// are there). PNG: JPEG blurs the edges of a logo.
pub fn store_icon(cache: &Cache, url: &str, image: &DynamicImage) -> Result<(), String> {
    let logo = on_ground(shrink(image, LOGO_SIDE));
    write_png(&cache.icon(url), &shrink(&logo, ICON_SIDE))?;
    write_png(&cache.logo(url), &logo)
}

/// A logo as it can stand on white: a white one with nothing behind it gets
/// a dark ground, one without any transparency loses its alpha channel (so
/// the app knows that it fills its square).
fn on_ground(image: DynamicImage) -> DynamicImage {
    if !image.color().has_alpha() {
        return image;
    }
    let mut pixels = image.to_rgba8();
    if pixels.pixels().all(|p| p[3] == 255) {
        return DynamicImage::ImageRgb8(image.to_rgb8());
    }
    let mut seen = pixels.pixels().filter(|p| p[3] > 128).peekable();
    let white = seen.peek().is_some() && seen.all(|p| p.0[..3].iter().all(|c| *c > 215));
    if !white {
        return image;
    }
    const GROUND: [u8; 3] = [0x1c, 0x24, 0x2c];
    for p in pixels.pixels_mut() {
        let alpha = u32::from(p[3]);
        for (c, ground) in GROUND.iter().enumerate() {
            p[c] = ((u32::from(p[c]) * alpha + u32::from(*ground) * (255 - alpha)) / 255) as u8;
        }
        p[3] = 255;
    }
    DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(pixels).to_rgb8())
}

/// JPEG ([`JPEG_QUALITY`]) for opaque images, PNG with transparency. Written to
/// a temporary file first, so the interface never sees half a file.
fn write_image(path: &Path, image: &DynamicImage) -> Result<(), String> {
    if image.color().has_alpha() {
        return write_png(path, image);
    }
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY)
        .encode_image(&image.to_rgb8())
        .map_err(|e| crate::t!("image.not_saved", error = e))?;
    write_file(path, &bytes)
}

fn write_png(path: &Path, image: &DynamicImage) -> Result<(), String> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .map_err(|e| crate::t!("image.not_saved", error = e))?;
    write_file(path, &bytes)
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| crate::t!("image.not_saved", error = e);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| fail(&e))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        fail(&e)
    })
}

// ---- One step in the background ---------------------------------------------

/// Does one round of image work in `db`: source icons, then article pages
/// (newest first, at most [`MAX_AGE`] old), then image downloads. The interface calls it again
/// while it [`StepResult::worked`], and reloads in between, so images
/// appear bit by bit. One site that does not answer holds up nothing else;
/// only when none does, there is no network ([`StepResult::offline`]).
pub fn step(
    db: &Db,
    cache: &Cache,
    fetch: &FetchFn,
    batch: Batch,
    now: i64,
) -> Result<StepResult, String> {
    let fail = |e: rusqlite::Error| format!("Datenbank: {e}");
    let mut result = StepResult::default();
    // Did anyone answer, whatever it was?
    let reached = AtomicBool::new(false);
    let fetch = &|url: &str, kind: Kind| {
        let answer = fetch(url, kind);
        if !matches!(&answer, Err(e) if crate::fetch::is_offline(e)) {
            reached.store(true, Ordering::Relaxed);
        }
        answer
    };
    let mut away = 0;
    let mut icons_away = Vec::new();

    // 1. Icons of the sources (few, once).
    let jobs = db.icon_jobs(now, ICON_RETRY).map_err(fail)?;
    // Sources of one site share its icon: asked for once.
    let mut sites: Vec<&[String]> = jobs.iter().map(|job| job.sites.as_slice()).collect();
    sites.sort_unstable();
    sites.dedup();
    let icons = crate::parallel(&sites, |sites| find_icon(cache, fetch, sites));
    for job in &jobs {
        let at = sites
            .binary_search(&job.sites.as_slice())
            .expect("every job's sites are in the list");
        match &icons[at] {
            Err(e) if crate::fetch::is_offline(e) => {
                away += 1;
                icons_away.push(job.source_id);
            }
            Ok(url) => {
                db.set_icon(job.source_id, Some(url), ImageState::Ok, now)
                    .map_err(fail)?;
                result.icons += 1;
            }
            Err(_) => {
                db.set_icon(job.source_id, None, ImageState::None, now)
                    .map_err(fail)?;
                result.icons += 1;
            }
        }
    }

    // 2. Article pages: their preview image.
    let since = now - MAX_AGE;
    let lookups = db.image_lookups(since, batch.lookups).map_err(fail)?;
    let found = crate::parallel(&lookups, |job| -> Result<Option<String>, String> {
        let Some(link) = job.link.as_deref().and_then(links::safe_link) else {
            return Ok(None);
        };
        let page = fetch(&link, Kind::Page)?;
        Ok(from_page(&page.body, &link))
    });
    for (job, found) in lookups.iter().zip(found) {
        let url = match found {
            Err(e) if crate::fetch::is_offline(&e) => {
                away += 1;
                continue;
            }
            Ok(url) => url,
            // A page that does not load has no preview image for Brisa.
            Err(_) => None,
        };
        db.set_image_found(job.id, url.as_deref()).map_err(fail)?;
        result.looked_up += 1;
    }

    // 3. Images: load, shrink, store.
    let urls = db.image_downloads(since, batch.downloads).map_err(fail)?;
    let loaded = crate::parallel(&urls, |url| {
        if cache.has_article_image(url) {
            return Ok(());
        }
        let image = fetch(url, Kind::Image)?;
        let decoded = decode(&image.body, false)?;
        store_article_image(cache, url, &decoded)
    });
    for (url, outcome) in urls.iter().zip(loaded) {
        let state = match outcome {
            Err(e) if crate::fetch::is_offline(&e) => {
                away += 1;
                continue;
            }
            Ok(()) => {
                result.stored += 1;
                ImageState::Ok
            }
            Err(_) => {
                result.failed += 1;
                ImageState::Failed
            }
        };
        db.set_image_state(url, state).map_err(fail)?;
    }
    let reached = reached.load(Ordering::Relaxed);
    result.offline = away > 0 && !reached;
    if reached {
        for id in icons_away {
            db.set_icon(id, None, ImageState::None, now - ICON_RETRY + ICON_AWAY)
                .map_err(fail)?;
        }
    }
    Ok(result)
}

/// Services that only deliver the feeds of others: their icon is not the
/// logo of the source.
const FEED_SERVICES: [&str; 5] = [
    "feedburner.com",
    "feedproxy.google.com",
    "feedblitz.com",
    "feedpress.me",
    "rss.app",
];

/// Where the logo of a source may be (origins, best first): the site most of
/// its newest articles are on (`links`, one per line), then the feed's own.
/// Articles all over the web (a link collection) say nothing about it.
pub fn icon_sites(feed: &str, links: &str) -> Vec<String> {
    // The site itself, not the server of its feeds (`feed.zeitung.example`).
    let without_feed = |origin: String| {
        let (scheme, host) = origin.split_once("://")?;
        let rest = ["feed.", "feeds.", "rss."]
            .iter()
            .find_map(|p| host.strip_prefix(p))
            .filter(|rest| rest.contains('.'))?;
        Some(format!("{scheme}://{rest}"))
    };
    let origin = |address: &str| {
        let url = url::Url::parse(address.trim()).ok()?;
        let host = url.host_str()?;
        let service = FEED_SERVICES.iter().any(|s| {
            host.strip_suffix(s)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
        });
        let web = matches!(url.scheme(), "http" | "https");
        (web && !service).then(|| url.origin().ascii_serialization())
    };
    let articles: Vec<String> = links.lines().filter_map(origin).collect();
    let count = |site: &String| articles.iter().filter(|a| *a == site).count();
    let most = articles
        .iter()
        .find(|site| count(site) * 2 > articles.len())
        .cloned();
    let mut sites = Vec::new();
    for site in most.into_iter().chain(origin(feed)) {
        for site in without_feed(site.clone()).into_iter().chain([site]) {
            if !sites.contains(&site) {
                sites.push(site);
            }
        }
    }
    sites
}

/// An icon as it was loaded: its shorter side, address and picture.
type Found = (u32, String, DynamicImage);

/// Loads the icon at `url`. A picture of a single color is none (tkp.at has
/// a white square under the usual address).
fn load_icon(fetch: &FetchFn, url: String) -> Result<Found, String> {
    let image = decode(&fetch(&url, Kind::Icon)?.body, true)?;
    let small = image.thumbnail_exact(16, 16).to_rgba8();
    let first = *small.get_pixel(0, 0);
    let blank = small
        .pixels()
        .all(|p| (0..4).all(|c| p[c].abs_diff(first[c]) < 8));
    if blank {
        return Err(crate::t!("image.no_icon").into());
    }
    Ok((image.width().min(image.height()), url, image))
}

/// Finds and stores the icon of a source: the one Brisa knows for a site that
/// offers only a tiny one ([`crate::directory::logo`]), else a sharp one from
/// the first of its `sites` that has one, else the largest of all.
fn find_icon(cache: &Cache, fetch: &FetchFn, sites: &[String]) -> Result<String, String> {
    let mut best: Option<Found> = None;
    let mut last = String::from(crate::t!("image.no_web_address"));
    let known = sites.iter().find_map(|site| {
        let host = site.split_once("://")?.1;
        crate::directory::logo(host.split(':').next()?)
    });
    let known = known.map(|url| load_icon(fetch, url.to_string()));
    let looked = sites.iter().map(|site| site_icon(fetch, site));
    for found in known.into_iter().chain(looked) {
        match found {
            Ok(found) => {
                if best.as_ref().is_none_or(|(side, ..)| found.0 > *side) {
                    best = Some(found);
                }
                if best.as_ref().is_some_and(|(side, ..)| *side >= LOGO_GOOD) {
                    break;
                }
            }
            Err(e) => last = e,
        }
    }
    let (_, url, image) = best.ok_or(last)?;
    store_icon(cache, &url, &image)?;
    Ok(url)
}

/// The icon of the site at `origin`: those its home page names, then the
/// usual addresses. The first sharp one, else the largest.
fn site_icon(fetch: &FetchFn, origin: &str) -> Result<Found, String> {
    let home = format!("{origin}/");
    let mut candidates: Vec<String> = match fetch(&home, Kind::Page) {
        Ok(page) => {
            let base = page.final_url.as_deref().unwrap_or(&home);
            html::page_icons(&String::from_utf8_lossy(&page.body))
                .into_iter()
                .filter_map(|href| resolve(&href, base))
                .take(LOGO_TRIES - 2)
                .collect()
        }
        Err(e) if crate::fetch::is_offline(&e) => return Err(e),
        Err(_) => Vec::new(),
    };
    for usual in ["apple-touch-icon.png", "favicon.ico"] {
        candidates.push(format!("{home}{usual}"));
    }
    let mut tried = HashSet::new();
    candidates.retain(|url| tried.insert(url.clone()));
    let mut best: Option<Found> = None;
    let mut last = String::from(crate::t!("image.no_icon"));
    for url in candidates {
        match load_icon(fetch, url) {
            Ok(found) => {
                let side = found.0;
                if best.as_ref().is_none_or(|(s, ..)| side > *s) {
                    best = Some(found);
                }
                if side >= LOGO_GOOD {
                    break;
                }
            }
            Err(e) => {
                last = e;
                // It does not answer: no use in asking for more.
                if crate::fetch::is_offline(&last) {
                    break;
                }
            }
        }
    }
    best.ok_or(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::Fetched;

    fn testdaten(name: &str) -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../testdaten")
            .join(name);
        std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    #[test]
    fn zaehlpixel_und_icons_erkennen() {
        assert!(is_tracker("https://a.example/p.gif", Some(1), Some(1)));
        assert!(is_tracker("https://a.example/emoji.png", Some(16), None));
        assert!(is_tracker(
            "https://ssl-vg03.met.vgwort.de/na/abc",
            None,
            None
        ));
        assert!(is_tracker(
            "https://feeds.feedburner.com/~r/TheHackersNews/~4/x",
            None,
            None
        ));
        assert!(is_tracker("https://a.example/logo.svg?v=2", None, None));
        assert!(!is_tracker(
            "https://a.example/bild.jpg",
            Some(1200),
            Some(675)
        ));
        assert!(!is_tracker("https://a.example/bild.webp", None, None));
    }

    #[test]
    fn erstes_echtes_bild_relativ_aufgeloest() {
        let html = r#"<p><img src="https://ssl-vg03.met.vgwort.de/na/x" width="1" height="1">
            <img src="/bilder/a.jpg" alt="A"> <img src="https://b.example/b.jpg"></p>"#;
        assert_eq!(
            first_image(html, "https://news.example/artikel/1").as_deref(),
            Some("https://news.example/bilder/a.jpg")
        );
        assert_eq!(
            first_image(r#"<img src="//cdn.example/x.png">"#, "https://a.example/").as_deref(),
            Some("https://cdn.example/x.png")
        );
        assert_eq!(
            first_image(r#"<img src="javascript:x">"#, "https://a.example/"),
            None
        );
        assert_eq!(first_image("<p>kein Bild</p>", "https://a.example/"), None);
    }

    #[test]
    fn vorschaubild_der_artikelseite() {
        let page = testdaten("artikel.html");
        assert_eq!(
            from_page(&page, "https://news.example/artikel/9").as_deref(),
            Some("https://news.example/bilder/vorschau.jpg")
        );
        assert_eq!(
            from_page(b"<html><head></head>", "https://a.example/"),
            None
        );
    }

    #[test]
    fn nur_erlaubte_formate() {
        for name in ["bild.jpg", "bild.png", "bild.webp", "bild.gif"] {
            let img = decode(&testdaten(name), false).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((img.width(), img.height()), (96, 64), "{name}");
        }
        let svg = testdaten("bild.svg");
        assert!(decode(&svg, false).is_err());
        assert!(decode(&svg, true).is_err());
        assert!(decode(b"<html>kein Bild</html>", false).is_err());
        let ico = testdaten("icon.ico");
        assert!(decode(&ico, false).is_err(), "ICO nur für Icons");
        assert!(decode(&ico, true).is_ok());
    }

    #[test]
    fn zu_viele_pixel_werden_nicht_dekodiert() {
        // PNG-Kopf mit 20000×20000 Pixeln: abgelehnt, bevor dekodiert wird.
        let bomb = testdaten("bombe.png");
        let err = decode(&bomb, false).unwrap_err();
        assert!(err.contains("zu gross"), "{err}");
    }

    #[test]
    fn klein_und_gross_im_cache() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::in_data_dir(dir.path());
        let url = "https://a.example/bild.jpg";
        let img = decode(&testdaten("bild.png"), false).unwrap();
        store_article_image(&cache, url, &img).unwrap();
        let open = |p: PathBuf| {
            ImageReader::open(p)
                .unwrap()
                .with_guessed_format()
                .unwrap()
                .decode()
                .unwrap()
        };
        let small = open(cache.small(url));
        assert_eq!((small.width(), small.height()), (SMALL_SIDE, SMALL_SIDE));
        let large = open(cache.large(url));
        assert_eq!((large.width(), large.height()), (96, 64));
        assert!(cache.medium(url).is_file(), "Kachelgrösse");
        // Ein Bild von vor 0.10.0 bekommt die Kachelgrösse nachträglich.
        let big = DynamicImage::new_rgb8(1200, 600);
        store_article_image(&cache, "https://a.example/gross.jpg", &big).unwrap();
        std::fs::remove_file(cache.medium("https://a.example/gross.jpg")).unwrap();
        assert_eq!(
            ensure_medium(&cache, "https://a.example/gross.jpg"),
            Ok(true)
        );
        let medium = open(cache.medium("https://a.example/gross.jpg"));
        assert_eq!((medium.width(), medium.height()), (MEDIUM_SIDE, 240));
        assert_eq!(
            ensure_medium(&cache, "https://a.example/gross.jpg"),
            Ok(false)
        );
        assert_eq!(
            ensure_medium(&cache, "https://a.example/fehlt.jpg"),
            Ok(false)
        );
        assert!(cache.has_article_image(url));
        assert_eq!(cache.small(url), cache.small(url));
        assert_ne!(
            cache.small(url),
            cache.small("https://a.example/anders.jpg")
        );
        // Ein winziges Bild ist kein Artikelbild.
        let tiny = DynamicImage::new_rgb8(20, 20);
        assert!(store_article_image(&cache, "https://a.example/t.png", &tiny).is_err());
        // Aufräumen behält, was noch gebraucht wird.
        store_icon(&cache, "https://a.example/favicon.ico", &tiny).unwrap();
        assert_eq!(
            cache.prune(&[url.to_string()]),
            5,
            "Icon in zwei Grössen und das grosse Bild"
        );
        assert!(cache.small(url).is_file());
        assert!(!cache.icon("https://a.example/favicon.ico").is_file());
        assert!(!cache.logo("https://a.example/favicon.ico").is_file());
    }

    #[test]
    fn wo_das_logo_wohnt() {
        let sites = |feed: &str, links: &[&str]| icon_sites(feed, &links.join("\n"));
        // Der Feed liegt bei einem Dienst: nur die Seite der Artikel zählt.
        assert_eq!(
            sites(
                "https://feeds.feedburner.com/x",
                &["https://zeitung.example/a?b=1"]
            ),
            ["https://zeitung.example"]
        );
        // Eine Linksammlung: ihr eigenes Logo, nicht das eines Artikels.
        assert_eq!(
            sites(
                "https://sammlung.example/rss",
                &[
                    "https://a.example/1",
                    "https://b.example/2",
                    "https://c.example/3"
                ]
            ),
            ["https://sammlung.example"]
        );
        assert_eq!(
            sites(
                "https://rss.zeitung.example/f",
                &[
                    "https://zeitung.example/1",
                    "https://werbung.example/2",
                    "https://zeitung.example/3"
                ]
            ),
            ["https://zeitung.example", "https://rss.zeitung.example"]
        );
        // Auch die Artikel liegen auf dem Server der Feeds.
        assert_eq!(
            sites(
                "https://feed.zeitung.example/f",
                &["https://feed.zeitung.example/1"]
            ),
            ["https://zeitung.example", "https://feed.zeitung.example"]
        );
        assert_eq!(
            sites("https://zeitung.example/f", &["https://zeitung.example/1"]),
            ["https://zeitung.example"]
        );
        assert!(sites("https://notfeedburner.com/f", &[]).len() == 1);
        assert!(sites("keine adresse", &[]).is_empty());
    }

    #[test]
    fn das_schaerfste_logo_gewinnt() {
        let picture = |side: u32, ink: u8| {
            let mut bytes = Vec::new();
            DynamicImage::ImageLuma8(image::GrayImage::from_fn(side, side, |x, _| {
                image::Luma([if x < side / 2 { ink } else { 255 }])
            }))
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
            Ok(Fetched {
                // Viele Server kennen den Typ nicht.
                content_type: Some("text/plain".into()),
                body: bytes,
                ..Default::default()
            })
        };
        let png = |side: u32| picture(side, 0);
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::in_data_dir(dir.path());
        let find = |fetch: &FetchFn, sites: &[&str]| {
            let sites: Vec<String> = sites.iter().map(|s| s.to_string()).collect();
            find_icon(&cache, fetch, &sites)
        };
        // Die Startseite ist gesperrt, das kleine Favicon da, das grosse
        // unter der üblichen Adresse.
        let locked = |url: &str, _: Kind| match url {
            "https://a.example/favicon.ico" => png(16),
            "https://a.example/apple-touch-icon.png" => png(300),
            _ => Err("HTTP 403".into()),
        };
        let url = find(&locked, &["https://a.example"]).unwrap();
        assert_eq!(url, "https://a.example/apple-touch-icon.png");
        let side = |path: PathBuf| decode(&std::fs::read(path).unwrap(), true).unwrap().width();
        assert_eq!((side(cache.logo(&url)), side(cache.icon(&url))), (192, 64));
        // Nur ein kleines: besser als keines; die zweite Seite hat ein
        // grösseres.
        let small = |url: &str, _: Kind| match url {
            "https://a.example/favicon.ico" => png(16),
            "https://b.example/favicon.ico" => png(48),
            _ => Err("HTTP 404".into()),
        };
        assert_eq!(
            find(&small, &["https://a.example"]).unwrap(),
            "https://a.example/favicon.ico"
        );
        assert_eq!(
            find(&small, &["https://a.example", "https://b.example"]).unwrap(),
            "https://b.example/favicon.ico"
        );
        // Ein leeres weisses Bild ist kein Logo.
        let empty = |url: &str, _: Kind| match url {
            "https://a.example/apple-touch-icon.png" => picture(180, 255),
            "https://a.example/favicon.ico" => png(32),
            _ => Err("HTTP 404".into()),
        };
        assert_eq!(
            find(&empty, &["https://a.example"]).unwrap(),
            "https://a.example/favicon.ico"
        );
        assert!(find(&small, &["https://c.example"]).is_err());
        assert!(find(&small, &[]).is_err());
    }

    #[test]
    fn weisses_logo_bekommt_einen_grund() {
        use image::{Rgba, RgbaImage};
        let logo = |ink: [u8; 3]| {
            on_ground(DynamicImage::ImageRgba8(RgbaImage::from_fn(
                8,
                8,
                |x, _| Rgba([ink[0], ink[1], ink[2], if x < 4 { 255 } else { 0 }]),
            )))
        };
        let white = logo([255; 3]);
        assert!(!white.color().has_alpha());
        assert_eq!(white.to_rgb8().get_pixel(0, 0).0, [255; 3]);
        assert_eq!(white.to_rgb8().get_pixel(7, 0).0, [0x1c, 0x24, 0x2c]);
        assert!(logo([200, 0, 0]).color().has_alpha(), "bleibt, wie es ist");
        let full = DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, Rgba([9, 9, 9, 255])));
        assert!(!on_ground(full).color().has_alpha());
    }

    /// Fake network: pages and images from `testdaten/`.
    fn fake(url: &str, kind: Kind) -> Result<Fetched, String> {
        let file = |name: &str, ct: &str| {
            Ok(Fetched {
                content_type: Some(ct.into()),
                body: testdaten(name),
                not_modified: false,
                ..Default::default()
            })
        };
        match (kind, url) {
            (Kind::Page, "https://news.example/artikel/9") => file("artikel.html", "text/html"),
            (Kind::Page, "https://news.example/") => file("artikel.html", "text/html"),
            (Kind::Image, "https://news.example/bilder/vorschau.jpg") => {
                file("bild.jpg", "image/jpeg")
            }
            (Kind::Icon, "https://news.example/apple-touch-icon.png") => {
                file("bild.png", "image/png")
            }
            (Kind::Image, "https://feed.example/bild.webp") => file("bild.webp", "image/webp"),
            (Kind::Image, "https://feed.example/gross.png") => file("bombe.png", "image/png"),
            (Kind::Image, "https://feed.example/vektor.png") => file("bild.svg", "image/png"),
            (Kind::Page, "https://offline.example/1") => Err("Keine Verbindung".into()),
            _ => Err("HTTP 404".into()),
        }
    }

    #[test]
    fn ein_schritt_sucht_laedt_und_merkt() {
        use crate::db::{Filter, NewArticle, SeedCategory};
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::in_data_dir(dir.path());
        let mut db = Db::open_in_memory().unwrap();
        db.seed(&[SeedCategory {
            name: "Security",
            sources: &[("News", "https://news.example/feed")],
        }])
        .unwrap();
        let now = 1_800_000_000;
        let article = |guid: &str, link: Option<&str>, image: Option<&str>, age: i64| NewArticle {
            guid: guid.into(),
            link: link.map(str::to_string),
            title: format!("Artikel {guid}"),
            content: String::new(),
            published: Some(now - age),
            image: image.map(str::to_string),
            revised: false,
        };
        db.insert_articles(
            1,
            &[
                article("seite", Some("https://news.example/artikel/9"), None, 1),
                article("feed", None, Some("https://feed.example/bild.webp"), 2),
                article("bombe", None, Some("https://feed.example/gross.png"), 3),
                article("svg", None, Some("https://feed.example/vektor.png"), 4),
                article("ohne", Some("https://news.example/kein-og"), None, 5),
            ],
            now,
        )
        .unwrap();
        let first = step(&db, &cache, &fake, Batch::default(), now).unwrap();
        assert_eq!(first.icons, 1);
        assert_eq!(first.looked_up, 2);
        assert!(!first.offline);
        // og:image gefunden, aber erst im nächsten Schritt geladen? Nein:
        // Seiten kommen vor den Downloads, also gleich mit.
        assert_eq!(first.stored, 2, "{first:?}");
        assert_eq!(first.failed, 2, "{first:?}");
        let rows = db.articles(Filter::All, 10).unwrap();
        let state = |guid: &str| {
            let title = format!("Artikel {guid}");
            rows.iter().find(|r| r.title == title).unwrap().image_state
        };
        assert_eq!(state("seite"), ImageState::Ok);
        assert_eq!(state("feed"), ImageState::Ok);
        assert_eq!(state("bombe"), ImageState::Failed);
        assert_eq!(state("svg"), ImageState::Failed);
        assert_eq!(state("ohne"), ImageState::None);
        let seite = rows.iter().find(|r| r.title == "Artikel seite").unwrap();
        let url = seite.image_url.as_deref().unwrap();
        assert!(cache.small(url).is_file() && cache.large(url).is_file());
        // Icon der Quelle: apple-touch-icon von der Startseite.
        let source = &db.sources().unwrap()[0];
        assert_eq!(source.icon_state, ImageState::Ok);
        let icon = source.icon_url.as_deref().unwrap();
        assert_eq!(icon, "https://news.example/apple-touch-icon.png");
        assert!(cache.icon(icon).is_file());
        // Nichts mehr zu tun.
        let second = step(&db, &cache, &fake, Batch::default(), now).unwrap();
        assert!(!second.worked(), "{second:?}");
    }

    #[test]
    fn ohne_netz_bleibt_alles_offen() {
        use crate::db::{Filter, NewArticle, SeedCategory};
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::in_data_dir(dir.path());
        let mut db = Db::open_in_memory().unwrap();
        db.seed(&[SeedCategory {
            name: "KI",
            sources: &[("Weg", "https://offline.example/feed")],
        }])
        .unwrap();
        db.set_icon(1, None, ImageState::None, 0).unwrap();
        db.insert_articles(
            1,
            &[NewArticle {
                guid: "1".into(),
                link: Some("https://offline.example/1".into()),
                title: "x".into(),
                content: String::new(),
                published: Some(10),
                image: None,
                revised: false,
            }],
            10,
        )
        .unwrap();
        let result = step(&db, &cache, &fake, Batch::default(), 10).unwrap();
        assert!(result.offline);
        let row = &db.articles(Filter::All, 1).unwrap()[0];
        assert_eq!(row.image_state, ImageState::Pending, "später nochmals");
    }

    #[test]
    fn eine_stumme_seite_haelt_die_anderen_nicht_auf() {
        use crate::db::{Filter, NewArticle, SeedCategory};
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::in_data_dir(dir.path());
        let mut db = Db::open_in_memory().unwrap();
        db.seed(&[SeedCategory {
            name: "Security",
            sources: &[
                ("Stumm", "https://stumm.example/feed"),
                ("News", "https://news.example/feed"),
            ],
        }])
        .unwrap();
        let now = 1_800_000_000;
        let article = |guid: &str, image: &str| NewArticle {
            guid: guid.into(),
            link: None,
            title: guid.into(),
            content: String::new(),
            published: Some(now),
            image: Some(image.into()),
            revised: false,
        };
        db.insert_articles(1, &[article("a", "https://stumm.example/a.jpg")], now)
            .unwrap();
        db.insert_articles(2, &[article("b", "https://feed.example/bild.webp")], now)
            .unwrap();
        let fetch = |url: &str, kind: Kind| {
            if url.contains("stumm.example") {
                return Err("Keine Verbindung".into());
            }
            fake(url, kind)
        };
        let result = step(&db, &cache, &fetch, Batch::default(), now).unwrap();
        assert_eq!((result.icons, result.stored), (1, 1), "{result:?}");
        assert!(!result.offline);
        let rows = db.articles(Filter::All, 10).unwrap();
        let state = |title: &str| rows.iter().find(|r| r.title == title).unwrap().image_state;
        assert_eq!(state("a"), ImageState::Pending, "später nochmals");
        assert_eq!(state("b"), ImageState::Ok);
        // Die stumme Seite wird erst in ein paar Stunden wieder gefragt.
        assert!(db.icon_jobs(now + 60, ICON_RETRY).unwrap().is_empty());
        let later = db.icon_jobs(now + ICON_AWAY + 60, ICON_RETRY).unwrap();
        assert_eq!(later.len(), 1);
        // Sonst nichts zu tun: kein Netz, wie es aussieht.
        let again = step(&db, &cache, &fetch, Batch::default(), now).unwrap();
        assert!(again.offline && !again.worked(), "{again:?}");
    }
}
