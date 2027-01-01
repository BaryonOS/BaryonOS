//! The places that a person can choose for the clock: their names and the search.
//! The system never looks up where it is. The names come from `ui/locales/places.tsv`
//! through the language file; without that file they are the names of the database.
use nieuw_os_graphics::{
    language::{message_list, MessageList, Words},
    text::{labels, Font, Size, Weight},
};
use nieuw_os_settings_core::{zones, Zone};

const LIST: MessageList = message_list(&zones::NAMES);

/// The towns of `TOWNS` come after the places that start in the same way, but Porto before
/// Porto Velho: a whole name after the last place of a country with that name.
const WHOLE_RANK: u8 = 3;
const TOWN_RANK: u8 = 5;

/// Towns that people look for and that share the time of a place in the table. Two
/// spellings of one town have a stroke between them.
#[rustfmt::skip]
const TOWNS: [(&str, &[&str]); 26] = [
    ("Europe/Amsterdam", &["Rotterdam", "The Hague/Den Haag", "Utrecht", "Eindhoven", "Groningen", "Maastricht"]),
    ("Europe/Brussels", &["Antwerp/Antwerpen", "Ghent/Gent", "Bruges", "Liège"]),
    ("Europe/Berlin", &["Munich/München", "Hamburg", "Cologne/Köln", "Frankfurt", "Stuttgart", "Leipzig"]),
    ("Europe/Paris", &["Lyon", "Marseille", "Lille", "Nantes", "Bordeaux", "Toulouse", "Strasbourg"]),
    ("Europe/Rome", &["Milan/Milano", "Naples/Napoli", "Turin", "Florence", "Venice"]),
    ("Europe/Madrid", &["Barcelona", "Valencia", "Seville/Sevilla", "Bilbao"]),
    ("Europe/Lisbon", &["Porto", "Braga", "Faro"]),
    ("Europe/Warsaw", &["Kraków", "Gdańsk", "Wrocław", "Poznań", "Łódź"]),
    ("Europe/Vienna", &["Graz", "Salzburg", "Linz"]),
    ("Europe/Zurich", &["Geneva/Genève", "Basel", "Bern"]),
    ("Europe/Prague", &["Brno", "Ostrava"]),
    ("Europe/Stockholm", &["Gothenburg/Göteborg", "Malmö"]),
    ("Europe/Copenhagen", &["Aarhus", "Odense"]),
    ("Europe/Helsinki", &["Tampere", "Turku"]),
    ("Europe/Athens", &["Thessaloniki", "Patras"]),
    ("Europe/Bucharest", &["Cluj", "Timișoara", "Iași"]),
    ("Europe/Sofia", &["Plovdiv", "Varna"]),
    ("Europe/Dublin", &["Cork", "Galway", "Limerick"]),
    ("Europe/London", &["Manchester", "Edinburgh", "Glasgow", "Birmingham", "Cardiff", "Belfast"]),
    ("America/New_York", &["Boston", "Washington", "Miami", "Philadelphia", "Atlanta"]),
    ("America/Los_Angeles", &["San Francisco", "Seattle", "San Diego", "Las Vegas"]),
    ("America/Chicago", &["Houston", "Dallas", "New Orleans"]),
    ("Asia/Kolkata", &["Delhi", "Mumbai", "Bangalore", "Chennai"]),
    ("Asia/Shanghai", &["Beijing", "Shenzhen"]),
    ("Asia/Tokyo", &["Osaka", "Kyoto"]),
    ("Australia/Sydney", &["Canberra"]),
];

/// A place that answers a search. `town` is the name that was found when it is not the
/// place itself: then say that it has the same time as the place.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Hit {
    pub zone: Zone,
    pub town: Option<&'static str>,
}

/// The names in one language. Opening them checks some kilobytes: keep them while a page
/// needs them, and open them again after a change of the language.
#[derive(Clone, Copy)]
pub struct Names {
    shown: Option<Words<'static>>,
    english: Option<Words<'static>>,
    local: Option<Words<'static>>,
}

