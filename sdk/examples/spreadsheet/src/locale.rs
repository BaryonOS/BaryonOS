pub(super) fn localized(english: &'static str, dutch: &'static str) -> &'static str {
    if cfg!(feature = "locale-nl") {
        dutch
    } else {
        english
    }
}
