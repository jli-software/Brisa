//! Brisa's symbols: Phosphor (MIT, phosphoricons.com; licence in
//! `assets/icons/ph/LICENSE`, `THIRD_PARTY.md`) instead of Lucide, in the
//! whole app (stage 18): regular normally, fill for what is chosen.
//!
//! gpui-kit names its icons by path (`icons/chevron-down.svg`), so its own
//! components (menus, check boxes, the search field, the window buttons)
//! get Phosphor too: [`BrisaAssets`] answers those paths with the matching
//! Phosphor symbol ([`LUCIDE`]). Brisa's own code names them as [`Ph`].
//! Only the symbols used are embedded (about 60 KB).

use std::borrow::Cow;

use gpui_kit::component::Icon;
use gpui_kit::{AssetSource, SharedString};

macro_rules! phosphor {
    ($($variant:ident => $file:literal,)*) => {
        /// A Phosphor symbol (regular; [`Ph::fill`] for the filled form).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Ph {
            $($variant,)*
        }

        impl Ph {
            pub const ALL: &[Ph] = &[$(Ph::$variant,)*];

            /// Its file name without `.svg`.
            pub fn file(self) -> &'static str {
                match self {
                    $(Ph::$variant => $file,)*
                }
            }

            fn regular(self) -> &'static [u8] {
                match self {
                    $(Ph::$variant => include_bytes!(concat!(
                        env!("CARGO_MANIFEST_DIR"),
                        "/assets/icons/ph/regular/",
                        $file,
                        ".svg"
                    )),)*
                }
            }
        }
    };
}

phosphor! {
    ArrowClockwise => "arrow-clockwise",
    ArrowDown => "arrow-down",
    ArrowLeft => "arrow-left",
    ArrowRight => "arrow-right",
    ArrowSquareOut => "arrow-square-out",
    ArrowUUpLeft => "arrow-u-up-left",
    ArrowUUpRight => "arrow-u-up-right",
    ArrowUp => "arrow-up",
    ArrowsClockwise => "arrows-clockwise",
    ArrowsDownUp => "arrows-down-up",
    ArrowsIn => "arrows-in",
    ArrowsOut => "arrows-out",
    Asterisk => "asterisk",
    Backspace => "backspace",
    BatteryCharging => "battery-charging",
    BatteryEmpty => "battery-empty",
    BatteryFull => "battery-full",
    BatteryLow => "battery-low",
    BatteryMedium => "battery-medium",
    BatteryWarning => "battery-warning",
    Bell => "bell",
    BookOpen => "book-open",
    Brain => "brain",
    Bug => "bug",
    Buildings => "buildings",
    CalendarBlank => "calendar-blank",
    Cards => "cards",
    CaretDown => "caret-down",
    CaretLeft => "caret-left",
    CaretRight => "caret-right",
    CaretUp => "caret-up",
    CaretUpDown => "caret-up-down",
    ChartPie => "chart-pie",
    ChatCircleDots => "chat-circle-dots",
    Check => "check",
    CheckCircle => "check-circle",
    CircleNotch => "circle-notch",
    Cloud => "cloud",
    CloudCheck => "cloud-check",
    CloudSlash => "cloud-slash",
    Code => "code",
    Coffee => "coffee",
    Coins => "coins",
    Copy => "copy",
    Cpu => "cpu",
    CursorClick => "cursor-click",
    Database => "database",
    DotsThree => "dots-three",
    DotsThreeVertical => "dots-three-vertical",
    EnvelopeSimple => "envelope-simple",
    Eye => "eye",
    EyeSlash => "eye-slash",
    File => "file",
    FileArrowDown => "file-arrow-down",
    FileArrowUp => "file-arrow-up",
    FileText => "file-text",
    Flame => "flame",
    Flask => "flask",
    Folder => "folder",
    FolderOpen => "folder-open",
    Funnel => "funnel",
    FrameCorners => "frame-corners",
    GearSix => "gear-six",
    GitMerge => "git-merge",
    GithubLogo => "github-logo",
    Globe => "globe",
    HardDrive => "hard-drive",
    Hash => "hash",
    Heart => "heart",
    HeartBreak => "heart-break",
    Image => "image",
    House => "house",
    Info => "info",
    Key => "key",
    Link => "link",
    List => "list",
    LockKey => "lock-key",
    MagnifyingGlass => "magnifying-glass",
    MapTrifold => "map-trifold",
    Memory => "memory",
    Microphone => "microphone",
    Minus => "minus",
    Moon => "moon",
    Network => "network",
    Newspaper => "newspaper",
    Palette => "palette",
    Pause => "pause",
    PencilSimple => "pencil-simple",
    Play => "play",
    Plus => "plus",
    Prohibit => "prohibit",
    PuzzlePiece => "puzzle-piece",
    Robot => "robot",
    Rows => "rows",
    Rss => "rss",
    Scales => "scales",
    Shield => "shield",
    ShieldCheck => "shield-check",
    ShieldWarning => "shield-warning",
    SidebarSimple => "sidebar-simple",
    Siren => "siren",
    SlidersHorizontal => "sliders-horizontal",
    SortAscending => "sort-ascending",
    SortDescending => "sort-descending",
    Sparkle => "sparkle",
    SpinnerGap => "spinner-gap",
    Square => "square",
    SquaresFour => "squares-four",
    Star => "star",
    Sun => "sun",
    Swap => "swap",
    Target => "target",
    TerminalWindow => "terminal-window",
    TextAa => "text-aa",
    ThumbsDown => "thumbs-down",
    ThumbsUp => "thumbs-up",
    Translate => "translate",
    Trash => "trash",
    Tray => "tray",
    User => "user",
    UserCircle => "user-circle",
    Warning => "warning",
    WarningCircle => "warning-circle",
    WindowsLogo => "windows-logo",
    AndroidLogo => "android-logo",
    AppleLogo => "apple-logo",
    AppStoreLogo => "app-store-logo",
    Compass => "compass",
    DownloadSimple => "download-simple",
    GitFork => "git-fork",
    LinuxLogo => "linux-logo",
    Package => "package",
    Tag => "tag",
    AppWindow => "app-window",
    Binoculars => "binoculars",
    BookmarkSimple => "bookmark-simple",
    HardDrives => "hard-drives",
    Shuffle => "shuffle",
    Stack => "stack",
    Wrench => "wrench",
    X => "x",
    XCircle => "x-circle",
    Pulse => "pulse",
    Broadcast => "broadcast",
    BellSlash => "bell-slash",
    Hourglass => "hourglass",
}

