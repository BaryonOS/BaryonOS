//! Host-only file interoperability consumer, not a native Baryon OS executable.
use std::io::{self, Read, Write};

use nieuw_os_table_editor::{Limits, Table};

fn localized(english: &'static str, dutch: &'static str) -> &'static str {
    if cfg!(feature = "locale-nl") {
        dutch
    } else {
        english
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|value| {
            value.into_string().map_err(|_| {
                localized(
                    "The argument is not valid UTF-8.",
                    "Argument is geen geldige UTF-8-tekst.",
                )
                .to_string()
            })
        })
        .collect::<Result<_, _>>()?;
    if !args.len().is_multiple_of(4) || args.chunks(4).any(|edit| edit[0] != "--set") {
        return Err(localized(
            "Usage: table-csv [--set ROW COLUMN TEXT]... Indices start at 1.",
            "Gebruik: table-csv [--set RIJ KOLOM TEKST]...; indices beginnen bij 1.",
        )
        .into());
    }
    let limits = Limits::default();
    let mut input = Vec::new();
    io::stdin()
        .lock()
        .take((limits.input_bytes + 1) as u64)
        .read_to_end(&mut input)
        .map_err(|error| {
            format!(
                "{}: {error}",
                localized("Could not read CSV", "CSV lezen mislukt")
            )
        })?;
    let mut table = Table::import(&input, limits).map_err(|error| {
        format!(
            "{}: {error:?}",
            localized("Could not import CSV", "CSV import mislukt")
        )
    })?;
    for edit in args.chunks(4) {
        let index = |value: &str| {
            value
                .parse::<usize>()
                .ok()
                .and_then(|index| index.checked_sub(1))
                .ok_or_else(|| {
                    localized(
                        "Row and column must be positive integers.",
                        "Rij en kolom moeten positieve gehele getallen zijn.",
                    )
                    .to_string()
                })
        };
        table
            .set_cell(index(&edit[1])?, index(&edit[2])?, &edit[3])
            .map_err(|error| {
                format!(
                    "{}: {error:?}",
                    localized("Could not edit cell", "Cel bewerken mislukt")
                )
            })?;
    }
    let output = table.export().map_err(|error| {
        format!(
            "{}: {error:?}",
            localized("Could not export CSV", "CSV export mislukt")
        )
    })?;
    io::stdout().lock().write_all(&output).map_err(|error| {
        format!(
            "{}: {error}",
            localized("Could not write CSV", "CSV schrijven mislukt")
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
