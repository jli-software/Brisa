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
/// Source icons: at most this large.
pub const ICON_SIDE: u32 = 64;
/// Most pixels Brisa decodes (against decompression bombs).
pub const MAX_PIXELS: u64 = 40_000_000;
/// Longest side Brisa decodes.
pub const MAX_SIDE: u32 = 12_000;
/// Smaller article images are icons or emoji, not pictures.
pub const MIN_SIDE: u32 = 48;
/// After a failed icon, try again after this many seconds (a week).
pub const ICON_RETRY: i64 = 7 * 86_400;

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

/// Shrinks a source icon and writes it.
pub fn store_icon(cache: &Cache, url: &str, image: &DynamicImage) -> Result<(), String> {
    let icon = if image.width() > ICON_SIDE || image.height() > ICON_SIDE {
        image.resize(ICON_SIDE, ICON_SIDE, image::imageops::FilterType::Triangle)
    } else {
        image.clone()
    };
    write_image(&cache.icon(url), &icon)
}

/// JPEG ([`JPEG_QUALITY`]) for opaque images, PNG with transparency. Written to
/// a temporary file first, so the interface never sees half a file.
fn write_image(path: &Path, image: &DynamicImage) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| crate::t!("image.not_saved", error = e);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| fail(&e))?;
    }
    let mut bytes = Vec::new();
    if image.color().has_alpha() {
        image
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .map_err(|e| fail(&e))?;
    } else {
        let rgb = image.to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY)
            .encode_image(&rgb)
            .map_err(|e| fail(&e))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, &bytes).map_err(|e| fail(&e))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        fail(&e)
    })
}

// ---- One step in the background ---------------------------------------------

/// Does one round of image work in `db`: source icons, then article pages
/// (newest first, at most [`MAX_AGE`] old), then image downloads. The interface calls it again
/// while it [`StepResult::worked`], and reloads in between, so images
/// appear bit by bit.
pub fn step(
    db: &Db,
    cache: &Cache,
    fetch: &FetchFn,
    batch: Batch,
    now: i64,
) -> Result<StepResult, String> {
    let fail = |e: rusqlite::Error| format!("Datenbank: {e}");
    let mut result = StepResult::default();

    // 1. Icons of the sources (few, once).
    let jobs = db.icon_jobs(now, ICON_RETRY).map_err(fail)?;
    let icons = crate::parallel(&jobs, |job| load_icon(cache, fetch, &job.site));
    for (job, icon) in jobs.iter().zip(icons) {
        match icon {
            Err(e) if crate::fetch::is_offline(&e) => result.offline = true,
            Ok(url) => {
                db.set_icon(job.source_id, Some(&url), ImageState::Ok, now)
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
    if result.offline {
        return Ok(result);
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
                result.offline = true;
                continue;
            }
            Ok(url) => url,
            // A page that does not load has no preview image for Brisa.
            Err(_) => None,
        };
        db.set_image_found(job.id, url.as_deref()).map_err(fail)?;
        result.looked_up += 1;
    }
    if result.offline {
        return Ok(result);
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
                result.offline = true;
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
    Ok(result)
}

/// Finds and stores the icon of the site at `site`: the icons its home
/// page names (`apple-touch-icon` first), else `/favicon.ico`.
fn load_icon(cache: &Cache, fetch: &FetchFn, site: &str) -> Result<String, String> {
    let origin = url::Url::parse(site)
        .ok()
        .map(|u| u.origin().ascii_serialization())
        .filter(|o| o.starts_with("http"))
        .ok_or_else(|| crate::t!("image.no_web_address").to_string())?;
    let home = format!("{origin}/");
    let mut candidates: Vec<String> = match fetch(&home, Kind::Page) {
        Ok(page) => html::page_icons(&String::from_utf8_lossy(&page.body))
            .into_iter()
            .filter_map(|href| resolve(&href, &home))
            .collect(),
        Err(e) if crate::fetch::is_offline(&e) => return Err(e),
        Err(_) => Vec::new(),
    };
    candidates.push(format!("{origin}/favicon.ico"));
    candidates.dedup();
    let mut last = String::from(crate::t!("image.no_icon"));
    for url in candidates.into_iter().take(3) {
        if cache.icon(&url).is_file() {
            return Ok(url);
        }
        let outcome = fetch(&url, Kind::Image)
            .or_else(|e| {
                // Many servers send favicons as `image/x-icon` – fine – or
                // with no or a wrong type: accept those only for `.ico`.
                if url.ends_with(".ico") && crate::fetch::is_not_raster(&e) {
                    Ok(crate::fetch::Fetched::default())
                } else {
                    Err(e)
                }
            })
            .and_then(|f| decode(&f.body, true))
            .and_then(|img| store_icon(cache, &url, &img));
        match outcome {
            Ok(()) => return Ok(url),
            Err(e) if crate::fetch::is_offline(&e) => return Err(e),
            Err(e) => last = e,
        }
    }
    Err(last)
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
            4,
            "Icon und das grosse Bild"
        );
        assert!(cache.small(url).is_file());
        assert!(!cache.icon("https://a.example/favicon.ico").is_file());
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
            (Kind::Image, "https://news.example/apple-touch-icon.png") => {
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
}