impl Names {
    /// The names in the language of the screen.
    pub fn open() -> Self {
        let read = |tag| labels::place_names(tag, LIST);
        Self {
            shown: read(labels::UI.language_tag()),
            english: read("en"),
            local: read("local"),
        }
    }
    /// The name of a place, such as Vienna. `None` without a choice.
    pub fn place(&self, zone: Zone) -> Option<&'static str> {
        let index = usize::from(zone.number()).checked_sub(1)?;
        let known = || zones::name(zone.number())?.rsplit('/').next();
        text(self.shown.or(self.english), index).or_else(known)
    }
    /// The name of its country, or `None` when that says nothing more, as for Singapore.
    pub fn country(&self, zone: Zone) -> Option<&'static str> {
        let country = zones::country(zone.number())?;
        let index = zones::COUNT + usize::from(country);
        let known = || zones::country_entry(country).map(|(code, _)| code);
        let name = text(self.shown.or(self.english), index).or_else(known)?;
        (Some(name) != self.place(zone)).then_some(name)
    }
    /// Every word of `query` must start a word of the town or its country. A whole name comes
    /// first, of a place, then of a country and then of another town, so that India comes
    /// before Indianapolis. In a country its main place comes first.
    pub fn find<'a>(&'a self, query: &'a str) -> impl Iterator<Item = Hit> + 'a {
        // Rank 0 is no hit; a query without a letter has none.
        let asked = words(query).next().is_some();
        let ranks: [u8; zones::COUNT] = core::array::from_fn(|index| {
            let zone = Zone::from_number(index as u16 + 1).filter(|_| asked);
            zone.and_then(|zone| self.rank(zone, query)).unwrap_or(0)
        });
        (1..=TOWN_RANK + 2).flat_map(move |rank| {
            let places = (1..).zip(ranks).filter(move |(_, found)| *found == rank);
            let places = places.filter_map(|(place, _)| Zone::from_number(place));
            let whole = rank == WHOLE_RANK;
            let towns = (whole || rank == TOWN_RANK).then(|| self.towns(query, whole));
            let towns = towns.into_iter().flatten();
            places.map(|zone| Hit { zone, town: None }).chain(towns)
        })
    }
    /// How well a place answers, 1 for best; `TOWN_RANK` is for the other towns.
    fn rank(&self, zone: Zone, query: &str) -> Option<u8> {
        let place = self.all(usize::from(zone.number()) - 1);
        let country = zones::country(zone.number());
        let land = country.map_or([None; 3], |land| self.all(zones::COUNT + usize::from(land)));
        let entry = country.and_then(zones::country_entry);
        let other = u8::from(entry.map(|(_, main)| main) != Some(zone.number()));
        let any = |names: [Option<&str>; 3], test: fn(&str, &str) -> bool| {
            names.into_iter().flatten().any(|name| test(name, query))
        };
        if any(place, same) {
            Some(1)
        } else if any(land, same) {
            Some(2 + other)
        } else if any(place, starts) {
            Some(4)
        } else {
            let mut names = place.into_iter().chain(land).flatten();
            let known = words(query).all(|word| names.clone().any(|name| starts(name, word)));
            (names.next().is_some() && known).then_some(TOWN_RANK + 1 + other)
        }
    }
    /// The other towns, each once, by the spelling that was found: those with this `whole`
    /// name, or the rest.
    fn towns<'a>(&'a self, query: &'a str, whole: bool) -> impl Iterator<Item = Hit> + 'a {
        TOWNS.iter().flat_map(move |(name, towns)| {
            let zone = number(name);
            let country = zone.and_then(|zone| zones::country(zone.number()));
            let land = country.map_or([None; 3], |land| self.all(zones::COUNT + usize::from(land)));
            towns.iter().filter_map(move |town| {
                let is_land = |word| land.into_iter().flatten().any(|name| starts(name, word));
                let found = |town: &&str| {
                    words(query).any(|word| starts(town, word))
                        && words(query).all(|word| starts(town, word) || is_land(word))
                };
                let is_whole = town.split('/').any(|town| same(town, query));
                let town = Some(town.split('/').find(found).filter(|_| is_whole == whole)?);
                Some(Hit { zone: zone?, town })
            })
        })
    }
    /// A name in the language of the screen, in English and as people there say it.
    fn all(&self, index: usize) -> [Option<&'static str>; 3] {
        let mut all = [self.shown, self.english, self.local].map(|names| text(names, index));
        if self.english.is_none() {
            // Without the language file a place can still be found.
            all[1] = zones::name(index as u16 + 1).and_then(|name| name.rsplit('/').next());
        }
        all
    }
}

/// Places to offer at the first start, because of the language: the main place of every
/// country where it is an official or common language. A language is not a place, so
/// nothing of this may be chosen without the person. English gives none.
pub fn suggestions(language: &str) -> impl Iterator<Item = Zone> {
    let countries: &[&str] = match language {
        "nl" => &["NL", "BE", "SR"],
        "de" => &["DE", "AT", "CH"],
        "fr" => &["FR", "BE", "CH"],
        "sv" => &["SE", "FI"],
        "el" => &["GR", "CY"],
        "bg" => &["BG"],
        "cs" => &["CZ"],
        "da" => &["DK"],
        "es" => &["ES"],
        "et" => &["EE"],
        "fi" => &["FI"],
        "ga" => &["IE"],
        "hr" => &["HR"],
        "hu" => &["HU"],
        "it" => &["IT", "CH"],
        "lt" => &["LT"],
        "lv" => &["LV"],
        "mt" => &["MT"],
        "pl" => &["PL"],
        "pt" => &["PT", "BR"],
        "ro" => &["RO", "MD"],
        "sk" => &["SK"],
        "sl" => &["SI"],
        _ => &[],
    };
    countries.iter().filter_map(|code| {
        let mut all = (0..zones::COUNTRIES as u8).filter_map(zones::country_entry);
        Zone::from_number(all.find(|(known, _)| known == code)?.1)
    })
}

