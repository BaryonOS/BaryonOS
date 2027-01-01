//! A name or a label that a person looks for by typing. Capitals do not count, in any letter
//! set, and the last form of a Greek sigma is the same letter. An accent does count.

fn small(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|sign| if sign == 'ς' { 'σ' } else { sign })
}

pub fn starts_with(text: &str, term: &str) -> bool {
    let mut text = small(text);
    small(term).all(|sign| text.next() == Some(sign))
}

pub fn contains(text: &str, term: &str) -> bool {
    text.char_indices()
        .any(|(at, _)| starts_with(&text[at..], term))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capitals_do_not_count_in_any_letter_set() {
        for (text, term) in [
            ("École", "éc"),
            ("La Fête", "FÊT"),
            ("Вмъкване на ред", "РЕД"),
            ("Ένθεση γραμμής", "ΓΡΑΜΜΉΣ"),
            ("ΓΡΑΜΜΉΣ", "γραμμής"),
            ("Budget", "DGE"),
        ] {
            assert!(contains(text, term), "{text} {term}");
        }
        assert!(starts_with("École", "éc") && !starts_with("L'École", "éc"));
        assert!(!contains("École", "ec") && !contains("Budget", "budgets") && !contains("", "a"));
    }
}
