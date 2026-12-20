//! Host-only conversion consumer, not native save authorization.
use nieuw_os_document_export::{export, MAX_INPUT_BYTES, MAX_OUTPUT_BYTES};
use std::io::{self, Read, Write};

fn localized(english: &'static str, dutch: &'static str) -> &'static str {
    if cfg!(feature = "locale-nl") {
        dutch
    } else {
        english
    }
}

fn run() -> Result<(), String> {
    if std::env::args_os().len() != 1 {
        return Err(localized(
            "Usage: text-docx < text.txt > document.docx",
            "Gebruik: text-docx < tekst.txt > document.docx",
        )
        .into());
    }
    let mut input = Vec::new();
    input
        .try_reserve_exact(MAX_INPUT_BYTES + 1)
        .map_err(|_| localized("Not enough memory.", "Onvoldoende geheugen."))?;
    io::stdin()
        .lock()
        .take((MAX_INPUT_BYTES + 1) as u64)
        .read_to_end(&mut input)
        .map_err(|error| {
            format!(
                "{}: {error}",
                localized("Could not read the text", "Tekst lezen mislukt")
            )
        })?;
    let document = export(&input, MAX_OUTPUT_BYTES).map_err(|error| {
        format!(
            "{}: {error:?}",
            localized(
                "Could not export the DOCX document",
                "DOCX exporteren mislukt"
            )
        )
    })?;
    let mut out = io::stdout().lock();
    // Explicit flush: the exit-time flush of the line buffer ignores errors.
    out.write_all(&document)
        .and_then(|()| out.flush())
        .map_err(|error| {
            format!(
                "{}: {error}",
                localized(
                    "Could not write the DOCX document",
                    "DOCX schrijven mislukt"
                )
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
