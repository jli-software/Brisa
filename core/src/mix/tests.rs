use super::*;

const NOW: i64 = 1_800_000_000;
const HOUR: i64 = 3600;

fn row(id: i64, source: i64, category: (i64, &str), age: i64) -> ArticleRow {
    ArticleRow {
        colors: Default::default(),
        id,
        source_id: source,
        category_id: category.0,
        category: category.1.into(),
        source_title: format!("Quelle {source}"),
        title: format!("Artikel {id}"),
        original_title: format!("Artikel {id}"),
        title_de: None,
        ai_rating: None,
        rating: None,
        important: false,
        marks: Vec::new(),
        published: NOW - age,
        read: false,
        image_url: Some(format!("https://bild.test/{id}.jpg")),
        image_state: ImageState::Ok,
        topic: Topic::News,
        rated: true,
        priority: Priority::Normal,
        revised: false,
        exploited: false,
        gist: None,
        short: None,
        reason: None,
        significance: None,
        teaser: String::new(),
    }
}

const SEC: (i64, &str) = (1, "Security");
const KI: (i64, &str) = (2, "KI");
const TECH: (i64, &str) = (3, "Technik");

/// 30 articles per category, each from its own source, getting older.
fn many() -> Vec<ArticleRow> {
    let mut rows = Vec::new();
    for (c, cat) in [SEC, KI, TECH].into_iter().enumerate() {
        for i in 0..30 {
            let id = (c as i64) * 100 + i;
            rows.push(row(id, id, cat, i * HOUR));
        }
    }
    rows
}

fn per_category(rows: &[ArticleRow], top: &Top) -> HashMap<&'static str, usize> {
    let mut out = HashMap::new();
    for p in &top.picks {
        let name = match rows[p.row].category_id {
            1 => "Security",
            2 => "KI",
            _ => "Technik",
        };
        *out.entry(name).or_default() += 1;
    }
    out
}

#[test]
fn anzahl_und_gewichte() {
    let rows = many();
    let mut mix = MixSettings::default();
    let top = top(&rows, NOW, &mix);
    assert_eq!(top.picks.len(), 60, "Vorgabe 60");
    assert_eq!(top.of, 90);
    // Alle mittel: gleich verteilt.
    assert_eq!(per_category(&rows, &top).values().copied().max(), Some(20));
    // KI viel, Technik kaum: 7 : 4 : 1 von 12.
    mix.tiles = 12;
    mix.set_amount("KI", Amount::Much);
    mix.set_amount("Technik", Amount::Barely);
    let t = super::top(&rows, NOW, &mix);
    let n = per_category(&rows, &t);
    assert_eq!((n["KI"], n["Security"], n["Technik"]), (7, 4, 1), "{n:?}");
    // Regler ausserhalb: begrenzt.
    mix.tiles = 999;
    assert_eq!(
        super::top(&rows, NOW, &mix).picks.len(),
        90,
        "alles, was da ist"
    );
    let mut more = rows.clone();
    more.extend((0..100).map(|i| row(5000 + i, 5000 + i, KI, HOUR)));
    assert_eq!(super::top(&more, NOW, &mix).picks.len(), MAX_TILES as usize);
    mix.tiles = 0;
    assert_eq!(super::top(&rows, NOW, &mix).picks.len(), MIN_TILES as usize);
}

#[test]
fn zu_wenig_in_einer_kategorie_fuellen_die_anderen() {
    let mut rows = many();
    rows.retain(|r| r.category_id != 3 || r.id < 202); // Technik: nur 2
    let top = top(&rows, NOW, &MixSettings::default());
    assert_eq!(top.picks.len(), 60);
    assert_eq!(per_category(&rows, &top)["Technik"], 2);
}

