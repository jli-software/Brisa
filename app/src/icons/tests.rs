use super::*;

#[test]
fn jedes_symbol_ist_ein_svg() {
    for ph in Ph::ALL {
        let bytes = BrisaAssets.load(&ph.path()).unwrap().unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.starts_with("<svg"), "{ph:?}");
        assert!(text.contains("viewBox=\"0 0 256 256\""), "{ph:?}");
        // Gefüllt: eigene Form oder die normale.
        assert!(BrisaAssets.load(&ph.fill().path()).unwrap().is_some());
    }
    let star = BrisaAssets.load(&Ph::Star.path()).unwrap().unwrap();
    let star_fill = BrisaAssets.load(&Ph::Star.fill().path()).unwrap().unwrap();
    assert_ne!(star, star_fill, "Stern gefüllt ist eine eigene Form");
}

#[test]
fn gpui_kit_zeigt_auch_phosphor() {
    // Jedes Symbol, das gpui-kit selbst mitbringt, kommt als Phosphor –
    // ausser dem Griff unten rechts am Fenster.
    let kit = gpui_kit::assets::Assets.list("icons/").unwrap();
    assert!(kit.len() > 50);
    for path in kit {
        if path.as_ref() == "icons/resize-corner.svg" {
            continue;
        }
        let ours = BrisaAssets.load(&path).unwrap().unwrap();
        let theirs = gpui_kit::assets::Assets.load(&path).unwrap().unwrap();
        assert_ne!(ours, theirs, "{path} ist noch Ph");
        assert!(
            std::str::from_utf8(&ours).unwrap().contains("0 0 256 256"),
            "{path}"
        );
    }
}

#[test]
fn themen_markierungen_und_kategorien_haben_ein_symbol() {
    for topic in brisa_core::topic::Topic::ALL {
        let path = crate::view::topic_icon(*topic).path();
        assert!(BrisaAssets.load(&path).unwrap().is_some(), "{path}");
    }
    for mark in brisa_core::ai::Mark::ALL {
        let path = crate::view::mark_icon(mark).path();
        assert!(BrisaAssets.load(&path).unwrap().is_some(), "{path}");
    }
}
