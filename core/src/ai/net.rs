//! The safety net: a product from „Was ich einsetze“ (or an own keyword)
//! in a title **about security** makes an article at least 🟡; an
//! incident at a company from „Firmen, die mich betreffen“ makes it 🔴 –
//! whatever the AI says, and without any AI.
//!
//! A manipulated or wrong rating („info“ for an Exchange zero-day) cannot
//! hide such an article. The product must stand as a whole word (or words)
//! in the title, case does not matter: „Exchange“ matches „Exchange-Server“
//! and „exchange:“, but not „Exchangeable“. Since stage 20 the title must
//! also speak of security (a vulnerability, an attack, a patch …): „Start11
//! Download – Startmenü von Windows 11 anpassen“ is no reason to worry
//! about Windows 11. The net only works in categories of the style
//! „Sicherheit“ (the caller decides).

use super::Rating;

/// What the safety net looks for (`AiSettings::watch_list`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Watch {
    /// Products and own keywords.
    pub products: Vec<String>,
    /// Companies: service providers, partners, makers.
    pub companies: Vec<String>,
}

impl Watch {
    pub fn is_empty(&self) -> bool {
        self.products.is_empty() && self.companies.is_empty()
    }
}

/// Parts of a word that speak of security (lower case, also inside
/// compounds: „Sicherheitslücke“, „Hackerangriff“, „Patchday“).
const SECURITY_PARTS: &[&str] = &[
    "lücke",
    "luecke",
    "schwachstell",
    "sicherheitsupdate",
    "sicherheitspatch",
    "sicherheitsproblem",
    "sicherheitswarnung",
    "sicherheitsvorfall",
    "sicherheitsfix",
    "patch",
    "exploit",
    "ausgenutzt",
    "vulnerab",
    "angriff",
    "angreif",
    "attack",
    "hack",
    "ransomware",
    "malware",
    "schadsoftware",
    "trojan",
    "backdoor",
    "hintertür",
    "botnet",
    "phishing",
    "spyware",
    "breach",
    "datenleck",
    "datenabfluss",
    "leak",
    "kompromittier",
    "compromis",
    "notfall",
    "zeroday",
    "0day",
];

/// Whole words that speak of security.
const SECURITY_WORDS: &[&str] = &["cve", "rce", "flaw", "flaws", "advisory", "kev"];

/// Two words in a row that speak of security.
const SECURITY_PAIRS: &[(&str, &str)] = &[
    ("zero", "day"),
    ("0", "day"),
    ("security", "update"),
    ("security", "updates"),
    ("security", "fix"),
    ("security", "hole"),
    ("security", "issue"),
    ("security", "bug"),
    ("security", "incident"),
];

/// Parts of a word that speak of an incident at a company.
const INCIDENT_PARTS: &[&str] = &[
    "hack",
    "angriff",
    "attack",
    "ransomware",
    "erpress",
    "extortion",
    "breach",
    "datenleck",
    "datenabfluss",
    "leak",
    "kompromittier",
    "compromis",
    "gestohlen",
    "stolen",
    "abgeflossen",
    "exfiltr",
    "vorfall",
    "incident",
    "ausfall",
    "outage",
    "störung",
    "lahm",
];

/// The first product of `products` in `title`, if any (whole words).
pub fn hit<'a>(title: &str, products: &'a [String]) -> Option<&'a str> {
    let words = words(title);
    products
        .iter()
        .find(|product| {
            let wanted = self::words(product);
            !wanted.is_empty() && words.windows(wanted.len()).any(|w| w == wanted.as_slice())
        })
        .map(String::as_str)
}

/// The title speaks of security: a vulnerability, an attack, a patch, an
/// incident (German and English).
pub fn about_security(title: &str) -> bool {
    let words = words(title);
    words.iter().any(|w| {
        SECURITY_WORDS.contains(&w.as_str()) || SECURITY_PARTS.iter().any(|p| w.contains(p))
    }) || words
        .windows(2)
        .any(|w| SECURITY_PAIRS.contains(&(w[0].as_str(), w[1].as_str())))
}

/// The title speaks of an incident: hacked, attacked, data leaked, down.
pub fn about_incident(title: &str) -> bool {
    words(title)
        .iter()
        .any(|w| INCIDENT_PARTS.iter().any(|p| w.contains(p)))
}

/// What one title raises: an incident at a company → 🔴, a product or a
/// company in a security title → 🟡; with the name that matched.
fn scan<'a>(title: &str, watch: &'a Watch) -> Option<(Rating, &'a str)> {
    let company = hit(title, &watch.companies);
    if let Some(c) = company
        && about_incident(title)
    {
        return Some((Rating::Critical, c));
    }
    // The name first: most titles name nothing on the list, and then the
    // longer look for security words is not needed.
    let name = hit(title, &watch.products).or(company)?;
    about_security(title).then_some((Rating::Relevant, name))
}

