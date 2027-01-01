use crate::aml::{
    AmlError, IntegerSize,
    object::{Object, Package, WrappedObject},
};

const ONES: u64 = !0;

#[allow(clippy::too_many_arguments)] // The AML operands, integer width and resolver are explicit.
pub fn do_match(
    search_package: &Package,
    op_a: &MatchOp,
    operand_a: u64,
    op_b: &MatchOp,
    operand_b: u64,
    start_index: u64,
    integer_size: IntegerSize,
    mut resolve: impl FnMut(&WrappedObject) -> Result<WrappedObject, AmlError>,
) -> Result<u64, AmlError> {
    let Ok(start) = usize::try_from(start_index) else {
        return Ok(ONES);
    };
    let Some(rows) = search_package.get(start..) else {
        return Ok(ONES);
    };
    for (idx, row) in rows.iter().enumerate() {
        let row = resolve(row)?;
        let row = row.try_read()?;
        match &*row {
            Object::String(text) if text.is_empty() => continue,
            Object::Buffer(bytes) if bytes.is_empty() => continue,
            Object::Integer(_) | Object::String(_) | Object::Buffer(_) => {}
            _ => continue,
        }
        let Ok(v) = row.to_integer_implicit(integer_size) else {
            continue;
        };

        if match_comparison(v, op_a, operand_a) && match_comparison(v, op_b, operand_b) {
            return Ok(start_index + idx as u64);
        }
    }

    Ok(ONES)
}

fn match_comparison(value: u64, op: &MatchOp, operand: u64) -> bool {
    match op {
        MatchOp::MTR => true,
        MatchOp::MEQ => value == operand,
        MatchOp::MLE => value <= operand,
        MatchOp::MLT => value < operand,
        MatchOp::MGE => value >= operand,
        MatchOp::MGT => value > operand,
    }
}

