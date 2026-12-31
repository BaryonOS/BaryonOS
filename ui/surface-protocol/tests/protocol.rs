//! Host contract tests. The callback is a recorder/fault injector, not display
//! hardware. Native PID/capability and actual blit evidence remain separate.
use nieuw_os_surface_protocol::*;

fn geometry() -> Geometry {
    Geometry {
        width: 800,
        height: 600,
        assigned: Rectangle {
            x: 8,
            y: 24,
            width: 784,
            height: 568,
        },
        epoch: 11,
    }
}
fn h(operation: Operation, request: u64, frame: u64, tile: u64) -> Header {
    Header {
        operation,
        request,
        epoch: 11,
        frame,
        tile,
        arg0: 0,
        arg1: 0,
    }
}
fn begin(g: Geometry, request: u64, frame: u64, tile: u64) -> Vec<u8> {
    let r = g.rectangle(tile).unwrap();
    let header = Header {
        arg0: r.x,
        arg1: r.y,
        ..h(Operation::Begin, request, frame, tile)
    };
    let mut out = header.encode().to_vec();
    out.extend_from_slice(&r.width.to_le_bytes());
    out.extend_from_slice(&r.height.to_le_bytes());
    out.extend_from_slice(&(r.bytes() as u32).to_le_bytes());
    out
}
fn chunk(request: u64, frame: u64, tile: u64, offset: usize, bytes: &[u8]) -> Vec<u8> {
    let header = Header {
        arg0: offset as u32,
        arg1: bytes.len() as u32,
        ..h(Operation::Chunk, request, frame, tile)
    };
    let mut out = header.encode().to_vec();
    out.extend_from_slice(bytes);
    out
}
fn ready(
    receiver: &mut Receiver,
    g: Geometry,
    request: u64,
    frame: u64,
    tile: u64,
    pixels: &[u8],
) -> CommitReady {
    assert!(matches!(
        receiver.accept(7, 1, &begin(g, request, frame, tile)),
        Ok(Action::Staged)
    ));
    for (offset, data) in pixels.chunks(CHUNK).enumerate() {
        assert!(matches!(
            receiver.accept(7, 1, &chunk(request, frame, tile, offset * CHUNK, data)),
            Ok(Action::Staged)
        ));
    }
    match receiver
        .accept(7, 1, &h(Operation::Commit, request, frame, tile).encode())
        .unwrap()
    {
        Action::Commit(token) => token,
        _ => panic!("no complete token"),
    }
}

#[test]
fn info_and_complete_tile_bind_assigned_bounds_and_only_callback_can_ack() {
    let g = geometry();
    let mut receiver = Receiver::new(7, g, 100).unwrap();
    let info = h(Operation::Info, 1, 0, 0);
    let reply = match receiver.accept(7, 0, &info.encode()).unwrap() {
        Action::Info(reply) => reply,
        _ => panic!(),
    };
    assert_eq!(
        Reply::decode(reply.bytes(), info).unwrap().geometry(),
        Ok(g)
    );
    let pixels = [0x20, 0x40, 0x80, 0].repeat(256);
    let token = ready(&mut receiver, g, 2, 1, 0, &pixels);
    let mut calls = 0;
    let reply = receiver
        .commit_with(token, 1, |r, bytes| {
            calls += 1;
            assert_eq!(
                r,
                Rectangle {
                    x: 8,
                    y: 24,
                    width: 32,
                    height: 8
                }
            );
            assert_eq!(bytes, pixels);
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(calls, 1);
    let reply = Reply::decode(reply.bytes(), h(Operation::Commit, 2, 1, 0)).unwrap();
    assert_eq!(reply.status(), Ok(()));
    assert_eq!(reply.pixels(), 256);
}

#[test]
fn failed_blit_cannot_create_positive_ack() {
    let g = geometry();
    let mut receiver = Receiver::new(7, g, 100).unwrap();
    let token = ready(&mut receiver, g, 1, 1, 0, &[0; 1024]);
    let reply = receiver
        .commit_with(token, 1, |_, _| Err::<(), ()>(()))
        .unwrap();
    assert_eq!(reply.status(), Err(Error::Blit));
    assert_eq!(reply.pixels(), 0);
}

#[test]
fn wrong_actor_epoch_and_replayed_request_do_not_grant_a_surface() {
    let g = geometry();
    let mut receiver = Receiver::new(7, g, 100).unwrap();
    let bytes = begin(g, 1, 1, 0);
    assert!(matches!(receiver.accept(8, 0, &bytes), Err(Error::Access)));
    assert!(receiver.reject(8, &bytes, Error::Access).is_none());
    let mut wrong = bytes.clone();
    wrong[16..24].copy_from_slice(&12u64.to_le_bytes());
    assert!(matches!(receiver.accept(7, 0, &wrong), Err(Error::Epoch)));
    let token = ready(&mut receiver, g, 1, 1, 0, &[0; 1024]);
    receiver
        .commit_with(token, 1, |_, _| Ok::<(), ()>(()))
        .unwrap();
    assert!(matches!(receiver.accept(7, 4, &bytes), Err(Error::Replay)));
}

#[test]
fn fragment_offset_length_duplicates_and_incomplete_commit_are_not_success() {
    let g = geometry();
    let mut receiver = Receiver::new(7, g, 100).unwrap();
    receiver.accept(7, 0, &begin(g, 1, 1, 0)).unwrap();
    assert!(matches!(
        receiver.accept(7, 1, &chunk(1, 1, 0, 0, &[0; 207])),
        Err(Error::Length)
    ));
    let bytes = chunk(1, 1, 0, 0, &[0; 208]);
    receiver.accept(7, 1, &bytes).unwrap();
    assert!(matches!(receiver.accept(7, 1, &bytes), Err(Error::Length)));
    assert!(matches!(
        receiver.accept(7, 1, &h(Operation::Commit, 1, 1, 0).encode()),
        Err(Error::Length)
    ));
    let reply = receiver.reject(7, &bytes, Error::Length).unwrap();
    assert_eq!(reply.status(), Err(Error::Length));
    assert!(receiver.reject(7, &bytes, Error::Length).is_none());
    assert!(matches!(
        receiver.accept(7, 2, &begin(g, 1, 1, 0)),
        Err(Error::Replay)
    ));
}

#[test]
fn noncanonical_pixels_and_geometry_cannot_reach_blit_callback() {
    let g = geometry();
    let mut receiver = Receiver::new(7, g, 100).unwrap();
    let mut malformed = begin(g, 1, 1, 0);
    malformed[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        receiver.accept(7, 0, &malformed),
        Err(Error::Grid)
    ));
    receiver.accept(7, 0, &begin(g, 1, 1, 0)).unwrap();
    let mut pixels = [0; 1024];
    pixels[1023] = 1;
    for (i, data) in pixels.chunks(CHUNK).enumerate() {
        receiver
            .accept(7, 0, &chunk(1, 1, 0, i * CHUNK, data))
            .unwrap();
    }
    assert!(matches!(
        receiver.accept(7, 0, &h(Operation::Commit, 1, 1, 0).encode()),
        Err(Error::Pixels)
    ));
    let outside = Geometry {
        assigned: Rectangle {
            x: 799,
            y: 0,
            width: 2,
            height: 1,
        },
        ..g
    };
    assert!(Receiver::new(7, outside, 100).is_err());
}

#[test]
fn grid_has_exact_short_edges_no_overlap_and_completed_frames_are_final() {
    let g = Geometry {
        assigned: Rectangle {
            x: 8,
            y: 24,
            width: 35,
            height: 9,
        },
        ..geometry()
    };
    assert_eq!(g.tiles(), 4);
    let mut receiver = Receiver::new(7, g, 100).unwrap();
    let mut rectangles = Vec::new();
    for tile in 0..4 {
        let r = g.rectangle(tile).unwrap();
        let token = ready(&mut receiver, g, tile + 1, 1, tile, &vec![0; r.bytes()]);
        receiver
            .commit_with(token, 1, |r, _| {
                rectangles.push(r);
                Ok::<(), ()>(())
            })
            .unwrap();
    }
    assert_eq!(
        rectangles,
        vec![
            Rectangle {
                x: 8,
                y: 24,
                width: 32,
                height: 8
            },
            Rectangle {
                x: 40,
                y: 24,
                width: 3,
                height: 8
            },
            Rectangle {
                x: 8,
                y: 32,
                width: 32,
                height: 1
            },
            Rectangle {
                x: 40,
                y: 32,
                width: 3,
                height: 1
            }
        ]
    );
    assert_eq!(receiver.completed_frame(), Some(1));
    // A completed frame accepts no further tile, even a repeated tile 0.
    assert!(matches!(
        receiver.accept(7, 1, &begin(g, 5, 1, 0)),
        Err(Error::Grid)
    ));
    let token = ready(&mut receiver, g, 5, 2, 0, &[0; 1024]);
    receiver
        .commit_with(token, 1, |_, _| Ok::<(), ()>(()))
        .unwrap();
    assert!(matches!(
        receiver.accept(7, 4, &begin(g, 6, 1, 1)),
        Err(Error::Grid)
    ));
}

#[test]
fn timeout_retirement_and_clock_rollback_invalidate_pending_completion() {
    let g = geometry();
    let mut receiver = Receiver::new(7, g, 10).unwrap();
    let token = ready(&mut receiver, g, 1, 1, 0, &[0; 1024]);
    let expired = receiver.expire(11).unwrap().unwrap();
    assert_eq!(expired.status(), Err(Error::Timeout));
    assert!(matches!(
        receiver.commit_with(token, 11, |_, _| Ok::<(), ()>(())),
        Err(Error::Token)
    ));
    assert!(receiver.expire(12).unwrap().is_none());
    assert!(matches!(
        receiver.accept(7, 0, &begin(g, 2, 2, 0)),
        Err(Error::Clock)
    ));
    assert!(matches!(
        receiver.accept(7, 13, &begin(g, 2, 2, 0)),
        Err(Error::Closed)
    ));
}

#[test]
fn hostile_header_and_reply_bindings_are_rejected() {
    let request = h(Operation::Info, 1, 0, 0);
    let good = request.encode();
    for at in [0, 4, 6, 8, 16, 24, 32, 40, 44] {
        let mut bytes = good;
        bytes[at] ^= 0x80;
        assert!(Header::decode(&bytes).is_err() || at == 8 || at == 16);
    }
    for length in 0..HEADER {
        assert!(Header::decode(&good[..length]).is_err());
    }
    let mut receiver = Receiver::new(7, geometry(), 100).unwrap();
    let reply = match receiver.accept(7, 0, &good).unwrap() {
        Action::Info(reply) => reply,
        _ => panic!(),
    };
    for at in [0, 4, 6, 8, 16, 24, 32, 40] {
        let mut bytes = reply.bytes().to_vec();
        bytes[at] ^= 0x80;
        assert!(Reply::decode(&bytes, request).is_err());
    }
    let mut bytes = reply.bytes().to_vec();
    bytes[64..68].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Reply::decode(&bytes, request).unwrap().geometry().is_err());
}