#[test]
fn neueste_zuerst_das_wichtigste_gross() {
    let mut rows = many();
    // Ein ⭐ Neues Modell von vor 10 Stunden und ein 🔴, sonst nur Frische.
    rows[40].important = true;
    rows[40].marks = vec![Mark::NewModel];
    rows[10].rating = Some(Rating::Critical);
    let top = top(&rows, NOW, &MixSettings::default());
    assert_eq!(
        rows[top.picks[0].row].id, rows[40].id,
        "⭐ Neues Modell gross"
    );
    // Dahinter streng nach Zeit, neueste zuerst.
    let times: Vec<i64> = top.picks[1..]
        .iter()
        .map(|p| rows[p.row].published)
        .collect();
    assert!(times.windows(2).all(|w| w[0] >= w[1]), "{times:?}");
    assert_eq!(NOW - rows[top.picks[1].row].published, 0);
    // Gelesen: weg von oben, an seinem Platz in der Zeit.
    let mut read = rows.clone();
    read[40].read = true;
    let t = super::top(&read, NOW, &MixSettings::default());
    assert_eq!(read[t.picks[0].row].id, read[10].id, "nun das 🔴");
    let at = t.picks.iter().position(|p| read[p.row].id == read[40].id);
    let before = t.picks[1..]
        .iter()
        .take_while(|p| (read[p.row].published, read[p.row].id) > (read[40].published, read[40].id))
        .count();
    assert_eq!(at, Some(before + 1), "gelesen an seinem Zeitplatz");
    // Älter als 12 Stunden: nicht mehr gross, die neueste ist es.
    let mut old = many();
    old[45].important = true;
    old[45].marks = vec![Mark::NewModel];
    let t = super::top(&old, NOW, &MixSettings::default());
    assert_ne!(old[t.picks[0].row].id, old[45].id);
    assert_eq!(NOW - old[t.picks[0].row].published, 0, "die neueste gross");
}

#[test]
fn nur_mit_bild() {
    let mut rows = many();
    for r in rows.iter_mut().filter(|r| r.id % 2 == 0) {
        r.image_url = None;
        r.image_state = ImageState::None;
    }
    rows[1].image_state = ImageState::Failed;
    let mut mix = MixSettings::default();
    let top = top(&rows, NOW, &mix);
    assert!(top.picks.iter().all(|p| has_image(&rows[p.row])));
    assert!(top.picks.iter().all(|p| rows[p.row].id != 1));
    mix.only_images = false;
    let all = super::top(&rows, NOW, &mix);
    assert!(all.picks.iter().any(|p| !has_image(&rows[p.row])));
}

fn from_source(rows: &[ArticleRow], top: &Top, source: i64) -> usize {
    top.picks
        .iter()
        .filter(|p| rows[p.row].source_id == source)
        .count()
}

/// Stage 21: the sources take turns, and every source with something
/// fresh is there – a quiet Linux feed as much as the loud one.
#[test]
fn quellen_reihum_und_jede_quelle_drin() {
    let mut rows = Vec::new();
    // Laut und wichtig: 30 von Quelle 1, 30 von Quelle 2.
    for i in 0..30 {
        let mut a = row(i, 1, SEC, i * HOUR);
        a.rating = Some(Rating::Relevant);
        a.significance = Some(3);
        rows.push(a);
        let mut b = row(100 + i, 2, KI, i * HOUR);
        b.important = true;
        rows.push(b);
    }
    // Leise, nie wichtig, schon 40 Stunden alt.
    rows.push(row(500, 3, TECH, 40 * HOUR));
    let mut mix = MixSettings {
        tiles: 15,
        ..MixSettings::default()
    };
    let t = top(&rows, NOW, &mix);
    assert_eq!(t.picks.len(), 15);
    assert_eq!(from_source(&rows, &t, 3), 1, "die leise Quelle ist drin");
    assert_eq!(from_source(&rows, &t, 1), 7);
    assert_eq!(from_source(&rows, &t, 2), 7);
    // Ohne Abwechseln: die Besten füllen auf, die leise bleibt drin.
    mix.two_per_source = false;
    mix.set_amount("KI", Amount::Much);
    let t = top(&rows, NOW, &mix);
    assert_eq!(from_source(&rows, &t, 3), 1);
    assert!(
        from_source(&rows, &t, 2) > 7,
        "{}",
        from_source(&rows, &t, 2)
    );
    // Mehr Quellen als Kacheln: je eine, keine doppelt.
    let crowd: Vec<ArticleRow> = (0..40).map(|i| row(i, i, KI, HOUR)).collect();
    let t = top(&crowd, NOW, &MixSettings::default());
    assert_eq!(t.picks.len(), 40);
}

