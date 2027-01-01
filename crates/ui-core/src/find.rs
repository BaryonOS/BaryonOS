//! A name or a label that a person looks for by typing. Capitals do not count, in any letter
//! set, and the last form of a Greek sigma is the same letter. An accent does count.

fn small(letter: char) -> impl Iterator<Item = char> {
    letter
        .to_lowercase()
        .map(|sign| if sign == 'ς' { 'σ' } else { sign })
}

pub fn starts_with(text: &str, term: &str) -> bool {
    let mut term = term.chars().flat_map(small).peekable();
    for letter in text.chars() {
        // A prefix can end between letters, never halfway through a lowercase expansion.
        if term.peek().is_none() {
            return true;
        }
        if !small(letter).all(|sign| term.next() == Some(sign)) {
            return false;
        }
    }
    term.next().is_none()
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
        assert!(!starts_with("İzmir", "i"));
        assert!(!contains("AİB", "ai"));
        assert!(starts_with("İzmir", "i\u{307}z"));
    }
}
