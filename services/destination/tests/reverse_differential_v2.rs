//! Reverse differential for catalog v2 (S09-CATALOG-V2 §8, R3 extended to
//! v2): reads the crafted images that `tests/test_volume_destination_disk.py`
//! (`ReverseDifferentialV2`) writes into `$DEST_REVERSE_IN/v2`, each with the
//! independent oracle's verdict in `<name>.expect`, applies the host v2 mount
//! rule `catalog::v2::mount_rule` and requires the same verdict (state,
//! version, header, records and, for v2, the metadata and owner tables).
//! Without the variable the test reads nothing and passes; the oracle-side
//! corpus test always runs.
mod common;

use common::hex;
use destination_core::catalog::v2::{self, Mount, Valid};
use destination_core::catalog::{Catalog, AREA_SECTORS};
use destination_core::SECTOR;
use std::{fmt::Write as _, fs, path::Path};

/// The oracle's v2 verdict format (`mount_v2` in tools/destination_disk.py).
fn verdict(image: &[[u8; SECTOR]]) -> String {
    let area: Option<&[[u8; SECTOR]; AREA_SECTORS]> = image
        .get(..AREA_SECTORS)
        .map(|area| area.try_into().unwrap());
    let state = match v2::mount_rule(area, image.len() as u64) {
        Mount::Mounted(selection) => selection.copy,
        Mount::Blank => return "state=blank\n".into(),
        Mount::Corrupt => return "state=corrupt\n".into(),
        Mount::Failed => return "state=failed\n".into(),
    };
    let (version, c, attributes): (u8, &Catalog, _) = match &state {
        Valid::V1(catalog) => (1, catalog, None),
        Valid::V2(copy) => (2, &copy.catalog, Some(&copy.attributes)),
    };
    let mut out = format!(
        "state=mounted\nversion={version}\nid={}\nsequence={}\nnext_entry={}\nnext_free={}\nformatted={}\n",
        hex(&c.id),
        c.sequence,
        c.next_entry,
        c.next_free,
        c.formatted
    );
    for r in c.entries() {
        let _ = writeln!(
            out,
            "record={},{},{},{},{},{}",
            r.id,
            r.first,
            r.length,
            r.trailer,
            r.sealed_sequence,
            hex(&r.label[..r.label_length as usize])
        );
    }
    for a in attributes.iter().flat_map(|table| &table[..c.count]) {
        let _ = writeln!(
            out,
            "meta={},{},{},{},{}",
            a.backup_time,
            a.verified_sequence,
            a.time_source,
            u8::from(a.deleting),
            hex(&a.owner)
        );
    }
    out
}

#[test]
fn oracle_crafted_v2_images_mount_with_the_oracle_verdict() {
    let Some(dir) = std::env::var_os("DEST_REVERSE_IN") else {
        return;
    };
    let dir = Path::new(&dir).join("v2");
    let paths: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    let mut names: Vec<_> = paths
        .iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "expect"))
        .collect();
    names.sort();
    // An image without a verdict would otherwise shrink the corpus unnoticed.
    let images = paths
        .iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "img"))
        .count();
    assert_eq!(
        images,
        names.len(),
        "images without a matching .expect file"
    );
    let (mut mounted, mut refused, mut mismatches) = (0, 0, Vec::new());
    for expect_path in names {
        let expect = fs::read_to_string(expect_path).unwrap();
        let bytes = fs::read(expect_path.with_extension("img")).unwrap();
        let (sectors, rest) = bytes.as_chunks::<SECTOR>();
        assert!(rest.is_empty(), "image is not a whole number of sectors");
        let got = verdict(sectors);
        if got.starts_with("state=mounted") {
            mounted += 1;
        } else {
            refused += 1;
        }
        if got != expect {
            mismatches.push(format!(
                "{}:\n  oracle: {expect:?}\n  core:   {got:?}",
                expect_path.display()
            ));
        }
    }
    assert!(
        mounted + refused >= 100,
        "only {} images",
        mounted + refused
    );
    assert!(
        mounted > 0 && refused > 0,
        "{mounted} mounted, {refused} refused"
    );
    assert!(
        mismatches.is_empty(),
        "{} disagreements:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}