/// Stage 21: „Start“ shows only the last two days – fewer, not older.
#[test]
fn start_nur_zwei_tage() {
    let mut rows = many();
    for r in rows.iter_mut().filter(|r| r.id % 2 == 1) {
        r.published = NOW - 3 * 86_400;
    }
    let t = top(&rows, NOW, &MixSettings::default());
    assert_eq!(t.of, 45);
    assert_eq!(t.picks.len(), 45, "nicht mit Älterem aufgefüllt");
    assert!(
        t.picks
            .iter()
            .all(|p| rows[p.row].published >= NOW - TOP_WINDOW_SECS)
    );
}

#[test]
fn gleiche_meldung_nur_einmal() {
    let mut rows = many();
    for (k, ix) in [0usize, 1, 2].into_iter().enumerate() {
        rows[ix].rating = Some(Rating::Critical);
        rows[ix].title = format!("IIS: Lücke CVE-2026-21{k}00 wird ausgenutzt");
    }
    // Zwei Quellen nennen dieselbe Nummer (eine nur im Text).
    rows[1].title = "Microsoft IIS: Notfall-Patch".into();
    rows[1].teaser = "Betrifft cve-2026-21000 in IIS 10.".into();
    rows[2].title = "Auch CVE-2026-21000 und CVE-2026-29999".into();
    let mut mix = MixSettings::default();
    let top = top(&rows, NOW, &mix);
    let iis: Vec<&Pick> = top
        .picks
        .iter()
        .filter(|p| [0, 1, 2].contains(&p.row))
        .collect();
    assert_eq!(iis.len(), 1, "eine Karte");
    assert_eq!(iis[0].also.len(), 2);
    assert_eq!(iis[0].sources(&rows), 3);
    mix.same_once = false;
    let t = super::top(&rows, NOW, &mix);
    assert_eq!(t.picks.iter().filter(|p| p.row <= 2).count(), 3);
}

#[test]
fn cve_nummern() {
    let mut r = row(1, 1, SEC, 0);
    r.title = "CVE-2026-1234, cve-2026-1234567 und XCVE-2026-9999, CVE-26-1".into();
    r.teaser = "siehe CVE-2026-12345678 (zu lang) und CVE-2026-0001.".into();
    assert_eq!(
        cves(&r),
        ["CVE-2026-1234", "CVE-2026-1234567", "CVE-2026-0001"]
    );
}

#[test]
fn dringend_nur_was_dich_betrifft() {
    let mut rows = many();
    // Zwei 🔴: IIS aus drei Quellen, Fortinet aus einer.
    for ix in [0usize, 5, 31] {
        rows[ix].rating = Some(Rating::Critical);
        rows[ix].title = "IIS CVE-2026-21000".into();
        rows[ix].reason = Some("Betrifft dich: IIS.".into());
    }
    rows[7].rating = Some(Rating::Critical);
    rows[7].read = true;
    // Ausgenutzt, betrifft dich nicht: 4 Meldungen, zwei davon gleich.
    for ix in [10usize, 11, 12, 13] {
        rows[ix].exploited = true;
    }
    rows[12].title = "F5 CVE-2026-5000".into();
    rows[13].title = "F5 CVE-2026-5000 auch".into();
    // 🔴, aber zu alt.
    rows[20].rating = Some(Rating::Critical);
    rows[20].published = NOW - 9 * 86_400;
    let u = urgent(&rows, NOW);
    assert_eq!(u.cards.len(), 2);
    assert_eq!(u.cards[0].sources(&rows), 3, "IIS zusammengefasst");
    assert_eq!(rows[u.cards[1].row].id, rows[7].id, "gelesen zuletzt");
    assert_eq!(u.unread, 1, "Zahl am Knopf");
    assert_eq!(u.elsewhere, 3);
    assert_eq!(u.elsewhere_category, Some(1));
    // Nichts: alles leer.
    let none = urgent(&many(), NOW);
    assert!(none.cards.is_empty() && none.unread == 0 && none.elsewhere == 0);
}

