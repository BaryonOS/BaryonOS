//! English is the default. Each supported locale supplies every key at compile time.
//! Internal API names, search aliases, user content and stored file names are not translated.
macro_rules! catalog {
    ($($key:ident: $en:literal, $nl:literal;)*) => {
        pub struct Labels { $(pub $key: &'static str,)* }
        pub const ENGLISH: Labels = Labels { $($key:$en,)* };
        pub const DUTCH: Labels = Labels { $($key:$nl,)* };
    }
}

catalog! {
    calc_empty: "Enter a calculation.", "Voer een berekening in.";
    calc_syntax: "Check the calculation.", "Controleer de berekening.";
    calc_zero: "Cannot divide by zero.", "Delen door nul kan niet.";
    calc_range: "Out of range. Up to 10 digits before the decimal point.", "Getal buiten bereik: maximaal 10 gehele cijfers.";
    calc_too_long: "Maximum 256 characters. Your input is kept.", "Maximaal 256 tekens. Je invoer blijft behouden.";
    calc_nesting: "At most 32 levels. Input preserved.", "Maximaal 32 niveaus. Je invoer blijft behouden.";
    calc_invalid: "Use digits, + - * / ( ), and a comma or dot.", "Gebruik cijfers, + - * / ( ) en een komma of punt.";
    calc_limit: "Maximum 256 characters.", "Maximaal 256 tekens.";
    calc_lost: "Input connection lost.", "Invoerverbinding verbroken.";
    calc_paste: "Paste numbers and + - * / ( ) only.", "Plak alleen getallen en + - * / ( ).";
    calc_digits: "Max. 10 digits before the decimal point.", "Maximaal 10 cijfers voor de komma.";
    calc_depth: "At most 32 nested levels.", "Maximaal 32 niveaus.";
    calc_character: "This character is not allowed here.", "Dit teken kan hier niet.";
    previous_result: "Previous result", "Vorig resultaat";
    delete: "Del", "Wis";
    copy_hint: "Ctrl+C to copy the result", "Resultaat: Ctrl+C om te kopiëren";
    select_hint: "Select result · Ctrl+R", "Klik resultaat of Ctrl+R: selecteren";
    rounded: "Rounded to 9 decimal places.", "Afgerond op 9 decimalen.";
    next: "Down for next or current input", "Omlaag: volgende of huidige invoer";
    previous: "Up for previous calculation", "Omhoog: eerdere berekening";
    undo: "Undo · Ctrl+Z", "Ctrl+Z: ongedaan";
    redo: "Redo · Ctrl+Y", "Ctrl+Y: opnieuw";
    undo_redo: "Ctrl+Z Undo · Ctrl+Y Redo", "Ctrl+Z: ongedaan | Ctrl+Y: opnieuw";
    clipboard_copied: "Text copied.", "Tekst gekopieerd.";
    clipboard_empty: "Clipboard is empty.", "Het klembord is leeg.";
    clipboard_selection: "Select text first.", "Selecteer eerst tekst.";
    clipboard_too_long: "Selection too large for the clipboard.", "Selectie te groot voor het klembord.";
    clipboard_unavailable: "Copy or paste failed. Try again.", "Probeer opnieuw te kopiëren of plakken.";
}

#[cfg(feature = "locale-nl")]
pub use DUTCH as UI;
#[cfg(not(feature = "locale-nl"))]
pub use ENGLISH as UI;