impl Ph {
    /// The filled form, if Brisa carries it.
    fn filled(self) -> Option<&'static [u8]> {
        match self {
            Ph::Pulse => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/pulse.svg"
            ))),
            Ph::AppWindow => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/app-window.svg"
            ))),
            Ph::Bell => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/bell.svg"
            ))),
            Ph::Binoculars => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/binoculars.svg"
            ))),
            Ph::BookmarkSimple => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/bookmark-simple.svg"
            ))),
            Ph::HardDrives => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/hard-drives.svg"
            ))),
            Ph::PuzzlePiece => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/puzzle-piece.svg"
            ))),
            Ph::Stack => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/stack.svg"
            ))),
            Ph::Wrench => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/wrench.svg"
            ))),
            Ph::Cards => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/cards.svg"
            ))),
            Ph::Code => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/code.svg"
            ))),
            Ph::Coffee => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/coffee.svg"
            ))),
            Ph::Cpu => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/cpu.svg"
            ))),
            Ph::Flame => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/flame.svg"
            ))),
            Ph::Flask => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/flask.svg"
            ))),
            Ph::Globe => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/globe.svg"
            ))),
            Ph::Hash => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/hash.svg"
            ))),
            Ph::Image => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/image.svg"
            ))),
            Ph::House => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/house.svg"
            ))),
            Ph::Newspaper => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/newspaper.svg"
            ))),
            Ph::Robot => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/robot.svg"
            ))),
            Ph::Rows => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/rows.svg"
            ))),
            Ph::ShieldCheck => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/shield-check.svg"
            ))),
            Ph::Siren => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/siren.svg"
            ))),
            Ph::SlidersHorizontal => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/sliders-horizontal.svg"
            ))),
            Ph::Sparkle => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/sparkle.svg"
            ))),
            Ph::SquaresFour => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/squares-four.svg"
            ))),
            Ph::Star => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/star.svg"
            ))),
            Ph::WindowsLogo => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/windows-logo.svg"
            ))),
            Ph::GithubLogo => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/github-logo.svg"
            ))),
            Ph::Compass => Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icons/ph/fill/compass.svg"
            ))),
            _ => None,
        }
    }

    /// The path of the regular form.
    pub fn path(self) -> SharedString {
        format!("icons/ph/{}.svg", self.file()).into()
    }

    /// The filled form (chosen buttons); without one the regular.
    pub fn fill(self) -> Filled {
        Filled(self)
    }

    /// Regular or, if `on`, filled.
    pub fn when_on(self, on: bool) -> Icon {
        if on { self.fill().into() } else { self.into() }
    }
}