#[test]
fn leicht_ohne_rot_und_luecken() {
    let mut ai = AiSettings::default();
    ai.set_category("Security", Style::Security, "");
    ai.set_category("KI", Style::News, "");
    ai.set_category("Technik", Style::News, "");
    let mut rows = many();
    rows[30].topic = Topic::Vulnerability;
    rows[31].marks = vec![Mark::Security];
    rows[32].rating = Some(Rating::Relevant);
    rows[33].exploited = true;
    rows[34].published = NOW - 8 * 86_400;
    let light = light(&rows, NOW, &ai, &Hold::new(NOW, &MixSettings::default()));
    assert_eq!(light.len(), 60 - 5);
    assert!(light.iter().all(|&ix| rows[ix].category_id != 1));
    assert!(
        light
            .windows(2)
            .all(|w| rows[w[0]].published >= rows[w[1]].published)
    );
}

#[test]
fn einstellungen_als_toml() {
    let mut mix = MixSettings::default();
    assert!(mix.to_toml().is_none(), "Vorgaben schreibt Brisa nicht");
    mix.tiles = 20;
    mix.only_images = false;
    mix.set_amount("KI", Amount::Much);
    mix.set_amount("Technik", Amount::Medium);
    let text = toml::to_string(&mix.to_toml().unwrap()).unwrap();
    assert!(text.contains("tiles = 20"), "{text}");
    assert!(text.contains("only_images = false"), "{text}");
    assert!(text.contains("KI = \"much\""), "{text}");
    assert!(!text.contains("Technik"), "{text}");
    mix.rename("KI", "AI");
    assert_eq!(mix.amount("AI"), Amount::Much);
    assert_eq!(mix.amount("KI"), Amount::Medium);
    let wild: MixSettings =
        toml::from_str("tiles = 3\n[amounts]\nKI = \"riesig\"\nNews = \"barely\"\n").unwrap();
    let wild = wild.sanitized();
    assert_eq!(wild.tiles, MIN_TILES);
    assert_eq!(wild.amounts.len(), 1);
    assert_eq!(wild.amount("News"), Amount::Barely);
}

#[test]
fn dreitausend_artikel_live_am_regler() {
    let rows: Vec<ArticleRow> = (0..3000)
        .map(|i| {
            let cat = [SEC, KI, TECH][i as usize % 3];
            let mut r = row(i, i % 40, cat, (i * 337) % (7 * 86_400));
            r.rating = (i % 50 == 0).then_some(Rating::Critical);
            r.title = format!("Meldung CVE-2026-{:04}", i % 700);
            r
        })
        .collect();
    let start = std::time::Instant::now();
    let mix = MixSettings {
        tiles: MAX_TILES,
        ..MixSettings::default()
    };
    let ai = AiSettings::default();
    for _ in 0..10 {
        let hold = Hold::new(NOW, &mix);
        let _ = top(&rows, NOW, &mix);
        let _ = urgent(&rows, NOW);
        let _ = timeline(&rows, &hold);
        let _ = fresh(&rows, &hold, Space::Top, NOW, &ai);
    }
    let each = start.elapsed() / 10;
    println!("Mischung (150) + Dringend + Zeitachse, 3000 Artikel: {each:?}");
    // One frame at 60 Hz; debug builds in CI are slower, so twice that.
    assert!(each.as_millis() < 2 * 16 + 1, "{each:?}");
}

