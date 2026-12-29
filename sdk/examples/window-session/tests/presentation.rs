//! #1256: host checks of compositor damage ownership, not display scanout.
use nieuw_os_graphics::Rect;
use nieuw_os_window_session::scene::Damage;

fn expect_tiles(damage: &mut Damage, expected: &[Rect]) {
    let mut remaining = expected.to_vec();
    while let Some(tile) = damage.next_tile() {
        let index = remaining
            .iter()
            .position(|r| *r == tile)
            .expect("unexpected or repeated tile");
        remaining.swap_remove(index);
    }
    assert!(remaining.is_empty(), "missing tiles: {remaining:?}");
    assert!(damage.batch_ready());
}

#[test]
fn a_new_mark_only_restages_tiles_owned_by_the_current_batch() {
    let mut damage = Damage::new(64, 8).unwrap();
    let first = Rect::new(0, 0, 32, 8);
    let later = Rect::new(32, 0, 32, 8);
    assert!(!damage.begin_batch());
    assert!(!damage.batch_ready());
    damage.mark(first);
    assert!(damage.begin_batch());
    assert!(!damage.batch_ready());
    expect_tiles(&mut damage, &[first]);

    damage.mark(later);
    assert!(damage.batch_ready());
    assert!(!damage.begin_batch());
    // Changing a single pixel in the staged tile invalidates that copy.
    damage.mark(Rect::new(31, 7, 1, 1));
    assert!(!damage.batch_ready());
    expect_tiles(&mut damage, &[first]);
    damage.finish_batch();
    assert!(!damage.batch_ready());
    assert!(damage.has_pending());

    assert!(damage.begin_batch());
    expect_tiles(&mut damage, &[later]);
    damage.finish_batch();
    assert!(!damage.has_pending());
}

#[test]
fn interrupted_surface_damage_covers_every_intersected_tile_at_the_viewport_edge() {
    let mut damage = Damage::new(65, 9).unwrap();
    let first = Rect::new(0, 0, 32, 8);
    damage.mark(first);
    assert!(damage.begin_batch());
    expect_tiles(&mut damage, &[first]);

    damage.abort_batch();
    damage.mark(Rect::new(63, 7, 8, 4));
    assert!(damage.begin_batch());
    assert!(!damage.batch_ready());
    expect_tiles(
        &mut damage,
        &[
            first,
            Rect::new(32, 0, 32, 8),
            Rect::new(64, 0, 1, 8),
            Rect::new(32, 8, 32, 1),
            Rect::new(64, 8, 1, 1),
        ],
    );
    damage.finish_batch();
    assert!(!damage.has_pending());
}

#[test]
fn abort_recovers_consumed_and_pending_tiles_without_losing_later_damage() {
    let mut damage = Damage::new(128, 8).unwrap();
    let tiles = [0, 32, 64, 96].map(|x| Rect::new(x, 0, 32, 8));
    damage.mark(tiles[0]);
    assert!(damage.begin_batch());
    assert_eq!(damage.next_tile(), Some(tiles[0]));
    damage.abort_batch();
    damage.mark(Rect::new(63, 2, 2, 1));
    assert!(damage.begin_batch());
    assert!(matches!(damage.next_tile(), Some(t) if tiles[1..3].contains(&t)));
    damage.mark(tiles[3]);
    damage.abort_batch();
    assert!(!damage.batch_ready());
    assert!(damage.has_pending());

    assert!(damage.begin_batch());
    expect_tiles(&mut damage, &tiles);
    damage.abort_batch();
    assert!(damage.begin_batch());
    expect_tiles(&mut damage, &tiles);
    damage.finish_batch();
    assert!(!damage.has_pending());
}

#[test]
fn surface_preemption_restores_damage_and_keeps_repaint_moving() {
    let mut damage = Damage::new(1920, 1080).unwrap();
    damage.mark(Rect::new(0, 0, 1920, 1080));
    assert!(damage.begin_batch());
    for _ in 0..32 {
        damage.next_tile().unwrap();
    }
    damage.abort_batch();
    damage.drain_interrupted();
    // Gaps between application tiles must not restart the entire desktop.
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..254 {
        assert!(!damage.begin_batch());
        for _ in 0..32 {
            let Some(tile) = damage.next_tile() else {
                break;
            };
            assert!(seen.insert((tile.x, tile.y)));
        }
    }
    assert_eq!(seen.len(), 8100);
    assert!(!damage.has_pending());
    damage.mark(Rect::new(0, 0, 32, 8));
    assert!(damage.begin_batch());
    expect_tiles(&mut damage, &[Rect::new(0, 0, 32, 8)]);
    damage.finish_batch();
    assert!(!damage.has_pending());
}

#[test]
fn later_surface_updates_cannot_extend_the_interrupted_set() {
    let mut damage = Damage::new(96, 8).unwrap();
    let [a, b, c] = [0, 32, 64].map(|x| Rect::new(x, 0, 32, 8));
    damage.mark(a);
    damage.mark(b);
    assert!(damage.begin_batch());
    assert_eq!(damage.next_tile(), Some(a));
    damage.abort_batch();
    damage.drain_interrupted();
    assert!(!damage.begin_batch());
    assert_eq!(damage.next_tile(), Some(b));
    damage.mark(c);
    assert!(!damage.begin_batch());
    assert_eq!(damage.next_tile(), Some(c));
    damage.mark(c);
    assert_eq!(damage.next_tile(), Some(a));
    assert!(damage.begin_batch());
    expect_tiles(&mut damage, &[c]);
}

#[test]
fn continuous_redamage_yields_to_direct_paint_then_resumes_staging() {
    let area = Rect::new(0, 0, 1024, 16);
    let mut damage = Damage::new(1920, 1080).unwrap();
    damage.mark(area);
    assert!(damage.begin_batch());
    for _ in 0..4 {
        assert!(!damage.restaging_exhausted());
        damage.mark(area);
        for _ in 0..32 {
            damage.next_tile().unwrap();
        }
        assert!(!damage.batch_ready());
    }
    assert!(damage.restaging_exhausted());
    damage.abort_batch();
    damage.drain_interrupted();
    let mut painted = std::collections::BTreeSet::new();
    for _ in 0..2 {
        assert!(!damage.begin_batch());
        damage.mark(area);
        for _ in 0..32 {
            let tile = damage.next_tile().unwrap();
            assert!(painted.insert((tile.x, tile.y)));
        }
    }
    assert_eq!(painted.len(), 64);
    assert!(damage.begin_batch());
    assert!(!damage.restaging_exhausted());
    assert_eq!(std::iter::from_fn(|| damage.next_tile()).count(), 32);
    assert!(damage.batch_ready());
    damage.finish_batch();
    assert!(!damage.has_pending());
}