/// The filled form of a [`Ph`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filled(pub Ph);

impl Filled {
    pub fn path(self) -> SharedString {
        format!("icons/ph/fill/{}.svg", self.0.file()).into()
    }
}

impl From<Ph> for Icon {
    fn from(ph: Ph) -> Self {
        Icon::default().path(ph.path())
    }
}

impl From<Filled> for Icon {
    fn from(f: Filled) -> Self {
        Icon::default().path(f.path())
    }
}

/// gpui-kit's Lucide paths and their Phosphor symbol (`true`: filled).
/// `resize-corner` (the window's grip) stays Lucide.
pub const LUCIDE: &[(&str, Ph, bool)] = &[
    ("icons/a-large-small.svg", Ph::TextAa, false),
    ("icons/arrow-down.svg", Ph::ArrowDown, false),
    ("icons/arrow-left.svg", Ph::ArrowLeft, false),
    ("icons/arrow-right.svg", Ph::ArrowRight, false),
    ("icons/arrow-up.svg", Ph::ArrowUp, false),
    ("icons/asterisk.svg", Ph::Asterisk, false),
    ("icons/ban.svg", Ph::Prohibit, false),
    ("icons/battery-charging.svg", Ph::BatteryCharging, false),
    ("icons/battery-full.svg", Ph::BatteryFull, false),
    ("icons/battery-low.svg", Ph::BatteryLow, false),
    ("icons/battery-medium.svg", Ph::BatteryMedium, false),
    ("icons/battery-warning.svg", Ph::BatteryWarning, false),
    ("icons/battery.svg", Ph::BatteryEmpty, false),
    ("icons/bell.svg", Ph::Bell, false),
    ("icons/book-open.svg", Ph::BookOpen, false),
    ("icons/bot.svg", Ph::Robot, false),
    ("icons/building-2.svg", Ph::Buildings, false),
    ("icons/calendar.svg", Ph::CalendarBlank, false),
    ("icons/case-sensitive.svg", Ph::TextAa, false),
    ("icons/chart-pie.svg", Ph::ChartPie, false),
    ("icons/check.svg", Ph::Check, false),
    ("icons/chevron-down.svg", Ph::CaretDown, false),
    ("icons/chevron-left.svg", Ph::CaretLeft, false),
    ("icons/chevron-right.svg", Ph::CaretRight, false),
    ("icons/chevron-up.svg", Ph::CaretUp, false),
    ("icons/chevrons-up-down.svg", Ph::CaretUpDown, false),
    ("icons/circle-alert.svg", Ph::WarningCircle, false),
    ("icons/circle-check.svg", Ph::CheckCircle, false),
    ("icons/circle-user.svg", Ph::UserCircle, false),
    ("icons/circle-x.svg", Ph::XCircle, false),
    ("icons/close.svg", Ph::X, false),
    ("icons/copy.svg", Ph::Copy, false),
    ("icons/cpu.svg", Ph::Cpu, false),
    ("icons/dash.svg", Ph::Minus, false),
    ("icons/delete.svg", Ph::Backspace, false),
    ("icons/ellipsis-vertical.svg", Ph::DotsThreeVertical, false),
    ("icons/ellipsis.svg", Ph::DotsThree, false),
    ("icons/external-link.svg", Ph::ArrowSquareOut, false),
    ("icons/eye-off.svg", Ph::EyeSlash, false),
    ("icons/eye.svg", Ph::Eye, false),
    ("icons/file-text.svg", Ph::FileText, false),
    ("icons/file.svg", Ph::File, false),
    ("icons/folder-closed.svg", Ph::Folder, false),
    ("icons/folder-open.svg", Ph::FolderOpen, false),
    ("icons/folder.svg", Ph::Folder, false),
    ("icons/frame.svg", Ph::FrameCorners, false),
    ("icons/gallery-vertical-end.svg", Ph::Cards, false),
    ("icons/github.svg", Ph::GithubLogo, false),
    ("icons/globe.svg", Ph::Globe, false),
    ("icons/hard-drive.svg", Ph::HardDrive, false),
    ("icons/heart-off.svg", Ph::HeartBreak, false),
    ("icons/heart.svg", Ph::Heart, false),
    ("icons/inbox.svg", Ph::Tray, false),
    ("icons/info.svg", Ph::Info, false),
    ("icons/inspector.svg", Ph::CursorClick, false),
    ("icons/layout-dashboard.svg", Ph::SquaresFour, false),
    ("icons/loader-circle.svg", Ph::CircleNotch, false),
    ("icons/loader.svg", Ph::SpinnerGap, false),
    ("icons/map.svg", Ph::MapTrifold, false),
    ("icons/maximize.svg", Ph::ArrowsOut, false),
    ("icons/memory-stick.svg", Ph::Memory, false),
    ("icons/menu.svg", Ph::List, false),
    ("icons/mic.svg", Ph::Microphone, false),
    ("icons/minimize.svg", Ph::ArrowsIn, false),
    ("icons/minus.svg", Ph::Minus, false),
    ("icons/moon.svg", Ph::Moon, false),
    ("icons/network.svg", Ph::Network, false),
    ("icons/palette.svg", Ph::Palette, false),
    ("icons/panel-bottom-open.svg", Ph::Rows, false),
    ("icons/panel-bottom.svg", Ph::Rows, false),
    ("icons/panel-left-close.svg", Ph::SidebarSimple, false),
    ("icons/panel-left-open.svg", Ph::SidebarSimple, false),
    ("icons/panel-left.svg", Ph::SidebarSimple, false),
    ("icons/panel-right-close.svg", Ph::SidebarSimple, false),
    ("icons/panel-right-open.svg", Ph::SidebarSimple, false),
    ("icons/panel-right.svg", Ph::SidebarSimple, false),
    ("icons/pause.svg", Ph::Pause, false),
    ("icons/play.svg", Ph::Play, false),
    ("icons/plus.svg", Ph::Plus, false),
    ("icons/redo-2.svg", Ph::ArrowUUpRight, false),
    ("icons/redo.svg", Ph::ArrowUUpRight, false),
    ("icons/refresh-cw.svg", Ph::ArrowsClockwise, false),
    ("icons/replace.svg", Ph::Swap, false),
    ("icons/rotate-cw.svg", Ph::ArrowClockwise, false),
    ("icons/search.svg", Ph::MagnifyingGlass, false),
    ("icons/settings-2.svg", Ph::SlidersHorizontal, false),
    ("icons/settings.svg", Ph::GearSix, false),
    ("icons/sort-ascending.svg", Ph::SortAscending, false),
    ("icons/sort-descending.svg", Ph::SortDescending, false),
    ("icons/square-terminal.svg", Ph::TerminalWindow, false),
    ("icons/square.svg", Ph::Square, false),
    ("icons/star-fill.svg", Ph::Star, true),
    ("icons/star-off.svg", Ph::Star, false),
    ("icons/star.svg", Ph::Star, false),
    ("icons/sun.svg", Ph::Sun, false),
    ("icons/thumbs-down.svg", Ph::ThumbsDown, false),
    ("icons/thumbs-up.svg", Ph::ThumbsUp, false),
    ("icons/triangle-alert.svg", Ph::Warning, false),
    ("icons/undo-2.svg", Ph::ArrowUUpLeft, false),
    ("icons/undo.svg", Ph::ArrowUUpLeft, false),
    ("icons/user.svg", Ph::User, false),
    ("icons/window-close.svg", Ph::X, false),
    ("icons/window-maximize.svg", Ph::Square, false),
    ("icons/window-minimize.svg", Ph::Minus, false),
    ("icons/window-restore.svg", Ph::Copy, false),
];

/// The bytes of a Phosphor path (`icons/ph/…`) or of a Lucide path
/// gpui-kit uses.
fn load(path: &str) -> Option<&'static [u8]> {
    if let Some(name) = path.strip_prefix("icons/ph/") {
        let (fill, name) = match name.strip_prefix("fill/") {
            Some(rest) => (true, rest),
            None => (false, name),
        };
        let name = name.strip_suffix(".svg")?;
        let ph = Ph::ALL.iter().copied().find(|p| p.file() == name)?;
        return Some(if fill {
            ph.filled().unwrap_or_else(|| ph.regular())
        } else {
            ph.regular()
        });
    }
    let (_, ph, fill) = LUCIDE.iter().find(|(p, _, _)| *p == path)?;
    Some(if *fill {
        ph.filled().unwrap_or_else(|| ph.regular())
    } else {
        ph.regular()
    })
}

pub struct BrisaAssets;

impl AssetSource for BrisaAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = load(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(
            Ph::ALL
                .iter()
                .map(|p| p.path())
                .filter(|p| p.starts_with(path)),
        );
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests;