fn ids(rows: &[ArticleRow], top: &Top) -> Vec<i64> {
    top.picks.iter().map(|p| rows[p.row].id).collect()
}

#[test]
fn gelesen_bleibt_stehen_bis_zum_naechsten_abruf() {
    let mix = MixSettings::default();
    let mut rows = many();
    let mut hold = Hold::new(NOW, &mix);
    let before = ids(&rows, &top_held(&rows, &hold));
    // Die ersten drei gelesen: Wand bleibt genau gleich.
    for at in [0, 1, 2] {
        let id = before[at];
        rows.iter_mut().find(|r| r.id == id).unwrap().read = true;
        hold.note_read(id);
    }
    assert_eq!(ids(&rows, &top_held(&rows, &hold)), before);
    // Eine Stunde später, nichts Neues: gleich (Alter zählt ab dem Mischen).
    assert!(!hold.renew(NOW + HOUR, &mix, false));
    assert_eq!(ids(&rows, &top_held(&rows, &hold)), before);
    // Ohne Halten wären sie weg.
    let plain = ids(&rows, &top(&rows, NOW, &mix));
    assert!(!plain.contains(&before[0]));
    // Abruf mit Neuem: neu gemischt, Gelesenes sinkt.
    rows.push(row(999, 999, KI, 0));
    assert!(hold.renew(NOW + 2 * HOUR, &mix, true));
    let after = ids(&rows, &top_held(&rows, &hold));
    assert!(!after.contains(&before[0]), "{after:?}");
    assert!(after.contains(&999));
}

#[test]
fn neuer_tag_oder_andere_mischung_mischt_neu() {
    let mix = MixSettings::default();
    let mut hold = Hold::new(NOW, &mix);
    hold.note_read(5);
    // Abruf ohne Neues: bleibt.
    assert!(!hold.renew(NOW + 60, &mix, false));
    assert!(hold.holds(5));
    // Andere Mischung: neu.
    let mut other = mix.clone();
    other.tiles = 20;
    assert!(hold.renew(NOW + 120, &other, false));
    assert!(!hold.holds(5));
    assert_eq!(hold.at(), NOW + 120);
    // Nächster Tag (lokal): neu.
    hold.note_read(6);
    assert!(hold.renew(NOW + 120 + 26 * HOUR, &other, false));
    assert!(!hold.holds(6));
}

#[test]
fn dringend_gelesene_karte_rutscht_nicht() {
    let mut rows = many();
    for ix in [0, 1, 2] {
        rows[ix].rating = Some(Rating::Critical);
    }
    let hold = {
        let mut h = Hold::new(NOW, &MixSettings::default());
        h.note_read(rows[0].id);
        h
    };
    rows[0].read = true;
    let plain = urgent(&rows, NOW);
    assert_ne!(rows[plain.cards[0].row].id, rows[0].id, "ohne Halten unten");
    let held = urgent_held(&rows, NOW, &hold);
    assert_eq!(rows[held.cards[0].row].id, rows[0].id, "bleibt oben");
    assert_eq!(held.unread, 2, "Zahl am Knopf zählt echt ungelesene");
}

/// Stage 20: the AI's significance lifts an article in the mix: 1 (or
/// none) nothing, 2 +25, 3 +50.
#[test]
fn bedeutung_hebt_in_der_mischung() {
    assert_eq!(significance_points(None), 0);
    assert_eq!(significance_points(Some(1)), 0);
    assert_eq!(significance_points(Some(2)), 25);
    assert_eq!(significance_points(Some(3)), 50);
    let base = row(1, 1, KI, 2 * HOUR);
    let mut two = base.clone();
    two.significance = Some(2);
    let mut three = base.clone();
    three.significance = Some(3);
    assert_eq!(score(&two, NOW) - score(&base, NOW), 25);
    assert_eq!(score(&three, NOW) - score(&base, NOW), 50);
    // Etwas Wichtiges von gestern vor Kleinkram von eben.
    let mut fresh = row(2, 2, KI, 0);
    fresh.significance = Some(1);
    let mut yesterday = row(3, 3, KI, 24 * HOUR);
    yesterday.significance = Some(3);
    assert!(score(&yesterday, NOW) > score(&fresh, NOW));
    // „Betrifft dich“ (🔴) bleibt über einer 3 ohne Bezug.
    let mut critical = row(4, 4, SEC, 0);
    critical.rating = Some(Rating::Critical);
    let mut big = row(5, 5, KI, 0);
    big.significance = Some(3);
    assert!(score(&critical, NOW) > score(&big, NOW));
}

