//! Brisa's assets: gpui-kit's default icons plus the Lucide symbols of the
//! topic pictures, the settings, the rating and the news marks (only
//! these, not the whole catalog of 1800 icons).

use std::borrow::Cow;

use gpui_kit::{AssetSource, SharedString};

gpui_kit::assets::icon_assets!(
    TopicIcons,
    [
        LockKeyhole,
        MailWarning,
        Bug,
        DatabaseZap,
        CloudOff,
        ShieldAlert,
        Sparkles,
        Cpu,
        Shield,
        Cloud,
        Newspaper,
        Settings,
        Flame,
        KeyRound,
        ShieldCheck,
        CircleAlert,
        Languages,
        BookOpen,
        Star,
        BrainCircuit,
        Puzzle,
        FlaskConical,
        Coins,
        Scale,
        Plus,
        Pencil,
        Trash,
        ArrowUp,
        ArrowDown,
        FolderPlus,
        Rss,
        FileUp,
        FileDown,
        TriangleAlert,
        MessageCircleQuestionMark,
        LayoutGrid,
        List,
        GalleryHorizontalEnd,
        PanelLeftOpen,
        PanelLeftClose
    ]
);

pub struct BrisaAssets;

impl AssetSource for BrisaAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = TopicIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(TopicIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use brisa_core::topic::Topic;
    use gpui_kit::AssetSource as _;

    #[test]
    fn jedes_themensymbol_ist_dabei() {
        for topic in Topic::ALL {
            let path = crate::view::topic_icon(*topic).path();
            let bytes = super::BrisaAssets
                .load(&path)
                .ok()
                .flatten()
                .unwrap_or_else(|| panic!("{path} fehlt"));
            assert!(bytes.starts_with(b"<svg"), "{path}");
        }
        // Symbole des Lesebereichs (Umschalter, „Kurz erklärt“).
        use gpui_kit::assets::IconName as Lucide;
        for icon in [
            Lucide::Languages,
            Lucide::BookOpen,
            Lucide::Flame,
            Lucide::Star,
        ] {
            assert!(super::BrisaAssets.load(&icon.path()).unwrap().is_some());
        }
        // Symbole der Markierungen (News).
        for mark in brisa_core::ai::Mark::ALL {
            let path = crate::view::mark_icon(mark).path();
            assert!(super::BrisaAssets.load(&path).unwrap().is_some(), "{path}");
        }
        // Die Symbole von gpui-kit bleiben.
        assert!(
            super::BrisaAssets
                .load(&gpui_kit::assets::IconName::Inbox.path())
                .unwrap()
                .is_some()
        );
    }
}
