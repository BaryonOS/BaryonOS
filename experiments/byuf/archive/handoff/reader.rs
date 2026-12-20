#![forbid(unsafe_code)]
// Original, bounded example of a version-aware read-only projection.
use std::collections::BTreeSet;

fn preview(raw: &[u8]) -> Option<String> {
    if raw.len() > 1024 || !raw.ends_with(b"\n") || raw.contains(&b'\r') {
        return None;
    }
    let mut lines = std::str::from_utf8(raw).ok()?.lines();
    if lines.next()? != "work\t1" {
        return None;
    }
    let (mut unit, mut total) = (None, None);
    let mut keys = BTreeSet::new();
    for line in lines {
        let mut fields = line.split('\t');
        let (mode, key, value) = (fields.next()?, fields.next()?, fields.next()?);
        if fields.next().is_some()
            || !keys.insert(key)
            || key.is_empty()
            || !key.bytes().all(|c| c.is_ascii_lowercase())
            || value.is_empty()
            || value.chars().any(char::is_control)
        {
            return None;
        }
        match (mode, key) {
            ("required", "unit") if value == "units" => unit = Some(value),
            ("required", "total") => {
                let n = value.parse::<u32>().ok()?;
                if value != n.to_string() {
                    return None;
                }
                total = Some(n);
            }
            ("optional", "label") => (),
            _ => return None,
        }
    }
    Some(format!("Count: {} {}.\n", total?, unit?))
}

#[test]
fn old_reader() {
    let source = include_bytes!("fields.tsv");
    let expected = include_str!("reading.txt");
    assert_eq!(preview(source).as_deref(), Some(expected));
    let core = "work\t1\nrequired\tunit\tunits\nrequired\ttotal\t26\n";
    assert_eq!(preview(core.as_bytes()).as_deref(), Some(expected));
}

#[test]
fn schema_boundary() {
    let valid = include_str!("fields.tsv");
    for broken in [
        valid.replace("work\t1", "work\t2"),
        valid.replace("optional", "required"),
        valid.replace("units", "kg"),
        valid.replace("required\ttotal\t26\n", ""),
        format!("{valid}required\ttotal\t26\n"),
        format!("{valid}{}", "x".repeat(1025)),
        valid.replace("26", "-1"),
        valid.trim_end().to_owned(),
    ] {
        assert_eq!(preview(broken.as_bytes()), None);
    }
    let mut invalid = valid.as_bytes().to_vec();
    invalid[1] = 255;
    assert_eq!(preview(&invalid), None);
}