#[allow(clippy::upper_case_acronyms)] // Allow the same capitalisation as the spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum MatchOp {
    MTR = 0,
    MEQ = 1,
    MLE = 2,
    MLT = 3,
    MGE = 4,
    MGT = 5,
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::ToString, vec};

    fn do_match(pkg: &Package, a: &MatchOp, av: u64, b: &MatchOp, bv: u64, start: u64) -> u64 {
        super::do_match(pkg, a, av, b, bv, start, IntegerSize::EightBytes, |row| Ok(row.clone())).unwrap()
    }

    #[test]
    fn empty_package_doesnt_match() {
        assert_eq!(ONES, do_match(&vec![], &MatchOp::MEQ, 0, &MatchOp::MTR, 0, 0));
    }

    #[test]
    fn basic_match() {
        let pkg = &([0, 1, 2, 3].iter().map(|i| Object::Integer(*i as u64).wrap()).collect());
        assert_eq!(2, do_match(pkg, &MatchOp::MEQ, 2, &MatchOp::MTR, 0, 0));
    }

    #[test]
    fn skips_nonmatching_convertible_strings() {
        let pkg = [
            Object::Integer(0),
            Object::String("1".to_string()),
            Object::String("2".to_string()),
            Object::Integer(3),
        ]
        .into_iter()
        .map(|o| o.wrap())
        .collect();

        assert_eq!(3, do_match(&pkg, &MatchOp::MGT, 2, &MatchOp::MTR, 0, 0));
    }

    #[test]
    fn skips_packages() {
        let pkg = [Object::Integer(0), Object::Package(vec![Object::Integer(1).wrap()]), Object::Integer(2)]
            .into_iter()
            .map(|o| o.wrap())
            .collect();

        assert_eq!(2, do_match(&pkg, &MatchOp::MGE, 2, &MatchOp::MTR, 0, 0));
    }

    #[test]
    fn second_op_also_works() {
        let pkg = &([0, 1, 2, 3].iter().map(|i| Object::Integer(*i as u64).wrap()).collect());
        assert_eq!(2, do_match(pkg, &MatchOp::MTR, 0, &MatchOp::MEQ, 2, 0));
    }

    #[test]
    fn impossible_match_returns_ones() {
        let pkg = &([0, 1, 2, 3].iter().map(|i| Object::Integer(*i as u64).wrap()).collect());
        assert_eq!(ONES, do_match(pkg, &MatchOp::MEQ, 2, &MatchOp::MLT, 1, 0));
    }

    #[test]
    fn offset_works_correctly() {
        let pkg = &([1, 1, 1, 1].iter().map(|i| Object::Integer(*i as u64).wrap()).collect());
        assert_eq!(2, do_match(pkg, &MatchOp::MEQ, 1, &MatchOp::MTR, 0, 2));
    }

    #[test]
    fn converts_hex_strings_and_little_endian_buffers() {
        let pkg = vec![Object::String("10".into()).wrap(), Object::Buffer(vec![0x34, 0x12]).wrap()];
        assert_eq!(0, do_match(&pkg, &MatchOp::MEQ, 0x10, &MatchOp::MTR, 0, 0));
        assert_eq!(1, do_match(&pkg, &MatchOp::MGE, 0x1234, &MatchOp::MLE, 0x1234, 0));
        assert_eq!(ONES, do_match(&pkg, &MatchOp::MEQ, 0x10, &MatchOp::MTR, 0, 1));
        assert_eq!(0, do_match(&pkg, &MatchOp::MTR, 0, &MatchOp::MTR, 0, 0));
    }

    #[test]
    fn buffer_conversion_respects_integer_width_and_truncation() {
        let pkg = vec![Object::Buffer(vec![1, 2, 3, 4, 5, 6, 7, 8, 9]).wrap()];
        for (width, value) in
            [(IntegerSize::FourBytes, 0x0403_0201), (IntegerSize::EightBytes, 0x0807_0605_0403_0201)]
        {
            assert_eq!(
                0,
                super::do_match(&pkg, &MatchOp::MEQ, value, &MatchOp::MTR, 0, 0, width, |row| Ok(row.clone()))
                    .unwrap()
            );
            assert_eq!(
                ONES,
                super::do_match(&pkg, &MatchOp::MEQ, value + 1, &MatchOp::MTR, 0, 0, width, |row| Ok(row.clone()))
                    .unwrap()
            );
        }
    }

    #[test]
    fn empty_and_nondata_elements_do_not_match_even_unconditionally() {
        let pkg = vec![
            Object::String("".into()).wrap(),
            Object::Buffer(vec![]).wrap(),
            Object::Uninitialized.wrap(),
            Object::Package(vec![Object::Integer(1).wrap()]).wrap(),
            Object::BufferField { buffer: Object::Buffer(vec![1]).wrap(), offset: 0, length: 8 }.wrap(),
        ];
        assert_eq!(ONES, do_match(&pkg, &MatchOp::MTR, 0, &MatchOp::MTR, 0, 0));
        assert_eq!(ONES, do_match(&pkg, &MatchOp::MEQ, 0, &MatchOp::MTR, 0, 0));
    }

    #[test]
    fn nonhex_terminates_implicit_string_conversion_without_error() {
        let pkg = vec![Object::String("z".into()).wrap(), Object::String("10z".into()).wrap()];
        assert_eq!(0, do_match(&pkg, &MatchOp::MEQ, 0, &MatchOp::MTR, 0, 0));
        assert_eq!(1, do_match(&pkg, &MatchOp::MEQ, 0x10, &MatchOp::MTR, 0, 1));
    }

    #[test]
    fn resolution_and_borrow_failures_are_not_conversion_mismatches() {
        use crate::aml::object::ObjectToken;
        let pkg = vec![Object::Uninitialized.wrap()];
        assert!(matches!(
            super::do_match(&pkg, &MatchOp::MTR, 0, &MatchOp::MTR, 0, 0, IntegerSize::EightBytes, |_| Err(
                AmlError::Malformed
            )),
            Err(AmlError::Malformed)
        ));
        // SAFETY: this test owns its objects and no interpreter uses this token.
        let token = unsafe { ObjectToken::create_interpreter_token() };
        let write = pkg[0].try_write(&token).unwrap();
        assert!(matches!(
            super::do_match(&pkg, &MatchOp::MTR, 0, &MatchOp::MTR, 0, 0, IntegerSize::EightBytes, |row| Ok(
                row.clone()
            )),
            Err(AmlError::BorrowConflict)
        ));
        drop(write);
        assert_eq!(ONES, do_match(&pkg, &MatchOp::MTR, 0, &MatchOp::MTR, 0, 0));
    }
}

#[cfg(test)]
mod start_index_tests {
    use super::*;
    use alloc::vec;
    use core::cell::Cell;

    #[test]
    fn out_of_range_u64_starts_never_resolve_package_elements() {
        let package = vec![Object::Integer(1).wrap(), Object::Integer(1).wrap()];
        for (start, expected, lookups) in [
            (0, 0, 1),
            (1, 1, 1),
            (2, ONES, 0),
            (u64::from(u32::MAX), ONES, 0),
            (u64::from(u32::MAX) + 1, ONES, 0),
            (u64::from(u32::MAX) + 2, ONES, 0),
            (u64::MAX, ONES, 0),
        ] {
            let resolved = Cell::new(0);
            let result =
                do_match(&package, &MatchOp::MEQ, 1, &MatchOp::MTR, 0, start, IntegerSize::EightBytes, |row| {
                    resolved.set(resolved.get() + 1);
                    Ok(row.clone())
                })
                .unwrap();
            assert_eq!(result, expected, "start {start}, target usize width {}", usize::BITS);
            assert_eq!(resolved.get(), lookups);
        }
    }
}