/// Languages of countries that `suggestions` does not name for them.
const ALSO: [(&str, &str); 14] = [
    ("AU", "en"),
    ("CA", "en"),
    ("CA", "fr"),
    ("GB", "en"),
    ("IE", "en"),
    ("LI", "de"),
    ("LU", "de"),
    ("LU", "fr"),
    ("MC", "fr"),
    ("MT", "en"),
    ("NZ", "en"),
    ("SM", "it"),
    ("US", "en"),
    ("VA", "it"),
];
/// Whether people in the country of `zone` commonly use this language, to offer it.
pub fn spoken(zone: Zone, language: &str) -> bool {
    let Some(country) = zones::country(zone.number()) else {
        return false;
    };
    let code = zones::country_entry(country).map(|(code, _)| code);
    suggestions(language).any(|place| zones::country(place.number()) == Some(country))
        || (ALSO.iter()).any(|(land, tongue)| Some(*land) == code && *tongue == language)
}

fn text(names: Option<Words<'static>>, index: usize) -> Option<&'static str> {
    names?.get(index)
}
/// The code of the country of a place, such as NL.
pub fn country_code(zone: Zone) -> Option<&'static str> {
    zones::country_entry(zones::country(zone.number())?).map(|(code, _)| code)
}
fn number(name: &str) -> Option<Zone> {
    let mut all = 1..=zones::COUNT as u16;
    Zone::from_number(all.find(|place| zones::name(*place) == Some(name))?)
}
fn words(text: &str) -> impl Iterator<Item = &str> + Clone {
    text.split(|c: char| !c.is_alphanumeric() && !mark(c))
        .filter(|word| word.contains(char::is_alphanumeric))
}
fn starts(name: &str, query: &str) -> bool {
    let begins = |word: &str, asked: &str| {
        let mut rest = plain(word);
        plain(asked).all(|c| rest.next() == Some(c))
    };
    words(query).all(|asked| {
        words(name).any(|word| {
            // Ivoire is found in d’Ivoire, and Johns in John’s.
            begins(word, asked)
                || word
                    .split_once(APOSTROPHES)
                    .is_some_and(|(_, rest)| begins(rest, asked))
        })
    })
}
fn same(name: &str, query: &str) -> bool {
    words(name).flat_map(plain).eq(words(query).flat_map(plain))
}
/// Without capitals and accents.
pub fn plain(word: &str) -> impl Iterator<Item = char> + '_ {
    let double = |c| match c {
        'ß' => ['s', 's'],
        'æ' => ['a', 'e'],
        _ => [c, '\0'],
    };
    let letters = word.chars().flat_map(char::to_lowercase).flat_map(double);
    letters.filter(|c| !(*c == '\0' || mark(*c))).map(base)
}
/// A letter that the letters of the screen can draw: Polish ł is l beside Greek.
pub fn drawn(letter: char) -> char {
    if Font::new(Size::Body, Weight::Regular, false).supports(letter) {
        return letter;
    }
    let small = base(letter.to_lowercase().next().unwrap_or(letter));
    if letter.is_uppercase() {
        small.to_uppercase().next().unwrap_or(small)
    } else {
        small
    }
}
const APOSTROPHES: [char; 3] = ['\'', '‘', '’'];
/// An apostrophe, or an accent that was typed as a character of its own.
fn mark(c: char) -> bool {
    APOSTROPHES.contains(&c) || ('\u{300}'..='\u{36f}').contains(&c)
}
/// The accented letters in the names of `ui/locales/places.tsv` and `TOWNS`.
fn base(letter: char) -> char {
    match letter {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ġ' | 'ģ' => 'g',
        'ħ' => 'h',
        'í' | 'î' | 'ï' | 'ī' | 'ı' => 'i',
        'ķ' => 'k',
        'ļ' | 'ľ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ó' | 'ô' | 'õ' | 'ö' | 'ő' | 'ø' => 'o',
        'ř' => 'r',
        'ś' | 'š' | 'ș' => 's',
        'ť' | 'ț' => 't',
        'ù' | 'ú' | 'ü' | 'ū' | 'ů' | 'ų' => 'u',
        'ý' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        'ά' => 'α',
        'έ' => 'ε',
        'ή' => 'η',
        'ΐ' | 'ί' | 'ϊ' => 'ι',
        'ό' => 'ο',
        'ς' => 'σ',
        'ϋ' | 'ύ' => 'υ',
        'ώ' => 'ω',
        'й' => 'и',
        _ => letter,
    }
}

/// Every letter file has these, so a town is readable beside Greek and Cyrillic too.
#[test]
fn every_town_can_be_written_without_accents() {
    let towns = TOWNS.iter().flat_map(|(_, towns)| *towns);
    for letter in towns.flat_map(|town| town.chars()) {
        let small = letter.to_lowercase().next().unwrap();
        assert!(base(small).is_ascii(), "{letter}");
    }
}
