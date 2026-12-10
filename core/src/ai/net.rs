//! The safety net: a product from „Was ich einsetze“ in the title makes an
//! article at least 🟡 – whatever the AI says, and without any AI.
//!
//! A manipulated or wrong rating („info“ for an Exchange zero-day) cannot
//! hide such an article. The product must stand as a whole word (or words)
//! in the title, case does not matter: „Exchange“ matches „Exchange-Server“
//! and „exchange:“, but not „Exchangeable“.

use super::Rating;

/// The first product of `products` in `title`, if any.
pub fn hit<'a>(title: &str, products: &'a [String]) -> Option<&'a str> {
    let words = words(title);
    products
        .iter()
        .find(|product| {
            let wanted = words_of(product);
            !wanted.is_empty() && words.windows(wanted.len()).any(|w| w == wanted.as_slice())
        })
        .map(String::as_str)
}

/// The rating to show: the AI's, raised to 🟡 by a product in the original
/// or the translated title. `None`: no AI rating and no hit.
pub fn effective(
    ai: Option<Rating>,
    title: &str,
    title_de: Option<&str>,
    products: &[String],
) -> (Option<Rating>, Option<String>) {
    let product = hit(title, products)
        .or_else(|| title_de.and_then(|t| hit(t, products)))
        .map(str::to_string);
    let rating = match (ai, &product) {
        (Some(Rating::Critical), _) => Some(Rating::Critical),
        (_, Some(_)) => Some(Rating::Relevant),
        (ai, None) => ai,
    };
    (rating, product)
}

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn words_of(product: &str) -> Vec<String> {
    words(product)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn products() -> Vec<String> {
        ["Exchange", "Entra ID", "Windows 11", "Veeam"]
            .map(String::from)
            .to_vec()
    }

    #[test]
    fn ganzes_wort_ohne_gross_klein() {
        let p = products();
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
    fn mindestens_relevant_auch_ohne_ki() {
        let p = products();
        // KI sagt info, Produkt im Titel: relevant.
        let (r, why) = effective(Some(Rating::Info), "Veeam fixes bug", None, &p);
        assert_eq!(r, Some(Rating::Relevant));
        assert_eq!(why.as_deref(), Some("Veeam"));
        // Ohne KI-Ergebnis.
        assert_eq!(
            effective(None, "Veeam fixes bug", None, &p).0,
            Some(Rating::Relevant)
        );
        // Kritisch bleibt kritisch.
        assert_eq!(
            effective(Some(Rating::Critical), "Veeam", None, &p).0,
            Some(Rating::Critical)
        );
        // Treffer im deutschen Titel zählt auch.
        assert_eq!(
            effective(None, "Mail server flaw", Some("Lücke in Exchange"), &p).0,
            Some(Rating::Relevant)
        );
        // Kein Treffer: wie die KI.
        assert_eq!(effective(None, "Wetter", None, &p), (None, None));
        assert_eq!(
            effective(Some(Rating::Info), "Wetter", None, &p).0,
            Some(Rating::Info)
        );
    }
}