#[test]
fn known_expiry_after_malformed_input_never_completes_a_ready_tile() {
    let g = Geometry {
        assigned: Rectangle {
            x: 8,
            y: 24,
            width: 32,
            height: 8,
        },
        ..geometry()
    };
    let mut receiver = Receiver::new(7, g, 10).unwrap();
    let token = ready(&mut receiver, g, 1, 1, 0, &[0; 1024]);
    assert!(receiver.accept(7, 12, b"malformed").is_err());
    let mut calls = 0;
    let completion = receiver.commit_with(token, 12, |_, _| {
        calls += 1;
        Ok::<(), ()>(())
    });
    assert!(match &completion {
        Err(_) => true,
        Ok(reply) => reply.status().is_err(),
    });
    assert_eq!(calls, 0);
    assert_eq!(receiver.completed_frame(), None);
}

#[test]
fn fresh_commit_admission_clock_rejects_expired_token_without_other_messages() {
    let g = Geometry {
        assigned: Rectangle {
            x: 8,
            y: 24,
            width: 32,
            height: 8,
        },
        ..geometry()
    };
    let mut receiver = Receiver::new(7, g, 10).unwrap();
    let token = ready(&mut receiver, g, 1, 1, 0, &[0; 1024]);
    let mut calls = 0;
    let response = receiver
        .commit_with(token, 11, |_, _| {
            calls += 1;
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(response.status(), Err(Error::Timeout));
    assert_eq!(response.pixels(), 0);
    assert_eq!(calls, 0);
    assert_eq!(receiver.completed_frame(), None);
}

fn small_geometry() -> Geometry {
    Geometry {
        assigned: Rectangle {
            width: 64,
            height: 8,
            ..geometry().assigned
        },
        ..geometry()
    }
}
fn retain(request: u64, frame: u64, tile: u64, count: u32, base: u64) -> Vec<u8> {
    let mut bytes = Header {
        arg0: count,
        ..h(Operation::Retain, request, frame, tile)
    }
    .encode()
    .to_vec();
    bytes.extend_from_slice(&base.to_le_bytes());
    bytes
}
fn write_tile(receiver: &mut Receiver, g: Geometry, request: u64, frame: u64, tile: u64) {
    let token = ready(
        receiver,
        g,
        request,
        frame,
        tile,
        &vec![0; g.rectangle(tile).unwrap().bytes()],
    );
    assert_eq!(
        receiver
            .commit_with(token, 1, |_, _| Ok::<(), ()>(()))
            .unwrap()
            .status(),
        Ok(())
    );
}
fn initial_frame(receiver: &mut Receiver, g: Geometry) {
    for tile in 0..g.tiles() {
        write_tile(receiver, g, tile + 1, 1, tile);
    }
    assert_eq!(receiver.retained_base(), Some(1));
}

#[test]
fn retained_mode_is_explicit_and_requires_an_initial_complete_frame() {
    let g = small_geometry();
    for enabled in [false, true] {
        let mut receiver = if enabled {
            Receiver::new_retained(7, g, 10).unwrap()
        } else {
            Receiver::new(7, g, 10).unwrap()
        };
        let bytes = retain(1, 1, 0, 2, 1);
        assert!(matches!(receiver.accept(7, 1, &bytes), Err(Error::Access)));
        assert_eq!(receiver.retained_base(), None);
        assert_eq!(receiver.completed_frame(), None);
    }
}

#[test]
fn retained_ranges_have_exact_coverage_and_separate_ack_counts() {
    let g = small_geometry();
    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    initial_frame(&mut receiver, g);
    let bytes = retain(3, 2, 0, 1, 1);
    let expected = Header::decode(&bytes).unwrap();
    let reply = match receiver.accept(7, 1, &bytes).unwrap() {
        Action::Retain(reply) => reply,
        _ => panic!("retain is not a new commit"),
    };
    let reply = Reply::decode(reply.bytes(), expected).unwrap();
    assert_eq!(reply.status(), Ok(()));
    assert_eq!(reply.retained_tiles(), 1);
    assert_eq!(reply.pixels(), 0);
    assert_eq!(receiver.completed_frame(), None);
    assert_eq!(receiver.retained_base(), Some(1));
    let mut wrong_count = reply.bytes().to_vec();
    wrong_count[44..48].copy_from_slice(&2u32.to_le_bytes());
    assert!(Reply::decode(&wrong_count, expected).is_err());
    assert!(matches!(
        receiver.accept(7, 1, &retain(4, 2, 1, 1, 1)),
        Ok(Action::Retain(_))
    ));
    assert_eq!(receiver.completed_frame(), Some(2));
    assert_eq!(receiver.retained_base(), Some(2));
}

#[test]
fn changed_tiles_survive_partial_supersedes_until_a_complete_new_baseline() {
    let g = small_geometry();
    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    initial_frame(&mut receiver, g);
    write_tile(&mut receiver, g, 3, 2, 0);
    assert_eq!(receiver.retained_base(), Some(1));
    // Superseding D must rewrite C's modified tile even if D's model happens
    // to want the original B pixels. The untouched other tile may be retained.
    write_tile(&mut receiver, g, 4, 3, 0);
    assert!(matches!(
        receiver.accept(7, 1, &retain(5, 3, 1, 1, 1)),
        Ok(Action::Retain(_))
    ));
    assert_eq!(receiver.retained_base(), Some(3));
    assert!(matches!(
        receiver.accept(7, 1, &retain(6, 4, 0, 2, 3)),
        Ok(Action::Retain(_))
    ));
    assert_eq!(receiver.completed_frame(), Some(4));
}

#[test]
fn retaining_a_tainted_tile_is_negative_and_requires_new_full_resynchronization() {
    let g = small_geometry();
    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    initial_frame(&mut receiver, g);
    write_tile(&mut receiver, g, 3, 2, 0);
    let bytes = retain(4, 3, 0, 2, 1);
    assert!(matches!(receiver.accept(7, 1, &bytes), Err(Error::Grid)));
    let reply = receiver.reject(7, &bytes, Error::Grid).unwrap();
    let reply = Reply::decode(reply.bytes(), Header::decode(&bytes).unwrap()).unwrap();
    assert_eq!(reply.status(), Err(Error::Grid));
    assert_eq!(reply.retained_tiles(), 0);
    assert_eq!(receiver.retained_base(), None);
    assert_eq!(receiver.completed_frame(), None);
    // Finishing the abandoned frame does not reestablish a baseline.
    assert!(matches!(
        receiver.accept(7, 1, &begin(g, 5, 2, 1)),
        Err(Error::Grid)
    ));
    write_tile(&mut receiver, g, 5, 3, 0);
    write_tile(&mut receiver, g, 6, 3, 1);
    assert_eq!(receiver.retained_base(), Some(3));
}

#[test]
fn failed_callback_after_retained_coverage_cannot_complete_or_restore_the_base() {
    let g = small_geometry();
    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    initial_frame(&mut receiver, g);
    receiver.accept(7, 1, &retain(3, 2, 0, 1, 1)).unwrap();
    let token = ready(&mut receiver, g, 4, 2, 1, &[0; 1024]);
    let mut changed_backing = false;
    let reply = receiver
        .commit_with(token, 1, |_, _| {
            changed_backing = true;
            Err::<(), ()>(())
        })
        .unwrap();
    assert!(changed_backing);
    assert_eq!(reply.status(), Err(Error::Blit));
    assert_eq!(receiver.retained_base(), None);
    assert_eq!(receiver.completed_frame(), None);
    assert!(receiver.accept(7, 1, &begin(g, 5, 2, 1)).is_err());
    write_tile(&mut receiver, g, 5, 3, 0);
    write_tile(&mut receiver, g, 6, 3, 1);
    assert_eq!(receiver.retained_base(), Some(3));
}

#[test]
fn retain_canonical_ranges_identity_and_base_are_enforced() {
    let g = small_geometry();
    for (count, base, tile, frame, error) in [
        (0, 1, 0, 2, Error::Malformed),
        (257, 1, 0, 2, Error::Malformed),
        (1, 0, 0, 2, Error::Malformed),
        (3, 1, 0, 2, Error::Grid),
        (1, 1, u64::MAX, 2, Error::Grid),
        (1, 1, 1, 2, Error::Grid),
        (1, 2, 0, 2, Error::Replay),
        (1, 1, 0, 1, Error::Grid),
    ] {
        let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
        initial_frame(&mut receiver, g);
        assert!(
            matches!(receiver.accept(7, 1, &retain(3, frame, tile, count, base)), Err(e) if e == error)
        );
    }
    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    initial_frame(&mut receiver, g);
    let good = retain(3, 2, 0, 2, 1);
    assert!(matches!(receiver.accept(8, 1, &good), Err(Error::Access)));
    let mut wrong_epoch = good.clone();
    wrong_epoch[16..24].copy_from_slice(&12u64.to_le_bytes());
    assert!(matches!(
        receiver.accept(7, 1, &wrong_epoch),
        Err(Error::Epoch)
    ));
    assert_eq!(receiver.retained_base(), Some(1));
    let mut bad = good.clone();
    bad[44] = 0xff;
    assert!(Header::decode(&bad).is_err());
    assert!(Header::decode(&good[..55]).is_err());
    assert!(matches!(
        receiver.accept(7, 1, &good),
        Ok(Action::Retain(_))
    ));
    assert!(matches!(receiver.accept(7, 1, &good), Err(Error::Replay)));
}

#[test]
fn retained_timeout_and_retirement_remove_the_baseline() {
    let g = small_geometry();
    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    initial_frame(&mut receiver, g);
    let token = ready(&mut receiver, g, 3, 2, 0, &[0; 1024]);
    assert_eq!(
        receiver.expire(11).unwrap().unwrap().status(),
        Err(Error::Timeout)
    );
    assert_eq!(receiver.retained_base(), None);
    assert_eq!(receiver.completed_frame(), None);
    assert!(receiver
        .commit_with(token, 11, |_, _| Ok::<(), ()>(()))
        .is_err());
    receiver.retire();
    assert_eq!(receiver.retained_base(), None);
    assert!(matches!(
        receiver.accept(7, 12, &retain(4, 3, 0, 2, 1)),
        Err(Error::Closed)
    ));
    assert_eq!(
        Receiver::new_retained(7, g, 10).unwrap().retained_base(),
        None
    );
}

fn solid(g: Geometry, request: u64, frame: u64, tile: u64, color: u32) -> Vec<u8> {
    let mut bytes = begin(g, request, frame, tile);
    bytes[6..8].copy_from_slice(&(Operation::SolidBegin as u16).to_le_bytes());
    bytes.extend_from_slice(&color.to_le_bytes());
    bytes
}

#[test]
fn solid_stages_exact_short_edge_pixels_and_still_requires_commit_callback() {
    let g = Geometry {
        assigned: Rectangle {
            width: 3,
            height: 1,
            ..geometry().assigned
        },
        ..geometry()
    };
    let bytes = solid(g, 1, 1, 0, 0x0055_aa33);
    let mut denied = Receiver::new(7, g, 10).unwrap();
    assert!(matches!(denied.accept(7, 1, &bytes), Err(Error::Access)));
    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    assert!(matches!(receiver.accept(7, 1, &bytes), Ok(Action::Staged)));
    assert_eq!(receiver.completed_frame(), None);
    let token = match receiver
        .accept(7, 1, &h(Operation::Commit, 1, 1, 0).encode())
        .unwrap()
    {
        Action::Commit(token) => token,
        _ => panic!(),
    };
    let reply = receiver
        .commit_with(token, 1, |rect, pixels| {
            assert_eq!(rect.width, 3);
            assert_eq!(pixels, [0x33, 0xaa, 0x55, 0].repeat(3));
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(reply.status(), Ok(()));
    assert_eq!(reply.pixels(), 3);
    assert_eq!(receiver.completed_frame(), Some(1));
    assert_eq!(receiver.retained_base(), Some(1));

    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    assert!(matches!(
        receiver.accept(7, 1, &solid(g, 1, 1, 0, 0xff55_aa33)),
        Err(Error::Pixels)
    ));
    assert!(Header::decode(&bytes[..59]).is_err());
}

#[test]
fn solid_commit_expiry_cannot_invoke_callback_or_establish_a_baseline() {
    let g = small_geometry();
    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    receiver
        .accept(7, 1, &solid(g, 1, 1, 0, 0x0012_3456))
        .unwrap();
    let token = match receiver
        .accept(7, 1, &h(Operation::Commit, 1, 1, 0).encode())
        .unwrap()
    {
        Action::Commit(token) => token,
        _ => panic!(),
    };
    let mut calls = 0;
    let reply = receiver
        .commit_with(token, 11, |_, _| {
            calls += 1;
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(reply.status(), Err(Error::Timeout));
    assert_eq!(calls, 0);
    assert_eq!(receiver.retained_base(), None);
    assert_eq!(receiver.completed_frame(), None);
}

#[test]
fn maximum_geometry_and_run_cover_last_bitmap_word_without_unbounded_ranges() {
    let g = Geometry {
        width: 1920,
        height: 1080,
        assigned: Rectangle {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        },
        epoch: 11,
    };
    assert_eq!(g.tiles() as usize, MAX_TILES);
    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    initial_frame(&mut receiver, g);
    let mut tile = 0;
    let mut request = g.tiles() + 1;
    while tile < g.tiles() {
        let count = (g.tiles() - tile).min(u64::from(MAX_RETAIN_TILES)) as u32;
        assert!(matches!(
            receiver.accept(7, 1, &retain(request, 2, tile, count, 1)),
            Ok(Action::Retain(_))
        ));
        tile += u64::from(count);
        request += 1;
    }
    assert_eq!(receiver.completed_frame(), Some(2));
    assert_eq!(receiver.retained_base(), Some(2));
}

#[test]
fn retained_full_resynchronization_stays_dense_despite_sparse_history() {
    let g = small_geometry();
    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    initial_frame(&mut receiver, g);
    // With a confirmed baseline a later frame may skip unchanged tile 0.
    write_tile(&mut receiver, g, 3, 2, 1);
    assert_eq!(receiver.completed_frame(), Some(2));
    assert_eq!(receiver.retained_base(), Some(2));
    // RETAIN keeps explicit sequential coverage; its refusal drops the base.
    assert!(matches!(
        receiver.accept(7, 1, &retain(4, 3, 1, 1, 2)),
        Err(Error::Grid)
    ));
    assert_eq!(receiver.retained_base(), None);
    assert_eq!(receiver.completed_frame(), None);
    // The required full resynchronization may not skip tiles, even though
    // this epoch already had a complete frame.
    assert!(matches!(
        receiver.accept(7, 1, &begin(g, 5, 4, 1)),
        Err(Error::Grid)
    ));
    write_tile(&mut receiver, g, 6, 4, 0);
    write_tile(&mut receiver, g, 7, 4, 1);
    assert_eq!(receiver.retained_base(), Some(4));
    assert_eq!(receiver.completed_frame(), Some(4));
}

#[test]
fn sparse_frames_require_one_complete_frame_and_stay_increasing() {
    let g = Geometry {
        assigned: Rectangle {
            x: 8,
            y: 24,
            width: 35,
            height: 9,
        },
        ..geometry()
    };
    let mut receiver = Receiver::new(7, g, 100).unwrap();
    let mut request = 0;
    let mut commit = |receiver: &mut Receiver, frame: u64, tile: u64| {
        request += 1;
        let bytes = vec![0; g.rectangle(tile).unwrap().bytes()];
        let token = ready(receiver, g, request, frame, tile, &bytes);
        receiver
            .commit_with(token, 1, |_, _| Ok::<(), ()>(()))
            .unwrap();
    };
    // Before any complete frame: dense from tile 0, no gaps.
    assert!(matches!(
        receiver.accept(7, 1, &begin(g, 1, 1, 1)),
        Err(Error::Grid)
    ));
    commit(&mut receiver, 1, 0);
    assert!(matches!(
        receiver.accept(7, 1, &begin(g, 9, 1, 2)),
        Err(Error::Grid)
    ));
    for tile in 1..4 {
        commit(&mut receiver, 1, tile);
    }
    assert_eq!(receiver.completed_frame(), Some(1));
    // Afterwards a newer frame may send only changed tiles, but the frame is
    // complete only once its final tile has been committed.
    commit(&mut receiver, 2, 1);
    assert_eq!(receiver.completed_frame(), None);
    for (frame, tile) in [(2, 0), (2, 1), (1, 3)] {
        assert!(matches!(
            receiver.accept(7, 1, &begin(g, 20, frame, tile)),
            Err(Error::Grid)
        ));
    }
    commit(&mut receiver, 2, 3);
    assert_eq!(receiver.completed_frame(), Some(2));
    // A newer frame may also abandon nothing but its final tile.
    commit(&mut receiver, 3, 3);
    assert_eq!(receiver.completed_frame(), Some(3));
}
#[test]
fn sparse_partial_frame_keeps_peer_epoch_and_deadline_checks() {
    let g = Geometry {
        assigned: Rectangle {
            x: 8,
            y: 24,
            width: 35,
            height: 9,
        },
        ..geometry()
    };
    let mut receiver = Receiver::new(7, g, 10).unwrap();
    for tile in 0..g.tiles() {
        let r = g.rectangle(tile).unwrap();
        let token = ready(&mut receiver, g, tile + 1, 1, tile, &vec![0; r.bytes()]);
        receiver
            .commit_with(token, 1, |_, _| Ok::<(), ()>(()))
            .unwrap();
    }
    let begin_sparse = begin(g, 5, 2, 1);
    assert!(matches!(
        receiver.accept(8, 1, &begin_sparse),
        Err(Error::Access)
    ));
    let mut wrong_epoch = begin_sparse.clone();
    wrong_epoch[16..24].copy_from_slice(&12u64.to_le_bytes());
    assert!(matches!(
        receiver.accept(7, 1, &wrong_epoch),
        Err(Error::Epoch)
    ));
    let r = g.rectangle(1).unwrap();
    let token = ready(&mut receiver, g, 5, 2, 1, &vec![0; r.bytes()]);
    receiver
        .commit_with(token, 1, |_, _| Ok::<(), ()>(()))
        .unwrap();
    assert_eq!(receiver.completed_frame(), None);
    assert!(matches!(
        receiver.accept(7, 1, &begin_sparse),
        Err(Error::Replay)
    ));
    let last = g.tiles() - 1;
    let r = g.rectangle(last).unwrap();
    let token = ready(&mut receiver, g, 6, 2, last, &vec![0; r.bytes()]);
    let mut calls = 0;
    let reply = receiver
        .commit_with(token, 11, |_, _| {
            calls += 1;
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(reply.status(), Err(Error::Timeout));
    assert_eq!(calls, 0);
    assert_eq!(receiver.completed_frame(), None);
    let mut replacement = Receiver::new(7, Geometry { epoch: 12, ..g }, 10).unwrap();
    let mut first = begin(g, 1, 1, last);
    first[16..24].copy_from_slice(&12u64.to_le_bytes());
    assert!(matches!(replacement.accept(7, 1, &first), Err(Error::Grid)));
}

// SUR1 version 2: batched commit replies (R02 L1 design, section 8).
fn v2(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes[4..6].copy_from_slice(&BATCH_VERSION.to_le_bytes());
    bytes
}
fn commit2(request: u64, frame: u64, tile: u64, arg0: u32) -> Vec<u8> {
    Header {
        arg0,
        ..h(Operation::Commit, request, frame, tile)
    }
    .encode_version(BATCH_VERSION)
    .to_vec()
}
fn version(reply: &Reply) -> u16 {
    u16::from_le_bytes([reply.bytes()[4], reply.bytes()[5]])
}
/// Stages one complete version-2 tile from peer 7 at time 1.
fn stage2(receiver: &mut Receiver, g: Geometry, request: u64, frame: u64, tile: u64) {
    assert!(matches!(
        receiver.accept(7, 1, &v2(begin(g, request, frame, tile))),
        Ok(Action::Staged)
    ));
    let length = g.rectangle(tile).unwrap().bytes();
    for offset in (0..length).step_by(CHUNK) {
        let data = vec![0; CHUNK.min(length - offset)];
        assert!(matches!(
            receiver.accept(7, 1, &v2(chunk(request, frame, tile, offset, &data))),
            Ok(Action::Staged)
        ));
    }
}
fn ready2(
    receiver: &mut Receiver,
    g: Geometry,
    request: u64,
    frame: u64,
    tile: u64,
    arg0: u32,
) -> CommitReady {
    stage2(receiver, g, request, frame, tile);
    match receiver
        .accept(7, 1, &commit2(request, frame, tile, arg0))
        .unwrap()
    {
        Action::Commit(token) => token,
        _ => panic!("no complete token"),
    }
}
fn commit_tile2(
    receiver: &mut Receiver,
    g: Geometry,
    (request, frame, tile, arg0): (u64, u64, u64, u32),
    blits: &mut usize,
) -> Option<Reply> {
    let token = ready2(receiver, g, request, frame, tile, arg0);
    receiver
        .commit_batched(token, 1, |_, _| {
            *blits += 1;
            Ok::<(), ()>(())
        })
        .unwrap()
}
fn refused(receiver: &mut Receiver, bytes: &[u8], expected: Error) -> Option<Reply> {
    match receiver.accept(7, 1, bytes) {
        Err(error) => assert_eq!(error, expected),
        Ok(_) => panic!("accepted"),
    }
    receiver.reject(7, bytes, expected)
}
/// A version-2 receiver with tile 0 of frame 1 deferred (one blit).
fn open_batch(g: Geometry, blits: &mut usize) -> Receiver {
    let mut receiver = Receiver::new_retained_batched(7, g, 100).unwrap();
    assert!(commit_tile2(&mut receiver, g, (1, 1, 0, 1), blits).is_none());
    assert_eq!(*blits, 1);
    receiver
}

#[test]
fn batch_closing_reply_names_the_closing_tile_and_carries_the_batch_total() {
    let g = geometry();
    let mut receiver = Receiver::new_retained_batched(7, g, 100).unwrap();
    let mut blits = 0;
    for tile in 0..3 {
        assert!(commit_tile2(&mut receiver, g, (tile + 1, 1, tile, 1), &mut blits).is_none());
    }
    assert_eq!(blits, 3);
    let reply = commit_tile2(&mut receiver, g, (4, 1, 3, 0), &mut blits).unwrap();
    assert_eq!(version(&reply), BATCH_VERSION);
    let reply =
        Reply::decode_version(reply.bytes(), h(Operation::Commit, 4, 1, 3), BATCH_VERSION).unwrap();
    assert_eq!(reply.status(), Ok(()));
    assert_eq!(reply.pixels(), 4 * 256);
    assert!(Reply::decode(reply.bytes(), h(Operation::Commit, 4, 1, 3)).is_err());
    // Both counters reset: the next batch again admits three deferred tiles.
    for tile in 4..7 {
        assert!(commit_tile2(&mut receiver, g, (tile + 1, 1, tile, 1), &mut blits).is_none());
    }
    let reply = commit_tile2(&mut receiver, g, (8, 1, 7, 0), &mut blits).unwrap();
    assert_eq!((reply.status(), reply.pixels()), (Ok(()), 4 * 256));
    // A closing commit without deferred tiles is today's per-tile reply.
    let reply = commit_tile2(&mut receiver, g, (9, 1, 8, 0), &mut blits).unwrap();
    assert_eq!((reply.status(), reply.pixels()), (Ok(()), 256));
    assert_eq!(blits, 9);
    assert!(!receiver.is_closed());
}

#[test]
fn batch_rejection_names_the_failing_tile_and_blits_nothing_after_it() {
    let g = geometry();
    let mut blits = 0;
    let mut receiver = open_batch(g, &mut blits);
    // Tile 2 of the batch fails validation: a non-zero alpha byte.
    assert!(matches!(
        receiver.accept(7, 1, &v2(begin(g, 2, 1, 1))),
        Ok(Action::Staged)
    ));
    let mut pixels = vec![0; 1024];
    pixels[3] = 1;
    for (index, data) in pixels.chunks(CHUNK).enumerate() {
        assert!(matches!(
            receiver.accept(7, 1, &v2(chunk(2, 1, 1, index * CHUNK, data))),
            Ok(Action::Staged)
        ));
    }
    let reply = refused(&mut receiver, &commit2(2, 1, 1, 1), Error::Pixels).unwrap();
    let reply =
        Reply::decode_version(reply.bytes(), h(Operation::Commit, 2, 1, 1), BATCH_VERSION).unwrap();
    assert_eq!((reply.status(), reply.pixels()), (Err(Error::Pixels), 0));
    assert!(receiver.is_closed());
    // A valid tile 3 after the failure gets no reply and is never blitted.
    let r = g.rectangle(2).unwrap();
    let mut tile3 = vec![v2(begin(g, 3, 1, 2))];
    for offset in (0..r.bytes()).step_by(CHUNK) {
        tile3.push(v2(chunk(
            3,
            1,
            2,
            offset,
            &vec![0; CHUNK.min(1024 - offset)],
        )));
    }
    tile3.push(commit2(3, 1, 2, 0));
    for message in tile3 {
        assert!(refused(&mut receiver, &message, Error::Closed).is_none());
    }
    assert_eq!(blits, 1);
    assert_eq!(receiver.completed_frame(), None);
}

#[test]
fn batch_refusals_are_decided_before_the_blit_and_retire_the_receiver() {
    let g = geometry();
    // arg0 = 2 in a version-2 epoch: a Malformed reply, then retire.
    let mut blits = 0;
    let mut receiver = open_batch(g, &mut blits);
    stage2(&mut receiver, g, 2, 1, 1);
    let reply = refused(&mut receiver, &commit2(2, 1, 1, 2), Error::Malformed).unwrap();
    assert_eq!(
        (reply.status(), version(&reply)),
        (Err(Error::Malformed), BATCH_VERSION)
    );
    assert!(receiver.is_closed());
    assert_eq!(blits, 1);
    // arg0 != 0 in a version-1 epoch, batch-capable or not: no reply.
    for mut receiver in [
        Receiver::new_retained_batched(7, g, 100).unwrap(),
        Receiver::new_retained(7, g, 100).unwrap(),
    ] {
        receiver.accept(7, 1, &begin(g, 1, 1, 0)).unwrap();
        for offset in (0..1024).step_by(CHUNK) {
            receiver
                .accept(
                    7,
                    1,
                    &chunk(1, 1, 0, offset, &vec![0; CHUNK.min(1024 - offset)]),
                )
                .unwrap();
        }
        let deferred = Header {
            arg0: 1,
            ..h(Operation::Commit, 1, 1, 0)
        }
        .encode();
        assert!(refused(&mut receiver, &deferred, Error::Malformed).is_none());
        assert!(!receiver.is_closed());
        assert!(matches!(
            receiver.accept(7, 1, &h(Operation::Commit, 1, 1, 0).encode()),
            Ok(Action::Commit(_))
        ));
    }
    // A deferred Commit on the frame's last tile: Grid.
    let small = small_geometry();
    assert_eq!(small.tiles(), 2);
    let mut blits = 0;
    let mut receiver = open_batch(small, &mut blits);
    stage2(&mut receiver, small, 2, 1, 1);
    let reply = refused(&mut receiver, &commit2(2, 1, 1, 1), Error::Grid).unwrap();
    assert_eq!(
        (reply.status(), version(&reply)),
        (Err(Error::Grid), BATCH_VERSION)
    );
    assert!(receiver.is_closed());
    assert_eq!(blits, 1);
    assert_eq!(receiver.completed_frame(), None);
    // A deferred Commit while three tiles are already deferred: Length.
    let mut blits = 0;
    let mut receiver = open_batch(g, &mut blits);
    for tile in 1..3 {
        assert!(commit_tile2(&mut receiver, g, (tile + 1, 1, tile, 1), &mut blits).is_none());
    }
    stage2(&mut receiver, g, 4, 1, 3);
    let reply = refused(&mut receiver, &commit2(4, 1, 3, 1), Error::Length).unwrap();
    assert_eq!(
        (reply.status(), version(&reply)),
        (Err(Error::Length), BATCH_VERSION)
    );
    assert!(receiver.is_closed());
    assert_eq!(blits, 3);
    // Retain and Info in an open batch: Busy. A later frame's Begin: Grid.
    let info = h(Operation::Info, 2, 0, 0).encode().to_vec();
    for (message, error, reply_version) in [
        (v2(retain(2, 1, 1, 1, 1)), Error::Busy, BATCH_VERSION),
        (info, Error::Busy, VERSION),
        (v2(begin(g, 2, 2, 0)), Error::Grid, BATCH_VERSION),
    ] {
        let mut blits = 0;
        let mut receiver = open_batch(g, &mut blits);
        let reply = refused(&mut receiver, &message, error).unwrap();
        assert_eq!(
            (reply.status(), version(&reply)),
            (Err(error), reply_version)
        );
        assert!(receiver.is_closed());
        assert_eq!(blits, 1);
    }
}

#[test]
fn version_cases_fail_closed_and_refusals_never_fix_the_version() {
    let g = geometry();
    // Version 3 to a batch-capable receiver, version 2 to one that is not.
    let mut v3 = begin(g, 1, 1, 0);
    v3[4..6].copy_from_slice(&3u16.to_le_bytes());
    for (mut receiver, unknown, valid) in [
        (
            Receiver::new_retained_batched(7, g, 100).unwrap(),
            v3,
            v2(begin(g, 1, 1, 0)),
        ),
        (
            Receiver::new_retained(7, g, 100).unwrap(),
            v2(begin(g, 1, 1, 0)),
            begin(g, 1, 1, 0),
        ),
    ] {
        assert!(refused(&mut receiver, &unknown, Error::Malformed).is_none());
        assert!(!receiver.is_closed());
        assert!(matches!(receiver.accept(7, 1, &valid), Ok(Action::Staged)));
    }
    // Version 1 in a version-2 epoch: a Malformed reply in version 2, retire.
    let mut receiver = Receiver::new_retained_batched(7, g, 100).unwrap();
    assert!(matches!(
        receiver.accept(7, 1, &v2(begin(g, 1, 1, 0))),
        Ok(Action::Staged)
    ));
    let reply = refused(
        &mut receiver,
        &chunk(1, 1, 0, 0, &[0; CHUNK]),
        Error::Malformed,
    )
    .unwrap();
    assert_eq!(
        (reply.status(), version(&reply)),
        (Err(Error::Malformed), BATCH_VERSION)
    );
    assert!(receiver.is_closed());
    // Version 2 in a version-1 epoch: no reply, and the receiver stays open.
    let mut receiver = Receiver::new_retained_batched(7, g, 100).unwrap();
    let mut blits = 0;
    receiver.accept(7, 1, &begin(g, 1, 1, 0)).unwrap();
    let late = v2(chunk(1, 1, 0, 0, &[0; CHUNK]));
    assert!(refused(&mut receiver, &late, Error::Malformed).is_none());
    assert!(!receiver.is_closed());
    for offset in (0..1024).step_by(CHUNK) {
        receiver
            .accept(
                7,
                1,
                &chunk(1, 1, 0, offset, &vec![0; CHUNK.min(1024 - offset)]),
            )
            .unwrap();
    }
    let Action::Commit(token) = receiver
        .accept(7, 1, &h(Operation::Commit, 1, 1, 0).encode())
        .unwrap()
    else {
        panic!("no complete token")
    };
    let reply = receiver
        .commit_with(token, 1, |_, _| {
            blits += 1;
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(
        (reply.status(), version(&reply), blits),
        (Ok(()), VERSION, 1)
    );
    // Refusals for peer, epoch, replay and position leave the version open.
    let mut receiver = Receiver::new_retained_batched(7, g, 100).unwrap();
    assert!(matches!(
        receiver.accept(7, 1, &h(Operation::Info, 1, 0, 0).encode()),
        Ok(Action::Info(_))
    ));
    let mut stale = v2(begin(g, 2, 1, 0));
    stale[16..24].copy_from_slice(&12u64.to_le_bytes());
    assert!(matches!(
        receiver.accept(8, 1, &v2(begin(g, 2, 1, 0))),
        Err(Error::Access)
    ));
    assert!(receiver
        .reject(8, &v2(begin(g, 2, 1, 0)), Error::Access)
        .is_none());
    assert!(refused(&mut receiver, &stale, Error::Epoch).is_none());
    assert!(refused(&mut receiver, &v2(begin(g, 1, 1, 0)), Error::Replay).is_none());
    let position = refused(&mut receiver, &v2(begin(g, 2, 1, 1)), Error::Grid).unwrap();
    assert_eq!(version(&position), BATCH_VERSION);
    assert!(!receiver.is_closed());
    // Version 1 is still admissible, and then it is the epoch's version.
    assert!(matches!(
        receiver.accept(7, 1, &begin(g, 3, 1, 0)),
        Ok(Action::Staged)
    ));
    let late = v2(chunk(3, 1, 0, 0, &[0; CHUNK]));
    assert!(refused(&mut receiver, &late, Error::Malformed).is_none());
    assert!(!receiver.is_closed());
}

#[test]
fn old_epoch_batch_traffic_cannot_retire_or_fix_a_rebound_receiver() {
    let g = geometry();
    let rebound = Geometry { epoch: 12, ..g };
    // Trailing epoch-11 tiles of a failed batch, in both versions.
    let mut old = vec![v2(begin(g, 5, 1, 1)), begin(g, 5, 1, 1)];
    for offset in (0..1024).step_by(CHUNK) {
        old.push(v2(chunk(
            5,
            1,
            1,
            offset,
            &vec![0; CHUNK.min(1024 - offset)],
        )));
    }
    old.push(commit2(5, 1, 1, 1));
    old.push(commit2(5, 1, 1, 0));
    let mut receiver = Receiver::new_retained_batched(7, rebound, 100).unwrap();
    for message in &old {
        assert!(refused(&mut receiver, message, Error::Epoch).is_none());
        assert!(!receiver.is_closed());
    }
    // The version is still open: version 1 or 2 may fix it. Fix version 2.
    let epoch12 = |mut bytes: Vec<u8>| {
        bytes[16..24].copy_from_slice(&12u64.to_le_bytes());
        bytes
    };
    let mut blits = 0;
    assert!(matches!(
        receiver.accept(7, 1, &epoch12(v2(begin(g, 1, 1, 0)))),
        Ok(Action::Staged)
    ));
    for offset in (0..1024).step_by(CHUNK) {
        receiver
            .accept(
                7,
                1,
                &epoch12(v2(chunk(
                    1,
                    1,
                    0,
                    offset,
                    &vec![0; CHUNK.min(1024 - offset)],
                ))),
            )
            .unwrap();
    }
    let Action::Commit(token) = receiver
        .accept(7, 1, &epoch12(commit2(1, 1, 0, 1)))
        .unwrap()
    else {
        panic!("no complete token")
    };
    assert!(receiver
        .commit_batched(token, 1, |_, _| {
            blits += 1;
            Ok::<(), ()>(())
        })
        .unwrap()
        .is_none());
    // Old-epoch traffic inside the open batch: no reply, still open.
    for message in &old {
        assert!(refused(&mut receiver, message, Error::Epoch).is_none());
        assert!(!receiver.is_closed());
    }
    assert!(matches!(
        receiver.accept(7, 1, &epoch12(v2(begin(g, 2, 1, 1)))),
        Ok(Action::Staged)
    ));
    for offset in (0..1024).step_by(CHUNK) {
        receiver
            .accept(
                7,
                1,
                &epoch12(v2(chunk(
                    2,
                    1,
                    1,
                    offset,
                    &vec![0; CHUNK.min(1024 - offset)],
                ))),
            )
            .unwrap();
    }
    let Action::Commit(token) = receiver
        .accept(7, 1, &epoch12(commit2(2, 1, 1, 0)))
        .unwrap()
    else {
        panic!("no complete token")
    };
    let reply = receiver
        .commit_batched(token, 1, |_, _| {
            blits += 1;
            Ok::<(), ()>(())
        })
        .unwrap()
        .unwrap();
    assert_eq!((reply.status(), reply.pixels(), blits), (Ok(()), 512, 2));
}

#[test]
fn every_version_2_reply_builder_writes_version_2() {
    let g = small_geometry();
    // Positive commit and retain replies.
    let mut receiver = Receiver::new_retained_batched(7, g, 100).unwrap();
    let mut blits = 0;
    assert!(commit_tile2(&mut receiver, g, (1, 1, 0, 1), &mut blits).is_none());
    let closing = commit_tile2(&mut receiver, g, (2, 1, 1, 0), &mut blits).unwrap();
    assert_eq!(
        (closing.status(), version(&closing)),
        (Ok(()), BATCH_VERSION)
    );
    assert_eq!(receiver.retained_base(), Some(1));
    let Action::Retain(retained) = receiver.accept(7, 1, &v2(retain(3, 2, 0, 2, 1))).unwrap()
    else {
        panic!("no retain reply")
    };
    assert_eq!(
        (retained.retained_tiles(), version(&retained)),
        (2, BATCH_VERSION)
    );
    // The Info reply stays version 1 in a version-2 epoch.
    let info = h(Operation::Info, 4, 0, 0);
    let Action::Info(reply) = receiver.accept(7, 1, &info.encode()).unwrap() else {
        panic!("no info reply")
    };
    assert_eq!(version(&reply), VERSION);
    assert_eq!(
        Reply::decode(reply.bytes(), info).unwrap().geometry(),
        Ok(g)
    );
    // expire: Timeout in version 2, then retire.
    let mut receiver = Receiver::new_retained_batched(7, g, 100).unwrap();
    stage2(&mut receiver, g, 1, 1, 0);
    let expired = receiver.expire(101).unwrap().unwrap();
    assert_eq!(
        (expired.status(), version(&expired)),
        (Err(Error::Timeout), BATCH_VERSION)
    );
    assert!(receiver.is_closed());
    // commit_with/commit_batched errors: Timeout, full-sync Grid, Blit.
    for case in 0..3 {
        let mut receiver = Receiver::new_retained_batched(7, g, 100).unwrap();
        let token = ready2(&mut receiver, g, 1, 1, 0, 0);
        let (now, expected) = match case {
            0 => (101, Error::Timeout),
            1 => {
                // A refused message without reject invalidates the backing.
                assert!(matches!(
                    receiver.accept(7, 1, &h(Operation::Info, 2, 0, 0).encode()),
                    Err(Error::Busy)
                ));
                (1, Error::Grid)
            }
            _ => (1, Error::Blit),
        };
        let mut calls = 0;
        let reply = receiver
            .commit_with(token, now, |_, _| {
                calls += 1;
                Err::<(), ()>(())
            })
            .unwrap();
        assert_eq!(
            (reply.status(), version(&reply)),
            (Err(expected), BATCH_VERSION)
        );
        assert_eq!(calls, usize::from(case == 2));
        assert!(receiver.is_closed());
    }
    // A deferred token cannot complete through commit_with.
    let mut receiver = Receiver::new_retained_batched(7, g, 100).unwrap();
    let token = ready2(&mut receiver, g, 1, 1, 0, 1);
    let mut calls = 0;
    assert!(matches!(
        receiver.commit_with(token, 1, |_, _| {
            calls += 1;
            Ok::<(), ()>(())
        }),
        Err(Error::Token)
    ));
    assert_eq!(calls, 0);
    // Before the version is fixed, an error reply carries the message's version.
    let mut receiver = Receiver::new_retained_batched(7, g, 100).unwrap();
    let v1 = refused(&mut receiver, &begin(g, 1, 1, 1), Error::Grid).unwrap();
    let v2 = refused(&mut receiver, &v2(begin(g, 2, 1, 1)), Error::Grid).unwrap();
    assert_eq!((version(&v1), version(&v2)), (VERSION, BATCH_VERSION));
    assert!(!receiver.is_closed());
}

fn cursor(request: u64, code: u32) -> Header {
    Header {
        arg0: code,
        ..h(Operation::Cursor, request, 0, 0)
    }
}

#[test]
fn cursor_role_is_bound_to_peer_epoch_order_and_never_stages() {
    // ADR-CURSOR-APP-ROLE-20261217 items 2, 4 and 10.
    let g = geometry();
    let mut receiver = Receiver::new(7, g, 100).unwrap();
    receiver.enable_cursor();
    match receiver.accept(7, 1, &cursor(1, 1).encode()) {
        Ok(Action::Cursor(1, reply)) => {
            let decoded = Reply::decode_version(reply.bytes(), cursor(1, 1), VERSION).unwrap();
            assert_eq!(decoded.status(), Ok(()));
        }
        _ => panic!("cursor not accepted"),
    }
    // Unknown codes reach the compositor unchanged; it maps them to default.
    assert!(matches!(
        receiver.accept(7, 1, &cursor(2, 9999).encode()),
        Ok(Action::Cursor(9999, _))
    ));
    // Foreign sender, stale epoch and replay are refused.
    assert!(matches!(
        receiver.accept(8, 1, &cursor(3, 1).encode()),
        Err(Error::Access)
    ));
    let mut stale = cursor(3, 1).encode();
    stale[16..24].copy_from_slice(&12u64.to_le_bytes());
    assert!(matches!(receiver.accept(7, 1, &stale), Err(Error::Epoch)));
    assert!(matches!(
        receiver.accept(7, 1, &cursor(2, 1).encode()),
        Err(Error::Replay)
    ));
    // Malformed: frame, tile, arg1 or length.
    for bad in [
        Header {
            frame: 1,
            ..cursor(3, 1)
        }
        .encode()
        .to_vec(),
        Header {
            tile: 1,
            ..cursor(3, 1)
        }
        .encode()
        .to_vec(),
        Header {
            arg1: 1,
            ..cursor(3, 1)
        }
        .encode()
        .to_vec(),
        [cursor(3, 1).encode().as_slice(), &[0]].concat(),
    ] {
        assert!(matches!(receiver.accept(7, 1, &bad), Err(Error::Malformed)));
    }
    // Compositor-owned roles are refused with a decodable Cursor refusal.
    for (request, code) in [(3, 14), (4, 15)] {
        let bytes = cursor(request, code).encode();
        let error = match receiver.accept(7, 1, &bytes) {
            Err(error) => error,
            Ok(_) => panic!("compositor-owned role accepted"),
        };
        assert_eq!(error, Error::Access);
        let refusal = receiver.reject(7, &bytes, error).unwrap();
        let decoded =
            Reply::decode_version(refusal.bytes(), cursor(request, code), VERSION).unwrap();
        assert_eq!(decoded.status(), Err(Error::Access));
    }
    assert_eq!(CURSOR_COMPOSITOR_OWNED, [14, 15]);
    // A role request cannot complete or cancel a staged tile, even
    // when it reuses that tile's request number.
    assert!(matches!(
        receiver.accept(7, 1, &begin(g, 10, 1, 0)),
        Ok(Action::Staged)
    ));
    for request in [11, 10] {
        let bytes = cursor(request, 1).encode();
        assert!(matches!(receiver.accept(7, 1, &bytes), Err(Error::Busy)));
        assert!(receiver.reject(7, &bytes, Error::Busy).is_none());
    }
    // A retired receiver accepts nothing.
    receiver.retire();
    assert!(receiver.accept(7, 1, &cursor(20, 1).encode()).is_err());
}

#[test]
fn a_cursor_without_a_reply_does_not_invalidate_the_staged_retained_tile() {
    let g = small_geometry();
    let mut receiver = Receiver::new_retained(7, g, 10).unwrap();
    receiver.enable_cursor();
    initial_frame(&mut receiver, g);
    let pixels = vec![0; g.rectangle(0).unwrap().bytes()];
    let token = ready(&mut receiver, g, 3, 2, 0, &pixels);
    let bytes = cursor(4, 1).encode();
    assert!(matches!(receiver.accept(7, 1, &bytes), Err(Error::Busy)));
    assert!(receiver.reject(7, &bytes, Error::Busy).is_none());
    let reply = receiver
        .commit_with(token, 1, |_, _| Ok::<(), ()>(()))
        .unwrap();
    assert_eq!(reply.status(), Ok(()));
    write_tile(&mut receiver, g, 5, 2, 1);
    assert_eq!(receiver.retained_base(), Some(2));
}

#[test]
fn a_receiver_without_cursor_drops_it_without_reply_or_state_change() {
    // ADR item 5: a receiver that did not opt in treats operation 7 exactly
    // like an unknown operation (8 here).
    let g = geometry();
    let mut receiver = Receiver::new(7, g, 100).unwrap();
    let mut unknown = cursor(1, 1).encode();
    unknown[6..8].copy_from_slice(&8u16.to_le_bytes());
    for bytes in [cursor(1, 1).encode(), unknown] {
        let Err(error) = receiver.accept(7, 1, &bytes) else {
            panic!("operation accepted without opt-in");
        };
        assert_eq!(error, Error::Malformed);
        assert!(receiver.reject(7, &bytes, error).is_none());
    }
    // Request 1 was not consumed, and a tile still completes.
    let token = ready(&mut receiver, g, 1, 1, 0, &[0; 1024]);
    receiver
        .commit_with(token, 1, |_, _| Ok::<(), ()>(()))
        .unwrap();
}

#[test]
fn cursor_never_fixes_the_epoch_version() {
    // Review finding 9: a version-1 Cursor before batching must not make a
    // later version-2 Begin fatal.
    let g = geometry();
    let mut receiver = Receiver::new_retained_batched(7, g, 100).unwrap();
    receiver.enable_cursor();
    assert!(matches!(
        receiver.accept(7, 1, &cursor(1, 1).encode()),
        Ok(Action::Cursor(1, _))
    ));
    let mut v2 = begin(g, 2, 1, 0);
    v2[4..6].copy_from_slice(&BATCH_VERSION.to_le_bytes());
    assert!(matches!(receiver.accept(7, 1, &v2), Ok(Action::Staged)));
}

fn documents(request: u64, list: u64, count: u32, body: &[u8]) -> Vec<u8> {
    let header = Header {
        arg0: count,
        arg1: body.len() as u32,
        ..h(Operation::Documents, request, list, 0)
    };
    [header.encode().as_slice(), body].concat()
}

#[test]
fn a_list_of_documents_is_whole_and_plain_or_refused() {
    let mut receiver = Receiver::new(7, geometry(), 100).unwrap();
    let two = documents(1, 9, 2, b"\x01a\x04\xf0\x9f\x8c\x8d");
    // Only a receiver that is made for it knows the message.
    assert!(matches!(receiver.accept(7, 1, &two), Err(Error::Malformed)));
    receiver.enable_documents();
    assert!(matches!(receiver.accept(8, 1, &two), Err(Error::Access)));
    match receiver.accept(7, 1, &two) {
        Ok(Action::Documents(9, names, _)) => {
            assert!(names.names().eq(["a", "\u{1f30d}"]));
        }
        _ => panic!("a good list was refused"),
    }
    assert!(matches!(receiver.accept(7, 1, &two), Err(Error::Replay)));
    match receiver.accept(7, 1, &documents(2, 9, 0, &[])) {
        Ok(Action::Documents(9, names, _)) => assert_eq!(names, Documents::EMPTY),
        _ => panic!("an empty list was refused"),
    }
    let long = [&[33][..], &[b'n'; 33]].concat();
    let seven = b"\x01a".repeat(7);
    for (count, body) in [
        (1, &b""[..]),
        (0, b"\x01a"),
        (2, b"\x01a"),
        (1, b"\x02a"),
        (1, b"\x01ab"),
        (1, b"\x00"),
        (1, b"\x01\xff"),
        (1, b"\x02a\n"),
        (1, b"\x02\xc2\x85"),
        // Text direction and lines: U+061C, U+200E, U+200F, U+2028, U+2029, U+202E, U+2066.
        (1, b"\x03a\xd8\x9c"),
        (1, b"\x04a\xe2\x80\x8e"),
        (1, b"\x04a\xe2\x80\x8f"),
        (1, b"\x04a\xe2\x80\xa8"),
        (1, b"\x04a\xe2\x80\xa9"),
        (1, b"\x04a\xe2\x80\xae"),
        (1, b"\x04a\xe2\x81\xa6"),
        (1, &long),
        (6, &seven),
        (7, &seven),
    ] {
        let refused = receiver.accept(7, 1, &documents(3, 9, count, body));
        assert!(matches!(refused, Err(Error::Malformed)), "{count} {body:?}");
    }
    // No list has number 0.
    let none = receiver.accept(7, 1, &documents(3, 0, 0, &[]));
    assert!(matches!(none, Err(Error::Malformed)));
}

#[test]
fn six_whole_names_fit_and_a_seventh_does_not() {
    let mut names = Documents::EMPTY;
    let longest = "n".repeat(MAX_DOCUMENT_NAME);
    assert!(!names.push("") && !names.push("a\tb") && !names.push(&"n".repeat(33)));
    assert!((0..MAX_DOCUMENTS).all(|_| names.push(&longest)));
    assert!(!names.push("a"));
    assert_eq!(names.names().count(), MAX_DOCUMENTS);
}

#[test]
fn what_became_of_a_document_names_its_list_and_line() {
    let mut receiver = Receiver::new(7, geometry(), 100).unwrap();
    receiver.enable_documents();
    let message = |request, line, result| Header {
        arg0: result,
        ..h(Operation::DocumentOpened, request, 9, line)
    };
    for (request, line, result, opened) in [
        (1, 1, 0, Opened::Opened),
        (2, 6, 1, Opened::Refused),
        (3, 3, 2, Opened::Gone),
    ] {
        match receiver.accept(7, 1, &message(request, line, result).encode()) {
            Ok(Action::DocumentOpened(9, at, found, _)) => {
                assert_eq!((at as u64, found), (line, opened));
            }
            _ => panic!("{line} {result}"),
        }
    }
    for (line, result) in [(0, 0), (7, 0), (1, 3)] {
        let refused = receiver.accept(7, 1, &message(4, line, result).encode());
        assert!(matches!(refused, Err(Error::Malformed)), "{line} {result}");
    }
}

#[test]
fn a_list_between_the_parts_of_a_tile_waits_and_harms_nothing() {
    let g = geometry();
    let mut receiver = Receiver::new(7, g, 100).unwrap();
    receiver.enable_documents();
    receiver.accept(7, 1, &begin(g, 1, 1, 0)).unwrap();
    let list = documents(2, 9, 0, &[]);
    assert!(matches!(receiver.accept(7, 1, &list), Err(Error::Busy)));
    assert!(receiver.reject(7, &list, Error::Busy).is_none());
    let part = chunk(1, 1, 0, 0, &[0; CHUNK]);
    assert!(matches!(receiver.accept(7, 1, &part), Ok(Action::Staged)));
}
