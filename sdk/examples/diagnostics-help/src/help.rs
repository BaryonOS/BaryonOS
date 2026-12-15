//! Offline Dutch and English help, compiled into the app: no network, file or service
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

pub const ENGLISH_TOPICS: &[Topic] = &[
    Topic {
        title: "Welcome to Baryon OS",
        lines: &[
            "Find help here and check diagnostic messages.",
            "Help is stored on this device and works without an",
            "internet connection.",
            "",
            "Choose a topic with the arrow keys and press",
            "Enter to open it. Press Esc to return to the list.",
            "Press Tab to move to the next tab.",
        ],
    },
    Topic {
        title: "Windows and keys",
        lines: &[
            "Press F6 to move focus to the",
            "next window. Only the focused window",
            "receives keystrokes.",
            "",
            "In this app:",
            "  Up and Down arrows: choose topic or line",
            "  Page Up and Page Down: a screen ahead or back",
            "  Enter or space: open topic",
            "  Esc: back to the list",
            "  Tab: Help, Diagnostics and System",
            "  Shift+Tab: previous tab",
            "",
            "System shows the dimensions of the work area",
            "and this window in pixels, plus the scale.",
            "The kernel ABI is the version of the interface",
            "that the app uses to communicate with the kernel.",
        ],
    },
    Topic {
        title: "Permissions and privacy",
        lines: &[
            "An app only gets the permissions you grant it.",
            "Installing an app gives it no access to your",
            "files, the network or admin features.",
            "",
            "This app itself has no access to your files,",
            "the network or devices. The app sees",
            "diagnostic information only if the system",
            "assigns it a redacted diagnostic source.",
        ],
    },
    Topic {
        title: "Reading diagnostics",
        lines: &[
            "The Diagnostics tab shows messages from the",
            "system log, if that source has been assigned.",
            "",
            "Severity of a message:",
            "  Info: normal event",
            "  Warning: something needs attention",
            "  Error: an operation failed",
            "  Critical: a component has stopped",
            "",
            "Redacted means privacy-sensitive details, such as",
            "process and program data, are hidden.",
            "Older messages may have been overwritten;",
            "the app says so when that happens.",
        ],
    },
    Topic {
        title: "Reporting a problem",
        lines: &[
            "Describe what you did and what you expected.",
            "A diagnostics export contains only the",
            "redacted messages: no process identity,",
            "program hash or error context.",
            "",
            "You cannot save an export to a file yet.",
        ],
    },
];

const _: () = assert!(TOPICS.len() == ENGLISH_TOPICS.len());
