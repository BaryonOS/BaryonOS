//! Host-only consumer of the formula engine, not a native app executable.
mod locale;
use locale::localized;
use nieuw_os_spreadsheet::{Address, Sheet, Value};
use std::io::{self, Write};

fn run() -> Result<(), String> {
    let usage = localized(
        "Usage: sheet-calc --set A1 2 --set B1 '=A1*3' --get B1 [--set ... --get ...]",
        "Gebruik: sheet-calc --set A1 2 --set B1 '=A1*3' --get B1 [--set ... --get ...]",
    );
    let mut args = std::env::args_os().skip(1);
    let mut sheet = Sheet::default();
    let mut output = String::new();
    let mut actions = 0;
    while let Some(action) = args.next() {
        actions += 1;
        if actions > 256 {
            return Err(localized("At most 256 actions.", "Maximaal 256 acties.").into());
        }
        let address_text = args
            .next()
            .and_then(|a| a.into_string().ok())
            .ok_or(usage)?;
        let address = Address::parse(&address_text).map_err(|e| {
            format!(
                "{} '{address_text}': {e}",
                localized("Invalid address", "Ongeldig adres")
            )
        })?;
        if action == "--set" {
            let input = args
                .next()
                .and_then(|a| a.into_string().ok())
                .ok_or(usage)?;
            sheet.set(address, &input).map_err(|e| {
                format!(
                    "{}: {e}",
                    localized("Could not set cell", "Cel instellen mislukt")
                )
            })?;
        } else if action == "--get" {
            let failed = localized("Could not recalculate", "Herberekenen mislukt");
            let formatted;
            let (text, rounded) = match sheet.value(address) {
                Ok(Value::Number(number)) => {
                    formatted = number.value.format();
                    (formatted.as_str(), number.rounded)
                }
                Ok(Value::Text(text)) => (text, false),
                Ok(Value::Empty) => {
                    let cell = localized("Cell", "Cel");
                    let missing = localized("referenced cell is missing", "verwezen cel ontbreekt");
                    return Err(format!("{failed}: {cell} {address}: {missing}"));
                }
                Err(error) => return Err(format!("{failed}: {error}")),
            };
            output
                .try_reserve(text.len() + 16)
                .map_err(|_| localized("Out of memory.", "Onvoldoende geheugen."))?;
            output.push_str(text);
            if rounded {
                output.push_str(" [afgerond]");
            }
            output.push('\n');
        } else {
            return Err(usage.into());
        }
    }
    if output.is_empty() {
        return Err(usage.into());
    }
    io::stdout()
        .lock()
        .write_all(output.as_bytes())
        .map_err(|e| {
            format!(
                "{}: {e}",
                localized("Could not write result", "Resultaat schrijven mislukt")
            )
        })
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
