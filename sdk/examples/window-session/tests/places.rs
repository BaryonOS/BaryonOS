//! Names of places and the search, with the real language file. One test, because the
//! language holds for the whole program.
use nieuw_os_graphics::{probe, text::labels};
use nieuw_os_settings_core::{zones, Zone};
use nieuw_os_window_session::places::{suggestions, Names};

#[test]
fn a_place_is_found_by_town_country_and_part_of_a_word_in_every_language() {
    // Without the language file the names of the database remain.
    let bare = Names::open();
    assert_eq!(bare.place(Zone::Central), Some("Berlin"));
    assert_eq!(bare.country(Zone::Central), Some("DE"));

    probe::in_every_language(|tag| {
        let names = Names::open();
        let find = |query: &str| -> Vec<_> {
            let id = |zone: Zone| zones::name(zone.number()).unwrap();
            names
                .find(query)
                .map(|hit| (id(hit.zone), hit.town))
                .collect()
        };
        let first = |query: &str| find(query).first().copied();
        for (query, place) in [
            ("amst", "Europe/Amsterdam"),
            ("Netherlands", "Europe/Amsterdam"),
            ("REUNION", "Indian/Reunion"),
            ("new york", "America/New_York"),
            ("york new", "America/New_York"),
            ("Wien", "Europe/Vienna"),
            ("αθηνα", "Europe/Athens"),
            ("София", "Europe/Sofia"),
            ("Russia", "Europe/Moscow"),
            ("australia", "Australia/Sydney"),
            ("Niger", "Africa/Niamey"),
            // The country before a place of which the name only starts so.
            ("India", "Asia/Kolkata"),
            ("Georgia", "Asia/Tbilisi"),
            ("Spain", "Europe/Madrid"),
            ("Paris France", "Europe/Paris"),
            ("france par", "Europe/Paris"),
            ("ndjamena", "Africa/Ndjamena"),
            ("St Johns", "America/St_Johns"),
            ("ivoire", "Africa/Abidjan"),
            // The accent as a character of its own.
            ("Re\u{301}union", "Indian/Reunion"),
        ] {
            assert_eq!(first(query), Some((place, None)), "{query} in {tag}");
        }
        for town in ["rotterdam", "krakow", "Lodz", "iasi"] {
            assert!(first(town).unwrap().1.is_some(), "{town} in {tag}");
        }
        assert_eq!(find("Rotterdam"), [("Europe/Amsterdam", Some("Rotterdam"))]);
        assert_eq!(find("mun").iter().filter(|hit| hit.1.is_some()).count(), 1);
        assert_eq!(
            find("eindhoven neth"),
            [("Europe/Amsterdam", Some("Eindhoven"))]
        );
        assert_eq!(first("Porto"), Some(("Europe/Lisbon", Some("Porto"))));
        for nothing in ["", "  ", "-", "'", "zzz", "msterdam"] {
            assert_eq!(find(nothing), [], "{nothing} in {tag}");
        }
        // A place is not listed twice, and its own name in this language finds it.
        for zone in (2..=zones::COUNT as u16).filter_map(Zone::from_number) {
            let name = names.place(zone).unwrap();
            let hits = names
                .find(name)
                .filter(|hit| hit.zone == zone && hit.town.is_none());
            assert_eq!(hits.count(), 1, "{name} in {tag}");
        }
        assert_eq!(names.place(Zone::None), None);
        assert_eq!(suggestions(tag).count() == 0, tag == "en", "{tag}");
        if tag == "da" {
            assert_eq!(first("Faeroerne"), Some(("Atlantic/Faroe", None)));
        }
        if tag == "nl" {
            let vienna = names.find("Wien").next().unwrap().zone;
            assert_eq!(names.place(vienna), Some("Wenen"));
            assert_eq!(names.country(vienna), Some("Oostenrijk"));
            let reunion = names.find("reunion").next().unwrap().zone;
            assert_eq!(names.country(reunion), None);
            let offered: Vec<_> = suggestions(tag)
                .filter_map(|zone| names.place(zone))
                .collect();
            assert_eq!(offered, ["Amsterdam", "Brussel", "Paramaribo"]);
        }
    });
    assert_eq!(labels::languages().count(), 24);
}
