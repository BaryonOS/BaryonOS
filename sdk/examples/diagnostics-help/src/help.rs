//! Offline Dutch help, compiled into the app: no network, file or service
//! access is needed to read it. Lines are pre-wrapped for the body font.

pub struct Topic {
    pub title: &'static str,
    pub lines: &'static [&'static str],
}

pub const TOPICS: &[Topic] = &[
    Topic {
        title: "Welkom bij Baryon OS",
        lines: &[
            "Deze app geeft hulp en toont diagnose-informatie.",
            "Alle hulpteksten staan op dit apparaat. Je hebt geen",
            "internetverbinding nodig om ze te lezen.",
            "",
            "Kies een onderwerp met de pijltoetsen en druk op",
            "Enter om het te openen. Met Esc ga je terug naar de lijst.",
            "Met Tab ga je naar het volgende tabblad.",
        ],
    },
    Topic {
        title: "Vensters en toetsen",
        lines: &[
            "In deze versie verplaats je met F6 de focus naar het",
            "volgende venster. Toetsen gaan alleen naar het venster",
            "dat de focus heeft.",
            "",
            "In deze app:",
            "  Pijl omhoog en omlaag: onderwerp of regel kiezen",
            "  Page Up en Page Down: een scherm verder of terug",
            "  Enter of spatie: onderwerp openen",
            "  Esc: terug naar de lijst",
            "  Tab: Hulp, Diagnose en Systeem",
            "  Shift+Tab: vorig tabblad",
            "",
            "Systeem toont de afmetingen van het werkvlak",
            "en dit venster in pixels, plus de schaal.",
            "Kernel-ABI is de versie van de interface",
            "waarmee de app met de kernel communiceert.",
        ],
    },
    Topic {
        title: "Rechten en privacy",
        lines: &[
            "Een app krijgt alleen de rechten die je toekent.",
            "Installeren geeft een app geen toegang tot je",
            "bestanden, het netwerk of beheerfuncties.",
            "",
            "Deze app heeft zelf geen toegang tot je bestanden,",
            "het netwerk of apparaten. Diagnose-informatie ziet",
            "de app alleen als het systeem een afgeschermde",
            "diagnosebron toekent.",
        ],
    },
    Topic {
        title: "Diagnose lezen",
        lines: &[
            "Het tabblad Diagnose toont meldingen uit het",
            "systeemlogboek, als die bron is toegekend.",
            "",
            "Ernst van een melding:",
            "  Info: normale gebeurtenis",
            "  Waarschuwing: iets vraagt aandacht",
            "  Fout: een bewerking is mislukt",
            "  Kritiek: een onderdeel is gestopt",
            "",
            "Afgeschermd betekent dat privacygevoelige details,",
            "zoals proces- en programmagegevens, zijn weggelaten.",
            "Oudere meldingen kunnen al zijn overschreven; de app",
            "zegt het als dat zo is.",
        ],
    },
    Topic {
        title: "Een probleem melden",
        lines: &[
            "Beschrijf wat je deed en wat je verwachtte.",
            "Een export van de diagnose bevat alleen de",
            "afgeschermde meldingen: geen procesidentiteit,",
            "programma-hash of foutcontext.",
            "",
            "Exporteren naar een bestand vraagt een opslaglocatie",
            "die jij kiest. Die keuze is in deze versie nog niet",
            "beschikbaar; de app zegt dat dan ook.",
        ],
    },
];
