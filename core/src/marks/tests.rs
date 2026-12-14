use super::*;
use crate::db::{Filter, NewArticle};

fn item(guid: &str, published: i64) -> NewArticle {
    NewArticle {
        guid: guid.into(),
        link: Some(format!("https://example.com/{guid}")),
        title: format!("Titel {guid}"),
        content: "Text".into(),
        published: Some(published),
        image: None,
        revised: false,
    }
}

/// A database with one source and the articles `guids` (published at 100,
/// 200, …); returns their ids in that order.
fn with_articles(guids: &[&str]) -> (Db, Vec<i64>) {
    let mut db = Db::open_in_memory().unwrap();
    let cat = db.add_category("Security").unwrap();
    let source = db
        .add_source(cat, "Quelle", "https://q.example/feed")
        .unwrap();
    let items: Vec<NewArticle> = guids
        .iter()
        .enumerate()
        .map(|(i, g)| item(g, 100 * (i as i64 + 1)))
        .collect();
    db.insert_articles(source, &items, 1_000).unwrap();
    let rows = db.articles(Filter::All, 100).unwrap();
    let ids = guids
        .iter()
        .map(|g| {
            rows.iter()
                .find(|r| r.original_title == format!("Titel {g}"))
                .unwrap()
                .id
        })
        .collect();
    (db, ids)
}

#[test]
fn farben_als_menge() {
    let set: Colors = [Color::Blue, Color::Red].into_iter().collect();
    assert!(set.contains(Color::Red) && !set.contains(Color::Green));
    assert_eq!(set.iter().collect::<Vec<_>>(), [Color::Red, Color::Blue]);
    assert!(
        set.with(Color::Red, false)
            .with(Color::Blue, false)
            .is_empty()
    );
    for c in Color::ALL {
        assert_eq!(Color::from_number(c.number().into()), Some(c));
    }
    assert_eq!(Color::from_number(0), None);
    assert_eq!(Color::from_number(6), None);
    assert_eq!(Colors::from_bits(0b1_0001).iter().count(), 2);
    assert_eq!(clean_name("  Be\tob\nachten  "), "Be ob achten");
    assert_eq!(clean_name(&"x".repeat(100)).chars().count(), MAX_NAME);
}

#[test]
fn markieren_entfernen_mehrere_farben() {
    let (mut db, ids) = with_articles(&["a", "b"]);
    let a = Item::Article(ids[0]);
    assert!(db.toggle_color(&a, Color::Red, 10).unwrap());
    assert!(db.toggle_color(&a, Color::Blue, 11).unwrap());
    assert_eq!(
        db.colors_of(&a).unwrap(),
        [Color::Red, Color::Blue].into_iter().collect()
    );
    // Die Zeile der Liste trägt die Farben.
    let rows = db.articles(Filter::All, 10).unwrap();
    let row = rows.iter().find(|r| r.id == ids[0]).unwrap();
    assert!(row.colors.contains(Color::Blue));
    assert!(
        rows.iter()
            .find(|r| r.id == ids[1])
            .unwrap()
            .colors
            .is_empty()
    );
    assert!(!db.toggle_color(&a, Color::Red, 12).unwrap());
    assert_eq!(
        db.colors_of(&a).unwrap(),
        [Color::Blue].into_iter().collect()
    );
    assert_eq!(db.color_counts().unwrap(), [0, 0, 0, 0, 1]);
    // Entfernt und gleich wieder gesetzt, in derselben Sekunde: gesetzt.
    db.set_color(&a, Color::Blue, false, 12).unwrap();
    db.set_color(&a, Color::Blue, true, 12).unwrap();
    assert_eq!(db.color_counts().unwrap(), [0, 0, 0, 0, 1]);
}

#[test]
fn farb_wand_gemischt_neueste_zuerst() {
    let (mut db, ids) = with_articles(&["a", "b"]);
    db.set_color(&Item::Article(ids[0]), Color::Green, true, 10)
        .unwrap();
    db.set_color(
        &Item::Repo("zed-industries/zed".into()),
        Color::Green,
        true,
        20,
    )
    .unwrap();
    db.set_color(&Item::Article(ids[1]), Color::Green, true, 30)
        .unwrap();
    db.set_color(&Item::Article(ids[1]), Color::Red, true, 40)
        .unwrap();
    let wall = db.colored(Color::Green).unwrap();
    let order: Vec<String> = wall
        .iter()
        .map(|c| match c {
            Colored::Article(r) => r.original_title.clone(),
            Colored::Repo(r) => r.name.clone(),
        })
        .collect();
    assert_eq!(order, ["Titel b", "zed-industries/zed", "Titel a"]);
    assert_eq!(db.color_counts().unwrap(), [1, 0, 0, 3, 0]);
    // Das Projekt kennt seine Farbe.
    assert!(
        db.gh_repo("zed-industries/zed")
            .unwrap()
            .unwrap()
            .colors
            .contains(Color::Green)
    );
}

#[test]
fn letzte_farbe_und_namen() {
    let mut db = Db::open_in_memory().unwrap();
    assert_eq!(db.last_color().unwrap(), Color::Red, "Vorgabe ohne Verlauf");
    db.set_last_color(Color::Yellow).unwrap();
    assert_eq!(db.last_color().unwrap(), Color::Yellow);
    let names = db.color_names().unwrap();
    assert_eq!(names.label(Color::Green), "Grün");
    db.set_color_name(Color::Green, " Careum\tProjekt ", 5)
        .unwrap();
    assert_eq!(
        db.color_names().unwrap().label(Color::Green),
        "Careum Projekt"
    );
    db.set_color_name(Color::Green, "", 6).unwrap();
    assert_eq!(db.color_names().unwrap().label(Color::Green), "Grün");
}

#[test]
fn aufraeumen_laesst_markierte_und_ihre_bilder_stehen() {
    let (mut db, ids) = with_articles(&["alt", "auch-alt", "neu"]);
    for (id, url) in ids
        .iter()
        .zip(["https://b.example/1.jpg", "https://b.example/2.jpg"])
    {
        db.conn()
            .execute(
                "UPDATE articles SET image_url = ?2, image_state = 'ok' WHERE id = ?1",
                params![id, url],
            )
            .unwrap();
    }
    db.set_color(&Item::Article(ids[0]), Color::Orange, true, 10)
        .unwrap();
    // „auch-alt“ war markiert und ist es nicht mehr.
    db.set_color(&Item::Article(ids[1]), Color::Red, true, 10)
        .unwrap();
    db.set_color(&Item::Article(ids[1]), Color::Red, false, 11)
        .unwrap();
    assert_eq!(db.delete_older_than(250).unwrap(), 1);
    let left: Vec<i64> = db
        .articles(Filter::All, 10)
        .unwrap()
        .iter()
        .map(|r| r.id)
        .collect();
    assert!(left.contains(&ids[0]) && left.contains(&ids[2]) && !left.contains(&ids[1]));
    assert_eq!(
        db.cached_image_urls().unwrap(),
        ["https://b.example/1.jpg".to_string()],
        "das Bild des markierten bleibt im Cache"
    );
    // Die Löschmarke zeigt auf keinen Artikel mehr.
    let linked: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM marks WHERE article_id IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(linked, 1);
}
