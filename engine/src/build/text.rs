//! Names and addresses as texts: comparing them, and the case and abbreviations of French ones.

use std::cmp::Ordering;

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// Without accents nor capitals: the same for two ways of writing a name.
pub fn simple(text: &str) -> String {
    // NFD splits an accented letter in two, the letter and its mark
    let letters: String = text.nfd().filter(|&c| !is_combining_mark(c)).collect();
    letters.to_lowercase().trim().to_string()
}

/// The order of names: accents and capitals only decide between names otherwise equal.
pub fn by_name(a: &str, b: &str) -> Ordering {
    simple(a).cmp(&simple(b)).then_with(|| a.cmp(b))
}

/// A city's name without what varies between two ways of writing it: `Saint-Orens` and `ST ORENS` do
/// differ, `L'Union` and `L UNION` do not.
pub fn city_key(city: &str) -> String {
    let mut key = simple(city);
    key.retain(|c| c.is_ascii_lowercase());
    key
}

/// `TOULOUSE CEDEX 9` -> `TOULOUSE`.
pub fn without_cedex(city: &str) -> &str {
    let cedex = |rest: &str| {
        let word = rest.trim_start();
        let start = word.get(..5).filter(|w| w.eq_ignore_ascii_case("cedex"));
        start.is_some() && !word[5..].starts_with(is_word)
    };
    let spaces = city.char_indices().filter(|(_, c)| c.is_whitespace());
    let end = spaces.map(|(i, _)| i).find(|&i| cedex(&city[i..]));
    city[..end.unwrap_or(city.len())].trim()
}

const PARTICLES: [&str; 14] = [
    "de", "du", "des", "la", "le", "les", "sur", "sous", "en", "et", "l", "d", "aux", "au",
];

/// French title case for a name all in capitals or all in lower case, any other left as it is:
/// `SAINT-ORENS-DE-GAMEVILLE` -> `Saint-Orens-de-Gameville`.
pub fn title_case(text: &str) -> String {
    let lower = text.to_lowercase();
    if text != lower && text != text.to_uppercase() {
        return text.to_string();
    }
    let mut title = String::with_capacity(text.len());
    let mut rest = lower.as_str();
    while let Some(first) = rest.chars().next() {
        let end = rest.find(|c: char| !c.is_alphabetic());
        let word = &rest[..end.unwrap_or(rest.len())];
        if word.is_empty() {
            title.push(first);
            rest = &rest[first.len_utf8()..];
            continue;
        }
        if !title.is_empty() && PARTICLES.contains(&word) {
            title.push_str(word);
        } else {
            title.extend(first.to_uppercase());
            title.push_str(&word[first.len_utf8()..]);
        }
        rest = &rest[word.len()..];
    }
    title
}

/// The street type capitalized, after the house number: `62 bis boulevard X` -> `62 bis Boulevard X`.
pub fn capitalize_street(street: &str) -> String {
    let start = street.len() - without_number(street).len();
    let (number, name) = street.split_at(start);
    match name.chars().next() {
        Some(first) if first.is_lowercase() => {
            let upper: String = first.to_uppercase().collect();
            format!("{number}{upper}{}", &name[first.len_utf8()..])
        }
        _ => street.to_string(),
    }
}

/// `62a`, `62 bis` and the spaces after are the house number; none, the street as it is.
fn without_number(street: &str) -> &str {
    let digits = street.trim_start_matches(|c: char| c.is_ascii_digit());
    let after = digits.trim_start_matches(is_word);
    if digits.len() == street.len() || !after.starts_with(char::is_whitespace) {
        return street;
    }
    let rest = after.trim_start();
    let suffix = ["bis", "ter", "quater"]
        .iter()
        .find_map(|suffix| rest.strip_prefix(suffix))
        .filter(|rest| rest.starts_with(char::is_whitespace));
    suffix.map_or(rest, str::trim_start)
}

/// The street alone, to count the places on it: `12 B Rue X`, `12bis rue X` -> `Rue X`, `rue X`.
pub fn street_name(street: &str) -> &str {
    let digits = street.trim_start_matches(|c: char| c.is_ascii_digit());
    if digits.len() == street.len() {
        return street.trim();
    }
    let rest = digits.trim_start();
    let word = rest.split(char::is_whitespace).next().unwrap_or("");
    let suffix = word.eq_ignore_ascii_case("bis")
        || word.eq_ignore_ascii_case("ter")
        || word.len() == 1 && word.starts_with(|c: char| c.is_ascii_alphabetic());
    if suffix && word.len() < rest.len() {
        rest[word.len()..].trim()
    } else if rest.len() < digits.len() {
        rest.trim()
    } else {
        street.trim()
    }
}

/// A letter, a digit or an underscore, without accents.
fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_compare_without_accents_nor_capitals() {
        assert_eq!(simple(" Le Café de l’Été "), "le cafe de l’ete");
        assert_eq!(by_name("école", "Ecole B"), Ordering::Less);
        assert_eq!(by_name("Zinc", "école"), Ordering::Greater);
        // Otherwise equal: an order all the same, always the same one
        assert_eq!(by_name("Ecole", "École"), Ordering::Less);
        assert_eq!(city_key("L'Union"), city_key("L UNION"));
    }

    #[test]
    fn cities() {
        assert_eq!(without_cedex("TOULOUSE CEDEX 9"), "TOULOUSE");
        assert_eq!(without_cedex("Toulouse  cedex"), "Toulouse");
        assert_eq!(without_cedex("Cedexville"), "Cedexville");
        assert_eq!(without_cedex("Bourg Cedexville"), "Bourg Cedexville");
        assert_eq!(without_cedex("Évry é cedex"), "Évry é");
        assert_eq!(
            title_case("SAINT-ORENS-DE-GAMEVILLE"),
            "Saint-Orens-de-Gameville"
        );
        assert_eq!(title_case("l'union"), "L'Union");
        assert_eq!(title_case("LA SALVETAT"), "La Salvetat");
        assert_eq!(title_case("McDonald"), "McDonald");
        assert_eq!(title_case("RUE DU SACRÉ-CŒUR"), "Rue du Sacré-Cœur");
    }

    #[test]
    fn streets() {
        for (from, to) in [
            ("62a boulevard X", "62a Boulevard X"),
            ("12 bis rue X", "12 bis Rue X"),
            ("12 bistrot", "12 Bistrot"),
            ("12 bis", "12 Bis"),
            ("rue X", "Rue X"),
            ("écluse X", "Écluse X"),
            ("12 Rue x", "12 Rue x"),
            ("12", "12"),
            ("12-14 rue X", "12-14 rue X"),
            ("", ""),
        ] {
            assert_eq!(capitalize_street(from), to, "{from}");
        }
        for (from, to) in [
            ("12 Rue X", "Rue X"),
            ("12 B Rue X", "Rue X"),
            ("12bis rue X", "rue X"),
            ("12 TER  Rue X", "Rue X"),
            ("12terrasse X", "12terrasse X"),
            ("Rue du 8 Mai", "Rue du 8 Mai"),
            ("12 B", "B"),
        ] {
            assert_eq!(street_name(from), to, "{from}");
        }
    }
}