/// Stage 21: the wall never moves by itself. What a refresh brings waits
/// (the pill counts it), the AI rating a tile afterwards moves nothing;
/// a click on the pill (renew) mixes it in.
#[test]
fn neues_wartet_auf_die_pille() {
    let mix = MixSettings::default();
    let ai = AiSettings::default();
    let mut rows = many();
    let mut hold = Hold::new(NOW, &mix);
    hold.settle(&rows);
    assert_eq!(hold.upto(), Some(229));
    let before = ids(&rows, &top_frozen(&rows, &mut hold));
    // Ein Abruf bringt drei Neue, eins davon ganz wichtig.
    for i in 0..3 {
        let mut r = row(900 + i, 900 + i, KI, 0);
        r.important = true;
        rows.push(r);
    }
    // Die KI ordnet die Neuen ein, ein alter Artikel bekommt eine neue
    // Bedeutung (rated war er schon).
    for r in rows.iter_mut().filter(|r| r.id >= 900) {
        r.rated = true;
    }
    let last = *before.last().unwrap();
    rows.iter_mut().find(|r| r.id == last).unwrap().significance = Some(3);
    // Neu einlesen: gleiche Wand, Pille zählt 3.
    assert!(!hold.follow_mix(NOW + 60, &mix));
    assert_eq!(ids(&rows, &top_frozen(&rows, &mut hold)), before);
    assert_eq!(fresh(&rows, &hold, Space::Top, NOW + 60, &ai), 3);
    assert_eq!(fresh(&rows, &hold, Space::Category(2), NOW + 60, &ai), 3);
    assert_eq!(fresh(&rows, &hold, Space::Category(1), NOW + 60, &ai), 0);
    // Die Kategorie-Wand zeigt sie auch noch nicht.
    let line = timeline(&rows, &hold);
    assert!(line.iter().all(|&ix| rows[ix].id < 900));
    // Klick auf die Pille: neu gemischt, die Neuen sind oben.
    assert!(hold.renew(NOW + 120, &mix, true));
    hold.settle(&rows);
    let after = ids(&rows, &top_frozen(&rows, &mut hold));
    assert!(after[..3].iter().all(|id| *id >= 900), "{after:?}");
    assert_eq!(fresh(&rows, &hold, Space::Top, NOW + 120, &ai), 0);
    // Eine andere Mischung mischt sofort neu.
    let mut other = mix.clone();
    other.tiles = 10;
    assert!(hold.follow_mix(NOW + 180, &other));
    hold.settle(&rows);
    assert_eq!(top_frozen(&rows, &mut hold).picks.len(), 10);
}

