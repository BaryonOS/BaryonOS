use boot_protocol::display_modes::activate_gop_mode;

#[test]
fn first_choice_stops_the_query_immediately() {
    let selected = activate_gop_mode(
        3,
        |index| match index {
            0 => Ok::<_, ()>(Some(1)),
            1 => Ok(Some(0)),
            _ => panic!("queried past the preferred mode"),
        },
        |index| {
            assert_eq!(index, 1);
            Ok(true)
        },
    );
    assert_eq!(selected, Ok(Some((0, 1))));
}

#[test]
fn unsupported_modes_fall_back_by_rank_without_requerying() {
    let ranks = [Some(2), None, Some(0), Some(1), Some(1)];
    let order = [2, 3, 4, 0];
    for expected in [Some((1, 3)), Some((1, 4)), Some((2, 0)), None] {
        let mut queries = Vec::new();
        let mut attempts = Vec::new();
        let selected = activate_gop_mode(
            ranks.len() as u32,
            |index| {
                queries.push(index);
                Ok::<_, ()>(ranks[index as usize])
            },
            |index| {
                attempts.push(index);
                Ok(expected.is_some_and(|(_, number)| index == number))
            },
        );
        assert_eq!(queries, [0, 1, 2, 3, 4]);
        let count = match expected {
            Some((1, 3)) => 2,
            Some((1, 4)) => 3,
            _ => 4,
        };
        assert_eq!(attempts, order[..count]);
        assert_eq!(selected, Ok(expected));
    }
}

#[test]
fn query_and_set_errors_stop_selection() {
    let query = activate_gop_mode(
        3,
        |index| match index {
            0 => Ok(Some(1)),
            1 => Err("query"),
            _ => panic!("queried after an error"),
        },
        |_| panic!("used a partial list"),
    );
    assert_eq!(query, Err("query"));

    let set = activate_gop_mode(
        3,
        |index| {
            assert_eq!(index, 0);
            Ok(Some(0))
        },
        |_| Err("set"),
    );
    assert_eq!(set, Err("set"));
}

#[test]
fn last_bounded_mode_is_available_but_larger_tables_are_not_queried() {
    let last = activate_gop_mode(
        128,
        |number| Ok::<_, ()>((number == 127).then_some(1)),
        |_| Ok(true),
    );
    assert_eq!(last, Ok(Some((1, 127))));
    let oversized = activate_gop_mode::<()>(129, |_| unreachable!(), |_| unreachable!());
    assert_eq!(oversized, Ok(None));
}