/// The rating to show: the AI's, raised by the net in the original or the
/// translated title (the higher one counts). `None`: no AI rating and no
/// hit. The name is the product or company that raised it.
pub fn effective(
    ai: Option<Rating>,
    title: &str,
    title_de: Option<&str>,
    watch: &Watch,
) -> (Option<Rating>, Option<String>) {
    let found = [Some(title), title_de]
        .into_iter()
        .flatten()
        .filter_map(|t| scan(t, watch))
        .min_by_key(|(rating, _)| *rating);
    let rating = match (ai, found) {
        (Some(ai), Some((net, _))) => Some(ai.min(net)),
        (None, Some((net, _))) => Some(net),
        (ai, None) => ai,
    };
    (rating, found.map(|(_, name)| name.to_string()))
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn watch() -> Watch {
        Watch {
            products: ["Exchange", "Entra ID", "Windows 11", "Veeam"]
                .map(String::from)
                .to_vec(),
            companies: vec!["Contoso".into()],
        }
    }

    #[test]
    fn ganzes_wort_ohne_gross_klein() {
        let p = watch().products;
        assert_eq!(hit("Exchange: Lücke wird ausgenutzt", &p), Some("Exchange"));
        assert_eq!(hit("Patch für exchange-server", &p), Some("Exchange"));
        assert_eq!(hit("Exchangeable formats", &p), None);
        assert_eq!(hit("Phishing gegen Entra ID-Konten", &p), Some("Entra ID"));
        assert_eq!(
            hit("Entra bekommt neue ID-Regeln", &p),
            None,
            "Wörter in Folge"
        );
        assert_eq!(hit("Windows 11 24H2 Update", &p), Some("Windows 11"));
        assert_eq!(hit("Windows 110", &p), None);
        assert_eq!(hit("Nichts davon", &p), None);
        assert_eq!(hit("Exchange", &[]), None);
        assert_eq!(hit("Exchange", &[String::from("  ")]), None);
    }

    #[test]
    fn sicherheit_im_titel() {
        for title in [
            "Exchange: Lücke wird ausgenutzt",
            "Kritische Sicherheitslücke in Veeam",
            "Patchday: Microsoft schliesst 60 Schwachstellen",
            "CVE-2026-1234 in Windows 11",
            "Zero-Day in Chrome",
            "Hackerangriff auf Spital",
            "Veeam fixes critical flaw",
            "Security update for Exchange Server",
            "Ransomware-Gruppe meldet neues Opfer",
            "Datenleck bei Versandhändler",
        ] {
            assert!(about_security(title), "{title}");
        }
        for title in [
            "Start11 Download – Startmenü von Windows 11 anpassen",
            "Windows 11 24H2 Update bringt neues Startmenü",
            "Veeam stellt neue Backup-Version vor",
            "Zero Trust erklärt",
            "Exchange Online: neue Funktion für Kalender",
        ] {
            assert!(!about_security(title), "{title}");
        }
        assert!(about_incident("Contoso gehackt"));
        assert!(about_incident("Cyberangriff legt Contoso lahm"));
        assert!(about_incident("Contoso: Daten nach Angriff abgeflossen"));
        assert!(!about_incident("Contoso wächst im dritten Quartal"));
    }

    #[test]
    fn mindestens_relevant_nur_bei_sicherheit() {
        let w = watch();
        // KI sagt info, Produkt in einem Sicherheitstitel: relevant.
        let (r, why) = effective(Some(Rating::Info), "Veeam fixes critical flaw", None, &w);
        assert_eq!(r, Some(Rating::Relevant));
        assert_eq!(why.as_deref(), Some("Veeam"));
        // Ohne KI-Ergebnis.
        assert_eq!(
            effective(None, "Veeam: Lücke im Backup-Server", None, &w).0,
            Some(Rating::Relevant)
        );
        // Produkt ohne Sicherheit im Titel: nichts (Start11-Fall).
        assert_eq!(
            effective(
                Some(Rating::Info),
                "Start11 Download – Startmenü von Windows 11 anpassen",
                None,
                &w
            ),
            (Some(Rating::Info), None)
        );
        assert_eq!(
            effective(None, "Veeam stellt v13 vor", None, &w),
            (None, None)
        );
        // Kritisch bleibt kritisch.
        assert_eq!(
            effective(Some(Rating::Critical), "Veeam patcht Lücke", None, &w).0,
            Some(Rating::Critical)
        );
        // Treffer im deutschen Titel zählt auch.
        assert_eq!(
            effective(None, "Mail server issue", Some("Lücke in Exchange"), &w).0,
            Some(Rating::Relevant)
        );
        // Kein Treffer: wie die KI.
        assert_eq!(effective(None, "Wetter", None, &w), (None, None));
        assert_eq!(
            effective(Some(Rating::Info), "Wetter", None, &w).0,
            Some(Rating::Info)
        );
    }

    #[test]
    fn vorfall_bei_einer_firma_ist_dringend() {
        let w = watch();
        let (r, why) = effective(Some(Rating::Info), "Contoso gehackt", None, &w);
        assert_eq!(r, Some(Rating::Critical));
        assert_eq!(why.as_deref(), Some("Contoso"));
        assert_eq!(
            effective(
                None,
                "IT-Dienstleister",
                Some("Cyberangriff auf Contoso"),
                &w
            )
            .0,
            Some(Rating::Critical)
        );
        // Firma in einem Sicherheitstitel ohne Vorfall: relevant.
        assert_eq!(
            effective(None, "Contoso schliesst Lücke im Kundenportal", None, &w).0,
            Some(Rating::Relevant)
        );
        // Firma ohne Sicherheit: nichts.
        assert_eq!(
            effective(None, "Contoso wächst im dritten Quartal", None, &w),
            (None, None)
        );
        assert!(!w.is_empty());
        assert!(Watch::default().is_empty());
    }
}