/// The pill on „Start“ promises only what the click brings: a new
/// article without a picture (only pictures) or one that does not make it
/// into the tiles is not counted.
#[test]
fn pille_zaehlt_nur_was_auf_die_wand_kommt() {
    let mix = MixSettings {
        tiles: MIN_TILES,
        ..MixSettings::default()
    };
    let ai = AiSettings::default();
    let mut rows = many();
    let mut hold = Hold::new(NOW, &mix);
    hold.settle(&rows);
    let _ = top_frozen(&rows, &mut hold);
    // Ohne Bild: kommt nie auf die Wand, keine Pille.
    let mut bare = row(900, 900, KI, 0);
    bare.image_url = None;
    bare.image_state = ImageState::None;
    rows.push(bare);
    // Alt und unwichtig: schafft es nicht unter die Kacheln.
    let mut old = row(901, 901, TECH, 40 * HOUR);
    old.read = false;
    rows.push(old);
    assert_eq!(fresh(&rows, &hold, Space::Top, NOW + 60, &ai), 0);
    // Mit Bild und neu: eine.
    rows.push(row(902, 902, KI, 0));
    assert_eq!(fresh(&rows, &hold, Space::Top, NOW + 60, &ai), 1);
    // Klick: genau die eine ist jetzt da.
    assert!(hold.renew(NOW + 120, &mix, true));
    hold.settle(&rows);
    let after = ids(&rows, &top_frozen(&rows, &mut hold));
    assert!(after.contains(&902));
    assert!(!after.contains(&900) && !after.contains(&901));
}

/// Stage 21: a category is a timeline – newest first, nothing mixed, no
/// bundle per source.
#[test]
fn kategorie_streng_nach_zeit() {
    let mut rows = many();
    rows[5].important = true;
    rows[6].rating = Some(Rating::Critical);
    rows[7].read = true;
    let hold = Hold::new(NOW, &MixSettings::default());
    let line = timeline(&rows, &hold);
    assert_eq!(line.len(), rows.len());
    assert!(line.windows(2).all(|w| {
        let (a, b) = (&rows[w[0]], &rows[w[1]]);
        (a.published, a.id) >= (b.published, b.id)
    }));
}

/// Stage 21: the red frame only for brisant and new security news.
#[test]
fn roter_rahmen_nur_brisant_und_neu() {
    let mut ai = AiSettings::default();
    ai.set_category("Security", Style::Security, "");
    ai.set_category("KI", Style::News, "");
    let mut exploited = row(1, 1, SEC, 3 * HOUR);
    exploited.exploited = true;
    assert!(alarm(&exploited, &ai, NOW));
    let mut critical = row(2, 1, SEC, 47 * HOUR);
    critical.rating = Some(Rating::Critical);
    assert!(alarm(&critical, &ai, NOW));
    // Älter als 48 Stunden: nur noch „● ausgenutzt“.
    let mut old = exploited.clone();
    old.published = NOW - 49 * HOUR;
    assert!(!alarm(&old, &ai, NOW));
    // Relevant (🟡) oder gewöhnliche Sicherheitsnews: kein Rahmen.
    let mut relevant = row(3, 1, SEC, HOUR);
    relevant.rating = Some(Rating::Relevant);
    assert!(!alarm(&relevant, &ai, NOW));
    assert!(!alarm(&row(4, 1, SEC, HOUR), &ai, NOW));
    // Keine Sicherheits-Kategorie: kein Rahmen.
    let mut news = row(5, 1, KI, HOUR);
    news.exploited = true;
    assert!(!alarm(&news, &ai, NOW));
}

/// Just after the start or Ctrl+R the AI is still rating articles on the
/// wall: then „Start“ mixes anew, so its order rests on the ratings.
#[test]
fn start_mischt_neu_wenn_die_ki_die_wand_einordnet() {
    let mix = MixSettings::default();
    let mut rows = many();
    for r in &mut rows {
        r.rated = false;
    }
    let mut hold = Hold::new(NOW, &mix);
    hold.settle(&rows);
    let before = ids(&rows, &top_frozen(&rows, &mut hold));
    // Die KI ordnet alle ein; einer weiter hinten (unter 12 Stunden) ist
    // ⭐ wichtig.
    for r in &mut rows {
        r.rated = true;
    }
    let star = before[5];
    rows.iter_mut().find(|r| r.id == star).unwrap().important = true;
    let after = ids(&rows, &top_frozen(&rows, &mut hold));
    assert_eq!(after[0], star, "nach der Einordnung oben");
    // Danach steht sie wieder.
    rows.iter_mut().find(|r| r.id == star).unwrap().important = false;
    assert_eq!(ids(&rows, &top_frozen(&rows, &mut hold)), after);
}
