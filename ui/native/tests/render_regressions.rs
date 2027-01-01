use nieuw_os_document_session::volume::{Error as StorageError, ListEntry};
use nieuw_os_graphics::{
    blend,
    text::labels::{DUTCH, ENGLISH, UI},
    theme::{rgb, ORBITAAL_DARK},
    tokens::dark,
    Font, Size, Weight,
};
use nieuw_os_materiaal::{
    controller::{Error as UiError, Focus, Screen, Status, View},
    design,
    desktop::{Desktop, Page, Target},
    render::{compact_status_label, status_label, Frame, Layout, Role, SemanticId, SemanticNode},
    Scale, Viewport, TILE_HEIGHT, TILE_PIXELS, TILE_WIDTH,
};

fn view<'a>(viewport: Viewport, objects: &'a [ListEntry]) -> View<'a> {
    static WORKSPACE: nieuw_os_materiaal::workspace::Workspace =
        nieuw_os_materiaal::workspace::Workspace::new();
    View {
        high_contrast: false,
        choosing: false,
        draw_pointer: true,
        desktop: None,
        viewport,
        generation: 1,
        dirty: true,
        screen: Screen::Material,
        tool: Default::default(),
        focus: Focus::New,
        status: Status::Ready,
        objects,
        workspace: &WORKSPACE,
        kept: None,
        list_loaded: true,
        list_scroll: 0,
        contents: None,
        proposed: None,
        protected: false,
        title: b"Materiaal",
        revision: 0,
        caret: 0,
        caret_trailing: false,
        anchor: 0,
        scroll: 0,
        editable: true,
        can_save: false,
        conflicted: false,
        can_inspect: false,
        saving: false,
        document_dirty: false,
        app_close_requested: false,
        cursor: None,
        document_menu: None,
        sheets: false,
    }
}

#[test]
fn semantics_budget_includes_paging_and_preserves_short_output() {
    let mut objects = [ListEntry::EMPTY; 8];
    for (index, object) in objects.iter_mut().enumerate() {
        object.object = index as u64;
        object.name[0] = b'A' + index as u8;
        object.name_length = 1;
    }
    let viewport = Viewport::new(800, 600, Scale::Percent100, 1).unwrap();
    let frame = Frame::new(view(viewport, &objects));

    let mut nodes = [SemanticNode::EMPTY; 17];
    let count = frame.semantics(&mut nodes).unwrap();
    assert_eq!(count, 17);
    assert_eq!(
        nodes[..count]
            .iter()
            .filter(|node| node.role == Role::ListItem)
            .count(),
        6
    );
    assert!(nodes[..count]
        .iter()
        .any(|node| node.id == SemanticId::PreviousPage));
    assert!(nodes[..count]
        .iter()
        .any(|node| node.id == SemanticId::NextPage));
    assert_eq!(nodes[count - 1].id, SemanticId::Status);

    let mut short = [SemanticNode::EMPTY; 16];
    assert!(frame.semantics(&mut short).is_err());
    assert!(short.iter().all(|node| node.id == SemanticId::Empty));
}

#[test]
fn window_semantic_bounds_match_physical_viewport_at_100_and_200_percent() {
    for (scale, width, height) in [(Scale::Percent100, 800, 600), (Scale::Percent200, 800, 600)] {
        let viewport = Viewport::new(width, height, scale, 1).unwrap();
        let frame = Frame::new(view(viewport, &[]));
        let mut nodes = [SemanticNode::EMPTY; 15];
        let count = frame.semantics(&mut nodes).unwrap();
        let window = nodes[..count]
            .iter()
            .find(|node| node.id == SemanticId::Window)
            .unwrap();
        assert_eq!(window.bounds.x, 0);
        assert_eq!(window.bounds.y, 0);
        assert_eq!(window.bounds.width, width);
        assert_eq!(window.bounds.height, height);
    }
}

fn pixel(frame: &Frame<'_>, x: u32, y: u32) -> u32 {
    let mut tile = [0; TILE_PIXELS];
    let rect = frame
        .render_tile(
            x / TILE_WIDTH * TILE_WIDTH,
            y / TILE_HEIGHT * TILE_HEIGHT,
            &mut tile,
        )
        .unwrap();
    tile[((y - rect.y) * rect.width + x - rect.x) as usize]
}

fn image(frame: &Frame<'_>, width: u32, height: u32) -> Vec<u32> {
    let mut pixels = vec![0; (width * height) as usize];
    let mut tile = [0; TILE_PIXELS];
    for rect in frame.tiles() {
        let rect = frame.render_tile(rect.x, rect.y, &mut tile).unwrap();
        for row in 0..rect.height {
            let source = (row * rect.width) as usize;
            let destination = (rect.y + row) as usize * width as usize + rect.x as usize;
            pixels[destination..destination + rect.width as usize]
                .copy_from_slice(&tile[source..source + rect.width as usize]);
        }
    }
    pixels
}

#[test]
fn library_search_scope_is_visible_and_accessible_at_both_scales() {
    assert_eq!(ENGLISH.search_hint(), "Search by name or content · Ctrl+F");
    assert_eq!(DUTCH.search_hint(), "Zoek op naam of inhoud · Ctrl+F");
    assert_eq!(ENGLISH.search_files(), "Search by name or content");
    assert_eq!(DUTCH.search_files(), "Zoek op naam of inhoud");
    assert_eq!(ENGLISH.search_compact(), "Name/content");
    assert_eq!(DUTCH.search_compact(), "Naam/inhoud");
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            for (width, height, scale, expected) in [
                (1280, 720, Scale::Percent100, UI.search_files()),
                (1920, 1080, Scale::Percent200, UI.search_files()),
                (320, 300, Scale::Percent100, UI.search_compact()),
                (640, 600, Scale::Percent200, UI.search_compact()),
            ] {
                let host = common::Host::new();
                let (mut d, mut o, mut s) = ([0; 4096], [0; 4096], [0; 4096]);
                let mut ui = common::controller(
                    &host,
                    nieuw_os_document_session::EditMode::ReadOnly,
                    nieuw_os_document_session::volume::Buffers {
                        draft: &mut d,
                        original: &mut o,
                        staging: &mut s,
                    },
                );
                let viewport = Viewport::new(width, height, scale, 2).unwrap();
                ui.resize(viewport).unwrap();
                ui.refresh().unwrap();
                let field = Layout::for_screen(viewport, Screen::Material).search;
                let factor = scale.factor();
                let font = Font::new(Size::Body, Weight::Regular, scale == Scale::Percent200);
                assert!(font.measure(expected) <= (field.width - 24) * factor);
                for high_contrast in [false, true] {
                    ui.set_search_query("").unwrap();
                    let mut empty = ui.view();
                    empty.focus = Focus::New;
                    empty.high_contrast = high_contrast;
                    let frame = Frame::new(empty);
                    let mut nodes = [SemanticNode::EMPTY; 16];
                    let count = frame.semantics(&mut nodes).unwrap();
                    let search = nodes[..count].iter().find(|node| node.id == SemanticId::LibrarySearch).unwrap();
                    assert_eq!(search.label, UI.search_hint());
                    assert!(search.actions.set_value);
                    let placeholder = image(&frame, width, height);
                    // Enter the expected hint through the real controller. Its
                    // glyph mask must match the placeholder exactly; elision or
                    // the old label cannot pass by merely fitting the rectangle.
                    ui.set_search_query(expected).unwrap();
                    let mut value = ui.view();
                    value.focus = Focus::New;
                    value.high_contrast = high_contrast;
                    let typed = image(&Frame::new(value), width, height);
                    let background = ((field.y + 8) * factor * width + (field.x + 12) * factor) as usize;
                    let mut ink = 0;
                    for y in (field.y + 10) * factor..(field.y + 34) * factor {
                        for x in (field.x + 12) * factor..(field.x + field.width - 12) * factor {
                            let at = (y * width + x) as usize;
                            let expected_ink = typed[at] != typed[background];
                            ink += usize::from(expected_ink);
                            assert_eq!(placeholder[at] != placeholder[background], expected_ink,
                                "{width}x{height}, {scale:?}, contrast {high_contrast}, pixel {x},{y}");
                        }
                    }
                    assert!(ink > 0);
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn search_miss_renders_distinct_empty_copy_and_clearing_it_restores_the_library() {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            for (width, height, scale) in [
                (1280, 720, Scale::Percent100),
                (1920, 1080, Scale::Percent200),
                (320, 288, Scale::Percent100),
                (640, 576, Scale::Percent200),
                (320, 300, Scale::Percent100),
                (640, 600, Scale::Percent200),
                (320, 240, Scale::Percent100),
                (640, 480, Scale::Percent200),
            ] {
                let host = common::Host::new();
                let (mut draft, mut original, mut staging) = ([0; 4096], [0; 4096], [0; 4096]);
                let mut ui = common::controller(
                    &host,
                    nieuw_os_document_session::EditMode::ReadWrite,
                    nieuw_os_document_session::volume::Buffers {
                        draft: &mut draft,
                        original: &mut original,
                        staging: &mut staging,
                    },
                );
                let viewport = Viewport::new(width, height, scale, 2).unwrap();
                ui.resize(viewport).unwrap();
                ui.refresh().unwrap();
                let layout = Layout::for_screen(viewport, Screen::Material);
                for high_contrast in [false, true] {
                    ui.set_search_query("").unwrap();
                    let mut empty_view = ui.view();
                    empty_view.high_contrast = high_contrast;
                    let empty = image(&Frame::new(empty_view), width, height);
                    ui.set_search_query("onbekend").unwrap();
                    let mut missing_view = ui.view();
                    missing_view.high_contrast = high_contrast;
                    let missing = image(&Frame::new(missing_view), width, height);
                    // Inspect the list body only: a changed search field cannot
                    // make this pass while the old empty-library copy remains.
                    let factor = scale.factor();
                    assert!(
                        (layout.list_top * factor..layout.list_bottom * factor).any(|y| {
                            (layout.content_left() * factor..width - design::PAD * factor)
                                .any(|x| empty[(y * width + x) as usize] != missing[(y * width + x) as usize])
                        }),
                        "{width}x{height}, {scale:?}, high contrast {high_contrast}: search miss reused empty-library copy"
                    );
                    // The button is painted before the empty copy. Neither the
                    // title nor a second body line may overwrite its pixels.
                    let button = layout.recently_deleted.physical(scale);
                    for y in button.y..button.y + button.height {
                        let start = (y * width + button.x) as usize;
                        let end = start + button.width as usize;
                        assert_eq!(&empty[start..end], &missing[start..end],
                                   "empty copy overlaps Recently deleted at {width}x{height}, y={y}");
                    }
                    ui.set_search_query("").unwrap();
                    let mut cleared_view = ui.view();
                    cleared_view.high_contrast = high_contrast;
                    assert_eq!(
                        image(&Frame::new(cleared_view), width, height),
                        empty,
                        "clearing the query must restore the same empty-library frame"
                    );
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn compact_home_status_text_stays_inside_card() {
    let mut desktop = Desktop::new();
    desktop.activate(Target::Guest);
    desktop.activate(Target::Submit);
    for (width, height, scale) in [(320, 240, Scale::Percent100), (640, 480, Scale::Percent200)] {
        let viewport = Viewport::new(width, height, scale, 1).unwrap();
        let card = desktop
            .controls(viewport)
            .into_iter()
            .flatten()
            .find(|(target, _, _)| *target == Target::Material)
            .unwrap()
            .1;
        let mut baseline_view = view(viewport, &[]);
        baseline_view.desktop = Some(&desktop);
        baseline_view.list_loaded = false;
        let baseline = image(&Frame::new(baseline_view), width, height);
        let factor = scale.factor();
        for status in [
            Status::Ready,
            Status::Failed(UiError::Storage(StorageError::Busy)),
            Status::Failed(UiError::NoFreeObject),
            Status::Failed(UiError::InvalidInput),
        ] {
            let mut state_view = baseline_view;
            state_view.list_loaded = true;
            state_view.status = status;
            let rendered = image(&Frame::new(state_view), width, height);
            assert!(rendered != baseline, "{status:?} must differ from unloaded");
            for (at, (before, after)) in baseline.iter().zip(&rendered).enumerate() {
                if before != after {
                    let x = at as u32 % width;
                    let y = at as u32 / width;
                    assert!(
                        x >= card.x * factor
                            && x < (card.x + card.width) * factor
                            && y >= card.y * factor
                            && y < (card.y + card.height) * factor,
                        "{status:?} changed a pixel outside the card at {x},{y}"
                    );
                }
            }
        }
    }
}

#[test]
fn compact_home_distinguishes_storage_from_other_failures() {
    let mut desktop = Desktop::new();
    desktop.activate(Target::Guest);
    desktop.activate(Target::Submit);
    let viewport = Viewport::new(320, 240, Scale::Percent100, 1).unwrap();
    let mut home_view = view(viewport, &[]);
    home_view.desktop = Some(&desktop);
    home_view.status = Status::Failed(UiError::Storage(StorageError::Busy));
    let storage = image(&Frame::new(home_view), 320, 240);
    home_view.status = Status::Failed(UiError::NoFreeObject);
    let no_space = image(&Frame::new(home_view), 320, 240);
    assert!(
        storage != no_space,
        "non-storage failure must not report a storage fault"
    );
}

#[test]
fn desktop_home_card_follows_the_real_library_state_and_stays_above_the_bar() {
    let mut desktop = Desktop::new();
    desktop.activate(Target::Guest);
    desktop.activate(Target::Submit);
    assert_eq!(desktop.page(), Page::Home);

    for (width, height, scale) in [
        (768, 536, Scale::Percent100),
        (1280, 720, Scale::Percent100),
        (800, 600, Scale::Percent200),
        (320, 240, Scale::Percent100),
        (320, 536, Scale::Percent100),
        (400, 600, Scale::Percent100),
        (639, 536, Scale::Percent100),
        (640, 536, Scale::Percent100),
    ] {
        let viewport = Viewport::new(width, height, scale, 1).unwrap();
        let logical_height = viewport.logical_height();
        let controls = desktop.controls(viewport);
        let card = controls
            .iter()
            .flatten()
            .find(|(target, _, _)| *target == Target::Material)
            .unwrap()
            .1;
        let start = controls
            .iter()
            .flatten()
            .find(|(target, _, _)| *target == Target::Start)
            .unwrap()
            .1;
        let start_label = controls
            .iter()
            .flatten()
            .find(|(target, _, _)| *target == Target::Start)
            .unwrap()
            .2;
        assert!(card.x + card.width <= viewport.logical_width());
        assert!(card.y + card.height <= logical_height - 68);
        assert_eq!(start.width, 44, "the overview mark is a round 44 px target");
        if viewport.logical_width() < 640 {
            assert_eq!(card.height, 96, "narrow home uses the compact card");
            assert_eq!(card.y, 64, "narrow home leaves room for navigation");
        } else if logical_height >= 420 {
            assert_eq!(card.height, 200, "roomy home keeps its full card");
        }
        let mut home_view = view(viewport, &[]);
        home_view.desktop = Some(&desktop);
        let frame = Frame::new(home_view);
        let inside = pixel(
            &frame,
            (card.x + card.width / 2) * scale.factor(),
            (card.y + 8) * scale.factor(),
        );
        let above = pixel(
            &frame,
            (card.x + card.width / 2) * scale.factor(),
            (card.y - 8) * scale.factor(),
        );
        // The card is dark glass over the wallpaper: dark where hit testing says.
        assert!(
            [16, 8, 0]
                .iter()
                .all(|shift| (inside >> shift) & 255 <= 0x60)
                && inside != above,
            "home paint follows the same compact layout as hit testing"
        );
        assert_eq!(start_label, "Menu");
    }

    let viewport = Viewport::new(768, 536, Scale::Percent100, 1).unwrap();
    let mut empty_view = view(viewport, &[]);
    empty_view.desktop = Some(&desktop);
    let empty = image(&Frame::new(empty_view), viewport.width(), viewport.height());

    let mut unloaded_view = view(viewport, &[]);
    unloaded_view.desktop = Some(&desktop);
    unloaded_view.list_loaded = false;
    let unloaded = image(
        &Frame::new(unloaded_view),
        viewport.width(),
        viewport.height(),
    );

    let mut document = ListEntry::EMPTY;
    document.object = 1;
    document.name[..8].copy_from_slice(b"Tuinplan");
    document.name_length = 8;
    let documents = [document];
    let mut populated_view = view(viewport, &documents);
    populated_view.desktop = Some(&desktop);
    let populated = image(
        &Frame::new(populated_view),
        viewport.width(),
        viewport.height(),
    );
    let card = desktop
        .controls(viewport)
        .into_iter()
        .flatten()
        .find(|(target, _, _)| *target == Target::Material)
        .unwrap()
        .1;
    let content_top = card.y + 140;
    let content_left = card.x + 24;
    let content_right = card.x + card.width - 24;
    assert!(
        (content_top..content_top + 20).any(|y| {
            (content_left..content_right).any(|x| {
                let at = (y * viewport.width() + x) as usize;
                empty[at] != unloaded[at]
            })
        }),
        "the home surface must distinguish an unloaded library from an empty one"
    );
    assert!(
        (content_top..content_top + 20).any(|y| {
            (content_left..content_right).any(|x| {
                let at = (y * viewport.width() + x) as usize;
                empty[at] != populated[at]
            })
        }),
        "the home surface must reflect whether the real library has documents"
    );
}

#[test]
fn files_key_and_search_are_clipped_at_both_scales() {
    for scale in [Scale::Percent100, Scale::Percent200] {
        let f = scale.factor();
        let viewport = Viewport::new(800 * f, 504 * f, scale, 1).unwrap();
        let mut state = view(viewport, &[]);
        state.focus = Focus::Search;
        let frame = Frame::new(state);
        let b = frame.layout().new;
        let sample = |x, y| pixel(&frame, (b.x + x) * f, (b.y + y) * f);
        assert!(sample(18, 4) > sample(18, b.height - 4));
        assert!(sample(18, 4) > sample(b.width - 18, 4));
        let r = frame.layout().search;
        let x = (r.x + design::FIELD_INSET) * f;
        for i in 0..24 * f {
            assert_eq!(pixel(&frame, x, (r.y + 4) * f + i), rgb(dark::HORIZON_INK));
        }
        for i in 0..2 * f {
            assert_eq!(
                pixel(&frame, x, (r.y + r.height) * f + i),
                rgb(dark::HORIZON_BG)
            );
        }
    }
}

#[test]
fn primary_button_has_a_visible_focus_gap() {
    for scale in [Scale::Percent100, Scale::Percent200] {
        let viewport = Viewport::new(800, 600, scale, 1).unwrap();
        let factor = scale.factor();
        for high_contrast in [true, false] {
            let theme = if high_contrast {
                nieuw_os_graphics::theme::HIGH_CONTRAST
            } else {
                nieuw_os_graphics::theme::ORBITAAL_DARK
            };
            let mut state = view(viewport, &[]);
            state.high_contrast = high_contrast;
            let frame = Frame::new(state);
            let button = frame.layout().new;
            let x = (button.x + button.width / 2) * factor;
            // Sample every physical scan line, including both halves at 200%.
            for distance in 1..=4 * factor {
                let y = button.y * factor - distance;
                assert_eq!(
                    pixel(&frame, x, y)
                        == if !high_contrast && factor == 1 {
                            rgb(dark::HORIZON_ACCENT)
                        } else {
                            theme.accent
                        },
                    distance > 2 * factor,
                    "distance={distance}, {scale:?}, high_contrast={high_contrast}"
                );
            }
        }
    }
}

#[test]
fn primary_buttons_preserve_accent_and_focus_when_hovered_at_both_scales() {
    for scale in [Scale::Percent100, Scale::Percent200] {
        let viewport = Viewport::new(800, 600, scale, 1).unwrap();
        let factor = scale.factor();
        for (screen, focus) in [
            (Screen::Material, Focus::New),
            (Screen::Editor, Focus::Save),
            (Screen::ConfirmClose, Focus::SaveAndBack),
        ] {
            let mut state = view(viewport, &[]);
            state.screen = screen;
            state.focus = focus;
            state.contents = Some("draft");
            state.can_save = true;
            let idle = Frame::new(state);
            let layout = idle.layout();
            let button = match screen {
                Screen::Material => layout.new,
                Screen::Editor => layout.save,
                Screen::ConfirmClose => layout.modal_save,
                _ => unreachable!("this test enumerates only primary screens"),
            };
            state.cursor = Some(((button.x + 8) * factor, (button.y + 8) * factor));
            let hovered = Frame::new(state);
            let x = (button.x + button.width / 2) * factor;
            let fill_y = (button.y + button.height - 8) * factor;
            let horizon = screen == Screen::Material && factor == 1;
            let (fill, edge, text, focus) = if horizon {
                // Sample the lower quarter of the 177-degree key face.
                (
                    blend(dark::HORIZON_KEY_BASE, dark::HORIZON_KEY_LIGHT, 182),
                    blend(
                        dark::HORIZON_REFLEX,
                        blend(dark::HORIZON_KEY_BASE, dark::HORIZON_KEY_LIGHT, 27),
                        43,
                    ),
                    rgb(dark::HORIZON_INK),
                    rgb(dark::HORIZON_ACCENT),
                )
            } else {
                (
                    ORBITAAL_DARK.accent,
                    ORBITAAL_DARK.accent,
                    ORBITAAL_DARK.text,
                    ORBITAAL_DARK.accent,
                )
            };
            assert_eq!(pixel(&idle, x, fill_y), fill);
            assert_eq!(
                pixel(&hovered, x, fill_y),
                fill,
                "{screen:?} loses primary fill at {scale:?}"
            );
            assert_eq!(pixel(&idle, x, button.y * factor), edge);
            assert_eq!(pixel(&hovered, x, button.y * factor), text);
            let focus_y = (button.y - design::FOCUS_OFFSET) * factor;
            assert_eq!(pixel(&idle, x, focus_y), focus);
            assert_eq!(pixel(&hovered, x, focus_y), focus);
            let label_y = (button.y + 14) * factor;
            let mut foreground_pixels = 0;
            for y in label_y..label_y + 16 * factor {
                for x in (button.x + 24) * factor..(button.x + button.width - 24) * factor {
                    let original = pixel(&idle, x, y);
                    if if horizon {
                        original > rgb(dark::HORIZON_KEY_LIGHT)
                    } else {
                        original != ORBITAAL_DARK.accent
                    } {
                        assert_eq!(pixel(&hovered, x, y), original);
                        foreground_pixels += 1;
                    }
                }
            }
            assert!(
                foreground_pixels > 0,
                "primary label must actually be rendered: {screen:?} at {scale:?}"
            );
        }
    }
}

#[test]
fn disabled_primary_and_secondary_hover_keep_their_distinct_styles() {
    for scale in [Scale::Percent100, Scale::Percent200] {
        let viewport = Viewport::new(800, 600, scale, 1).unwrap();
        let factor = scale.factor();
        let mut state = view(viewport, &[]);
        state.editable = false;
        let layout = Frame::new(state).layout();
        for (button, expected) in [
            (
                layout.new,
                if factor == 1 {
                    blend(dark::HORIZON_HAIR, dark::HORIZON_BG, 50)
                } else {
                    ORBITAAL_DARK.border
                },
            ),
            (
                layout.refresh,
                if factor == 1 {
                    rgb(dark::HORIZON_LIT)
                } else {
                    ORBITAAL_DARK.accent_soft
                },
            ),
        ] {
            state.cursor = Some(((button.x + 8) * factor, (button.y + 8) * factor));
            let frame = Frame::new(state);
            // Stay in the fill, clear of the centered Refresh glyph.
            let (x, y) = if button == layout.refresh && factor == 1 {
                (button.x + 4, button.y + button.height / 2)
            } else {
                (button.x + button.width / 2, button.y + button.height - 8)
            };
            assert_eq!(pixel(&frame, x * factor, y * factor), expected);
        }
    }
}

#[test]
fn taskbar_pinned_app_opens_materiaal_even_after_a_search_miss() {
    use nieuw_os_materiaal::desktop::Action;
    for (width, height, scale) in [
        (320, 240, Scale::Percent100),
        (640, 536, Scale::Percent100),
        (768, 536, Scale::Percent100),
        (1280, 720, Scale::Percent100),
        (800, 600, Scale::Percent200),
    ] {
        let viewport = Viewport::new(width, height, scale, 1).unwrap();
        let mut desktop = Desktop::new();
        desktop.activate(Target::Guest);
        desktop.activate(Target::Submit);
        assert_eq!(desktop.page(), Page::Home);
        let bar: Vec<_> = desktop
            .controls(viewport)
            .into_iter()
            .flatten()
            .filter(|(t, _, _)| {
                matches!(
                    t,
                    Target::Start | Target::Search | Target::Pinned | Target::SignOut
                )
            })
            .map(|(_, r, _)| r)
            .collect();
        assert_eq!(bar.len(), 4);
        for pair in bar.windows(2) {
            assert!(pair[0].x + pair[0].width <= pair[1].x, "{width}x{height}");
        }
        desktop.activate(Target::Search);
        assert!(desktop.set_query("zzz"));
        assert!(!desktop.matches_material());
        assert_eq!(desktop.activate(Target::Pinned), Action::OpenMaterial);
        assert_eq!(desktop.page(), Page::Material);
    }
}

#[test]
fn orbit_dock_is_bounded_on_tiny_viewports() {
    for width in [0_u32, 1, 44, 100, 227, 228, 419, 420, 768] {
        let bar = nieuw_os_materiaal::desktop::dock(width, 240);
        assert!(bar.width <= width, "{width}");
        assert!(bar.x <= width, "{width}");
        assert!(bar.x + bar.width <= width, "{width}");
    }
}

/// Wide Editor (700 logical px and up), compact heights included: the box
/// holds one full text line, keeps the non-compact gap above the status
/// row, and the title clears both the Rename row and the editor.
#[test]
fn wide_editor_keeps_one_line_inside_the_box_at_every_height() {
    let overlaps = |a: nieuw_os_materiaal::Rect, b: nieuw_os_materiaal::Rect| {
        a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
    };
    // Gap the regular (non-compact) layout keeps between editor and status.
    let reference = Layout::for_screen(
        Viewport::new(960, 540, Scale::Percent100, 1).unwrap(),
        Screen::Editor,
    );
    let gap = reference.status.y - (reference.editor.y + reference.editor.height);
    assert_eq!(gap, 16);
    let mut checked = 0;
    let mut intermediate = 0;
    for w in (700..784).chain([784, 800, 880, 960, 1024, 1280]) {
        for h in 240..=720 {
            for scale in [Scale::Percent100, Scale::Percent200] {
                let k = scale.factor();
                let Ok(viewport) = Viewport::new(w * k, h * k, scale, 1) else {
                    continue;
                };
                let l = Layout::for_screen(viewport, Screen::Editor);
                let name = format!("{w}x{h} {scale:?}");
                let (editor, bottom) = (l.editor, l.editor.y + l.editor.height);
                assert!(
                    editor.height >= 32 + design::LINE_HEIGHT,
                    "{name}: {editor:?}"
                );
                assert!(l.rows() >= 1, "{name}");
                assert!(l.text_top() + design::LINE_HEIGHT <= bottom, "{name}");
                assert!(
                    bottom + gap <= l.status.y,
                    "{name}: {editor:?} {:?}",
                    l.status
                );
                let title = l.editor_title();
                assert!(title.width > 0 && title.height > 0, "{name}: {title:?}");
                for button in [l.rename, l.organize, l.history] {
                    // The Rename/Organize/History row, at full width.
                    let row = nieuw_os_materiaal::Rect {
                        x: 0,
                        width: w,
                        ..button
                    };
                    assert!(
                        !overlaps(title, row),
                        "{name}: title {title:?} on row {row:?}"
                    );
                    assert!(editor.y >= button.y + button.height, "{name}");
                }
                assert!(
                    !overlaps(title, editor),
                    "{name}: title {title:?} in {editor:?}"
                );
                if h < 360 {
                    assert!(title.x >= l.tool.x + l.tool.width + 12, "{name}");
                    assert!(title.x + title.width + 12 <= l.save.x, "{name}");
                }
                if w < 784 {
                    intermediate += 1;
                }
                checked += 1;
            }
        }
    }
    // Physical height is capped at 1080, hence 540 logical pixels at 2x.
    assert_eq!(intermediate, 84 * (481 + 301));
    assert!(
        checked - intermediate >= 66,
        "only {checked} viewports were valid"
    );
}

/// Independent of the renderer's own counter: the break rules of
/// `Paint::wrapped` for body text.
fn wrapped_lines(label: &str, width: u32, scale: nieuw_os_graphics::scale::Scale) -> u32 {
    let font = Font::new(Size::Body, Weight::Regular, scale.display() == 2);
    let measure = |s: &str| font.measure(s).div_ceil(scale.display());
    let (mut rest, mut lines) = (label, 0);
    while !rest.is_empty() {
        let mut take = rest.len();
        let mut space = None;
        for (index, ch) in rest.char_indices() {
            if ch.is_whitespace() {
                space = Some(index);
            }
            if measure(&rest[..index + ch.len_utf8()]) > width {
                take = space.filter(|i| *i > 0).unwrap_or(index.max(ch.len_utf8()));
                break;
            }
        }
        rest = rest[take..].trim_start_matches(char::is_whitespace);
        lines += 1;
    }
    lines
}

fn failures() -> impl Iterator<Item = Status> {
    use volume_core::Status as V;
    [
        StorageError::Uncertain,
        StorageError::Conflict,
        StorageError::Closed,
        StorageError::Busy,
        StorageError::ReadOnly,
        StorageError::ContentTooLarge,
        StorageError::ProjectsUnavailable,
        StorageError::ProjectsReadOnly,
        StorageError::ProjectsFull,
        StorageError::ProjectDamaged,
        StorageError::ProjectNewer,
        StorageError::AskLater,
        StorageError::NameTooLong,
        StorageError::Service(V::Full),
        StorageError::Service(V::Quota),
        StorageError::Service(V::Io),
        StorageError::Service(V::Access),
        StorageError::Service(V::Foreign),
        StorageError::Service(V::Newer),
        StorageError::Service(V::NoDevice),
        StorageError::Service(V::Corrupt),
        StorageError::Service(V::RemountRefused),
    ]
    .map(|error| Status::Failed(UiError::Storage(error)))
    .into_iter()
    .chain(
        [
            UiError::NoFreeObject,
            UiError::InvalidUtf8,
            UiError::InvalidInput,
        ]
        .map(Status::Failed),
    )
}

/// Compact (< 360 logical px high) viewports, where `Layout::status` holds one line.
const COMPACT: [(u32, u32, Scale); 4] = [
    (320, 240, Scale::Percent100),
    (640, 480, Scale::Percent200),
    (800, 600, Scale::Percent200),
    (1120, 660, Scale::Percent200),
];

/// UX-SR11: the failure status fits, stays on screen and changes no pixel
/// outside its divider and text band compared with a one-line failure.
fn assert_status_fits(state: View<'_>, x: u32, floor: u32) {
    let viewport = state.viewport;
    let factor = viewport.scale().display();
    let (width, height) = (viewport.width(), viewport.height());
    let base = Layout::for_screen(viewport, state.screen).status;
    let mut one_line = state;
    one_line.status = Status::Failed(UiError::Storage(StorageError::Busy));
    let baseline = image(&Frame::new(one_line), width, height);
    for status in failures() {
        let mut view = state;
        view.status = status;
        let frame = Frame::new(view);
        let area = frame.status_area();
        let label = frame.status_text();
        // Compact copy only where the rect cannot grow (ADR-U-OWNER-20261127).
        assert!(
            label == status_label(status) || area == base,
            "{status:?}: compact copy although the status could grow"
        );
        let lines = wrapped_lines(
            label,
            viewport.logical_width() - x - design::PAD,
            viewport.scale(),
        );
        let at = format!("{width}x{height} {:?} {status:?}", state.screen);
        assert!(
            lines * design::LINE_HEIGHT <= area.height,
            "{at}: {lines} lines clipped"
        );
        assert_eq!(
            area.y + area.height,
            base.y + base.height,
            "{at}: not bottom-anchored"
        );
        assert!(area.y + area.height <= viewport.logical_height(), "{at}");
        assert!(
            area.y >= floor + 16,
            "{at}: status meets the content above it"
        );
        let mut nodes = [SemanticNode::EMPTY; 64];
        let count = frame.semantics(&mut nodes).unwrap();
        let node = nodes[..count]
            .iter()
            .find(|n| n.id == SemanticId::Status)
            .unwrap();
        assert_eq!(node.bounds, area.physical(viewport.scale()), "{at}");
        assert_eq!(
            node.label, label,
            "{at}: announced text differs from painted"
        );
        let rendered = image(&frame, width, height);
        let top = area.y.min(base.y).saturating_sub(8) * factor;
        for (index, (before, after)) in baseline.iter().zip(&rendered).enumerate() {
            if before != after {
                let y = index as u32 / width;
                assert!(
                    y >= top,
                    "{at}: pixel changed above the status band at y {y}"
                );
            }
        }
    }
}

#[test]
fn sr11_editor_failure_status_fits_in_compact_layouts() {
    for (width, height, scale) in COMPACT {
        let viewport = Viewport::new(width, height, scale, 1).unwrap();
        let mut state = view(viewport, &[]);
        state.screen = Screen::Editor;
        state.focus = Focus::Document;
        state.contents = Some("Tekst");
        let editor = Layout::for_screen(viewport, Screen::Editor).editor;
        assert_status_fits(state, design::PAD, editor.y + editor.height);
    }
}

#[test]
fn files_distinguishes_the_final_suffix_before_and_after_opening() {
    for (width, height, scale) in COMPACT {
        let viewport = Viewport::new(width, height, scale, 1).unwrap();
        for screen in [Screen::Material, Screen::Editor] {
            let render = |name: &str| {
                let mut entry = ListEntry::EMPTY;
                entry.name[..name.len()].copy_from_slice(name.as_bytes());
                entry.name_length = name.len();
                let entries = [entry];
                let mut state = view(viewport, &entries);
                state.screen = screen;
                state.title = name.as_bytes();
                if screen == Screen::Editor {
                    state.contents = Some("");
                }
                let frame = Frame::new(state);
                if screen == Screen::Material {
                    let mut nodes = [SemanticNode::EMPTY; 32];
                    let count = frame.semantics(&mut nodes).unwrap();
                    assert!(nodes[..count]
                        .iter()
                        .any(|node| node.id == SemanticId::Object(0) && node.label == name));
                }
                image(&frame, width, height)
            };
            // The dot in a title is punctuation, not a file type.
            for space in [' ', '\u{a0}'] {
                let one = render(&format!("Notes Dr.{space}WWWWWWWWWWWWWWWWWWWW"));
                let two = render(&format!("Plans Dr.{space}WWWWWWWWWWWWWWWWWWWW"));
                assert!(
                    one != two,
                    "{screen:?} hides the beginning of a title at {width}"
                );
            }
            for stem in ["WWWWWWWWWWWWWWWWWWWWé.pdf.ex", "a.pdf.WWWWWWWWWWWWWWWWWWWé"] {
                let first = render(&format!("{stem}e"));
                let second = render(&format!("{stem}t"));
                assert!(
                    first != second,
                    "{screen:?} hides the final character at {width}"
                );
            }
        }
    }
}

#[test]
fn sr11_library_failure_status_fits_below_the_rows() {
    let mut objects = [ListEntry::EMPTY; 8];
    for (index, object) in objects.iter_mut().enumerate() {
        object.object = index as u64;
        object.name[0] = b'A' + index as u8;
        object.name_length = 1;
    }
    let mut long = objects;
    for object in &mut long {
        object.name = [b'W'; 32];
        object.name_length = 32;
    }
    // Logical 240 high (320x240, 640x480 @ 200 %) is excluded: its single list
    // row leaves no room for a second status line (ignored SR11 test).
    let viewports = COMPACT[2..]
        .iter()
        .chain(&[(320, 300, Scale::Percent100), (320, 350, Scale::Percent100)]);
    for (width, height, scale) in viewports {
        let viewport = Viewport::new(*width, *height, *scale, 1).unwrap();
        let layout = Layout::for_screen(viewport, Screen::Material);
        let rows = layout.list_rows();
        let last = layout.object(rows - 1);
        let row_floor = last.y + last.height + 1;
        assert_status_fits(view(viewport, &objects), layout.status.x, row_floor);
        // A long name may be elided but must never paint in the footer.
        let pixels = image(&Frame::new(view(viewport, &objects)), *width, *height);
        let titled = image(&Frame::new(view(viewport, &long)), *width, *height);
        let footer = ((last.y + last.height) * scale.factor() * width) as usize;
        assert_eq!(
            pixels[footer..],
            titled[footer..],
            "name overflow at {width}x{height}"
        );
        for status in failures() {
            let mut state = view(viewport, &long);
            state.status = status;
            let area = Frame::new(state).status_area();
            assert!(
                area == layout.status || area.y >= row_floor + 16,
                "{width}x{height} {status:?}: status meets the last row"
            );
        }
    }
}

#[test]
fn sr11_status_keeps_its_rect_where_no_space_is_free() {
    let objects = [ListEntry::EMPTY; 1];
    for (width, height, scale) in &COMPACT[..2] {
        let viewport = Viewport::new(*width, *height, *scale, 1).unwrap();
        let mut state = view(viewport, &objects);
        state.status = Status::Failed(UiError::Storage(StorageError::Conflict));
        assert_eq!(
            Frame::new(state).status_area(),
            Layout::for_screen(viewport, Screen::Material).status
        );
    }
}

fn every_status() -> impl Iterator<Item = Status> {
    [
        Status::Ready,
        Status::ReadOnly,
        Status::ChangeLost,
        Status::Opened,
        Status::Dirty,
        Status::Saving {
            completed: 1,
            total: 2,
        },
        Status::Saved { revision: 2 },
        Status::Cancelled,
        Status::Renamed,
        Status::Organized { revision: 2 },
        Status::Restored { revision: 2 },
        Status::RestoreRefreshFailed { revision: 2 },
        Status::NeedsSave,
        Status::PreviewUnavailable,
        Status::NoVersions,
        Status::SearchNamesOnly,
        Status::DamagedNotSearched,
        Status::Asking,
        Status::CollectionSavedAssignmentFailed,
        Status::CopySavedAssignmentFailed,
        Status::InputLost,
        Status::ClipboardCopied,
        Status::ClipboardEmpty,
        Status::ClipboardSelection,
        Status::ClipboardTooLong,
        Status::ClipboardUnavailable,
        Status::Deleted,
        Status::Undeleted,
        Status::Purged,
        Status::OpenedInSheets,
        Status::SheetsSaving,
        Status::SheetsClosed,
    ]
    .into_iter()
    .chain(failures())
}

/// Logical 320 (100 % and 200 %) is the narrowest status; 700 and 720 cover
/// the widths just below and at the sidebar break.
fn compact_viewports() -> impl Iterator<Item = Viewport> {
    (240..360).flat_map(|h| {
        [
            (320, h, Scale::Percent100),
            (640, 2 * h, Scale::Percent200),
            (700, h, Scale::Percent100),
            (720, h, Scale::Percent100),
        ]
        .map(|(w, h, s)| Viewport::new(w, h, s, 1).unwrap())
    })
}

/// UX-SR11 (ADR-U-OWNER-20261127): on every screen and compact height, every
/// status is fully painted inside the viewport, and the screen reader gets the
/// painted text. The full label is kept wherever it fits.
#[test]
fn sr11_every_status_fits_on_every_compact_screen() {
    let objects = [ListEntry::EMPTY; 1];
    for viewport in compact_viewports() {
        for screen in [
            Screen::Material,
            Screen::Editor,
            Screen::Rename,
            Screen::Organize,
            Screen::History,
            Screen::Filter,
            Screen::Deleted,
            Screen::ConfirmPurge,
        ] {
            for status in every_status() {
                let mut state = view(viewport, &objects);
                state.screen = screen;
                state.status = status;
                if screen != Screen::Material {
                    state.focus = Focus::Document;
                    state.contents = Some("Tekst");
                }
                let frame = Frame::new(state);
                let (text, area) = (frame.status_text(), frame.status_area());
                let x = if screen == Screen::Material {
                    frame.layout().status.x
                } else {
                    design::PAD
                };
                let width = viewport.logical_width() - x - design::PAD;
                let lines = wrapped_lines(text, width, viewport.scale());
                let at = format!(
                    "{}x{} {:?} {screen:?} {status:?}",
                    viewport.width(),
                    viewport.height(),
                    viewport.scale()
                );
                assert!(area.y + area.height <= viewport.logical_height(), "{at}");
                if matches!(screen, Screen::Material | Screen::Editor) {
                    assert!(lines * design::LINE_HEIGHT <= area.height, "{at}: clipped");
                    assert!(
                        text == status_label(status) || area == frame.layout().status,
                        "{at}: compact copy although the status could grow"
                    );
                } else {
                    // Workspace panels paint one elided Small line at width - 48.
                    let small = Font::new(
                        Size::Small,
                        Weight::Regular,
                        viewport.scale().display() == 2,
                    );
                    assert_eq!(
                        (area.x, area.y, area.width, area.height),
                        (
                            24,
                            viewport.logical_height() - 40,
                            viewport.logical_width() - 48,
                            small.height().div_ceil(viewport.scale().display())
                        ),
                        "{at}"
                    );
                    let fits = |label: &str| {
                        small.measure(label).div_ceil(viewport.scale().display())
                            <= viewport.logical_width() - 48
                    };
                    assert!(fits(text), "{at}: elided");
                    assert!(
                        text == status_label(status) || !fits(status_label(status)),
                        "{at}: compact copy although the full label fits"
                    );
                }
                {
                    let mut nodes = [SemanticNode::EMPTY; 64];
                    let count = frame.semantics(&mut nodes).unwrap();
                    let node = nodes[..count]
                        .iter()
                        .find(|n| n.id == SemanticId::Status)
                        .unwrap();
                    assert_eq!(node.label, text, "{at}");
                    assert_eq!(node.bounds, area.physical(viewport.scale()), "{at}");
                }
            }
        }
    }
}

/// UX-SR07 holds for the compact copy too, and every compact label fits one
/// line of the narrowest status width.
#[test]
fn sr07_compact_copy_stays_distinct_and_fits_one_line() {
    use volume_core::Status as V;
    let compact = |error| compact_status_label(Status::Failed(UiError::Storage(error)));
    let distinct = [
        compact(StorageError::Service(V::Full)),
        compact(StorageError::Service(V::Quota)),
        compact(StorageError::Service(V::Io)),
        compact(StorageError::Service(V::Access)),
        compact(StorageError::Service(V::Foreign)),
        compact(StorageError::Service(V::Newer)),
        compact(StorageError::Service(V::NoDevice)),
        compact(StorageError::Service(V::Corrupt)),
        compact(StorageError::Service(V::RemountRefused)),
        compact(StorageError::Uncertain),
        compact(StorageError::Conflict),
    ];
    for (index, label) in distinct.iter().enumerate() {
        assert!(!distinct[..index].contains(label), "{label:?} repeats");
    }
    for status in every_status() {
        for scale in [Scale::Percent100, Scale::Percent200] {
            let label = compact_status_label(status);
            assert_eq!(
                wrapped_lines(label, 272, scale.into()),
                1,
                "{status:?}: {label:?}"
            );
        }
    }
}

/// #1766: a disk that a newer version wrote is not called damaged, nor a general failure.
#[test]
fn a_disk_of_a_newer_version_is_named() {
    let status = Status::Failed(UiError::Storage(StorageError::Service(
        volume_core::Status::Newer,
    )));
    assert_eq!(status_label(status), UI.fs_volume_newer());
    assert_eq!(compact_status_label(status), UI.fs_volume_newer_compact());
}

/// The save-progress bar is drawn inside the viewport and clear of the status
/// text: only its 4 px band differs between two progress values.
#[test]
fn sr11_save_progress_bar_stays_inside_the_viewport() {
    let objects = [ListEntry::EMPTY; 1];
    for (width, height, scale) in COMPACT.iter().chain(&[(800, 600, Scale::Percent100)]) {
        let viewport = Viewport::new(*width, *height, *scale, 1).unwrap();
        for screen in [Screen::Material, Screen::Editor] {
            let mut state = view(viewport, &objects);
            state.screen = screen;
            if screen == Screen::Editor {
                state.focus = Focus::Document;
                state.contents = Some("Tekst");
            }
            let saving = |completed| {
                let mut state = state;
                state.status = Status::Saving {
                    completed,
                    total: 2,
                };
                state
            };
            let (empty, half) = (Frame::new(saving(0)), Frame::new(saving(1)));
            let (empty_image, half_image) = (
                image(&empty, *width, *height),
                image(&half, *width, *height),
            );
            let base = half.layout().status;
            let area = half.status_area();
            let bar = if base.height >= design::LINE_HEIGHT + 4 {
                base.y + design::LINE_HEIGHT
            } else {
                area.y - 8
            };
            let at = format!("{width}x{height} {screen:?}");
            assert!(bar + 4 <= viewport.logical_height(), "{at}: bar off screen");
            let text_lines = wrapped_lines(half.status_text(), area.width, (*scale).into());
            let text = area.y..area.y + text_lines * design::LINE_HEIGHT;
            assert!(!text.contains(&bar) && !text.contains(&(bar + 3)), "{at}");
            let factor = scale.factor();
            let rows: Vec<u32> = empty_image
                .iter()
                .zip(&half_image)
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(index, _)| index as u32 / width)
                .collect();
            assert!(!rows.is_empty(), "{at}: progress bar not drawn");
            assert!(
                rows.iter()
                    .all(|y| (bar * factor..(bar + 4) * factor).contains(y)),
                "{at}: progress changed pixels outside its band"
            );
        }
    }
}

/// The painter draws `Frame::status_text`, not the full label: where the
/// compact copy is chosen, ink in the status line ends where that copy ends.
#[test]
fn sr11_painter_draws_the_compact_status_text() {
    let objects = [ListEntry::EMPTY; 1];
    for (width, height, scale) in &COMPACT[..2] {
        let viewport = Viewport::new(*width, *height, *scale, 1).unwrap();
        let mut state = view(viewport, &objects);
        state.status = Status::Failed(UiError::Storage(StorageError::Service(
            volume_core::Status::Access,
        )));
        let frame = Frame::new(state);
        let text = frame.status_text();
        assert_ne!(text, status_label(state.status), "{width}x{height}");
        let (area, factor) = (frame.status_area(), scale.factor());
        let font = Font::new(Size::Body, Weight::Regular, *scale == Scale::Percent200);
        let end = area.x + font.measure(text).div_ceil(factor);
        let pixels = image(&frame, *width, *height);
        let right = (area.x + area.width) * factor - 1;
        let inked = (area.y * factor..(area.y + design::LINE_HEIGHT) * factor)
            .flat_map(|y| {
                let row = &pixels[(y * width) as usize..((y + 1) * width) as usize];
                let background = row[right as usize];
                (area.x * factor..=right).filter(move |x| row[*x as usize] != background)
            })
            .max()
            .unwrap();
        assert!(
            (end.saturating_sub(16) * factor..(end + 4) * factor).contains(&inked),
            "{width}x{height}: ink ends at {inked}, compact text at {}",
            end * factor
        );
    }
}
#[allow(dead_code)]
mod common;

#[test]
fn files_navigation_and_details_share_the_scaled_list_bounds() {
    for scale in [Scale::Percent100, Scale::Percent200] {
        let factor = scale.factor();
        for width in [721, 768, 880, 960] {
            let viewport = Viewport::new(width * factor, 510 * factor, scale, 1).unwrap();
            let l = Layout::new(viewport);
            let row = l.object(0);
            let inset = width * 3 / 100;
            let col = (width - 3 * inset) * 6 / 11;
            assert_eq!(
                (row.x, row.y, row.width, row.height),
                (inset + 4, 106, col - 8, 63)
            );
            assert_eq!(l.object(1).y, row.y + 66);
            assert_eq!(l.list_previous.y, 12);
            assert_eq!(l.search.y, l.new.y);
            assert!(l.search.x >= l.refresh.x + l.refresh.width);
            assert!(l.search.x + l.search.width <= l.filter.x);
            assert_eq!((l.new.x, l.new.y), (inset + col - 203, 58));
            assert!(l.new.x + l.new.width < l.refresh.x);
            assert_eq!(l.refresh.x + l.refresh.width, inset + col);
            assert!(l.object(l.list_rows() - 1).y + row.height <= l.list_bottom);
            let mut item = ListEntry::EMPTY;
            item.name[..8].copy_from_slice(b"memo.txt");
            item.name_length = 8;
            item.object = 17;
            item.revision = 1;
            let first = [item];
            item.revision = 2;
            let second = [item];
            let render = |entries: &[ListEntry]| {
                let mut v = view(viewport, entries);
                v.focus = Focus::Object(0);
                image(&Frame::new(v), width * factor, 510 * factor)
            };
            let (before, after) = (render(&first), render(&second));
            let mut changed = false;
            for (i, (a, b)) in before.iter().zip(after).enumerate() {
                if *a != b {
                    let x = i as u32 % (width * factor) / factor;
                    assert!(x > 2 * inset + col, "revision outside details");
                    changed = true;
                }
            }
            assert!(changed);
        }
    }
}

#[test]
fn the_details_show_the_size_whole_in_every_window_that_has_them() {
    use nieuw_os_graphics::probe;
    for (length, size) in [
        (0, format!("0 {}", UI.fs_bytes())),
        (1, format!("1 {}", UI.fs_byte())),
        (999, format!("999 {}", UI.fs_bytes())),
        (1000, "1 KB".into()),
        (1499, "1 KB".into()),
        (1500, "2 KB".into()),
        (65_536, "66 KB".into()),
    ] {
        let mut entry = ListEntry::EMPTY;
        entry.object = 3;
        entry.revision = 9999;
        entry.length = length;
        entry.name[..4].copy_from_slice(b"Reis");
        entry.name_length = 4;
        let objects = [entry];
        let expected = format!("{} 9999  ·  {size}", UI.editor_revision());
        for (width, height, scale) in [
            (721, 360, Scale::Percent100),
            (880, 510, Scale::Percent100),
            (1442, 720, Scale::Percent200),
        ] {
            let viewport = Viewport::new(width, height, scale, 1).unwrap();
            let mut state = view(viewport, &objects);
            state.list_loaded = true;
            let frame = Frame::new(state);
            let mut tile = [0; TILE_PIXELS];
            let texts = probe::record(|| {
                for rect in frame.tiles() {
                    frame.render_tile(rect.x, rect.y, &mut tile).unwrap();
                }
            });
            assert!(
                texts
                    .iter()
                    .any(|t| t.text.ends_with(&expected) && t.lost == 0),
                "{expected} at {width}x{height}"
            );
        }
    }
}

#[test]
fn editor_counts_scalars_and_logical_lines_without_replacing_the_status() {
    use nieuw_os_graphics::{Canvas, Rect};
    for scale in [Scale::Percent100, Scale::Percent200] {
        let factor = scale.factor();
        let (w, h) = (640 * factor, 400 * factor);
        let viewport = Viewport::new(w, h, scale, 1).unwrap();
        let mut state = view(viewport, &[]);
        state.screen = Screen::Editor;
        state.focus = Focus::Document;
        state.status = Status::Dirty;
        state.draw_pointer = false;
        for contents in ["ab\né☕x", "ab\ré☕x", "a\r\né☕x"] {
            state.contents = Some(contents);
            state.caret = "ab\né".len();
            let labels = if cfg!(feature = "locale-nl") {
                [
                    "Regel 2 · Kolom 2 · Tekens 6",
                    "Regel 2 · Kolom 2 · Geselecteerd 1 · Tekens 6",
                    "Regel 2 · Kolom 2 · Geselecteerd 2 · Tekens 6",
                ]
            } else {
                [
                    "Line 2 · Column 2 · Characters 6",
                    "Line 2 · Column 2 · Selected 1 · Characters 6",
                    "Line 2 · Column 2 · Selected 2 · Characters 6",
                ]
            };
            for (anchor, expected) in [state.caret, 3, state.contents.unwrap().len()]
                .into_iter()
                .zip(labels)
            {
                state.anchor = anchor;
                let frame = Frame::for_files(state);
                assert_eq!(frame.status_text(), status_label(Status::Dirty));
                let pixels = image(&frame, w, h);
                let strip = &pixels[((h - 19 * factor) * w) as usize..];
                let mut reference = vec![strip[0]; strip.len()];
                let mut canvas =
                    Canvas::new(Rect::new(0, 0, w, 19 * factor), &mut reference).unwrap();
                canvas.text(
                    (24 * factor) as i32,
                    0,
                    expected,
                    Font::new(Size::Small, Weight::Regular, factor == 2),
                    ORBITAAL_DARK.muted,
                );
                assert!(strip == reference, "{contents:?} {expected} {factor}x");
            }
        }
    }
}

#[test]
fn editor_position_yields_to_messages_and_save_progress() {
    for scale in [Scale::Percent100, Scale::Percent200] {
        let factor = scale.factor();
        for height in [240, 400] {
            let (w, h) = (320 * factor, height * factor);
            let viewport = Viewport::new(w, h, scale, 1).unwrap();
            let mut state = view(viewport, &[]);
            state.screen = Screen::Editor;
            state.focus = Focus::Document;
            state.contents = Some("ab\né☕x");
            state.caret = "ab\né".len();
            state.anchor = 0;
            state.draw_pointer = false;
            let width = 320 - 2 * design::PAD;
            // A long text can have a short form of one line for this screen.
            let multiline = every_status()
                .find(|status| {
                    state.status = *status;
                    wrapped_lines(Frame::new(state).status_text(), width, scale.into()) > 1
                })
                .unwrap();
            for status in [
                multiline,
                Status::Saving {
                    completed: 1,
                    total: 2,
                },
                Status::Dirty,
            ] {
                state.status = status;
                for contrast in [false, true] {
                    state.high_contrast = contrast;
                    let original = Frame::new(state);
                    let files = Frame::for_files(state);
                    assert_eq!(files.status_area(), original.status_area());
                    assert_eq!(files.status_text(), original.status_text());
                    let before = image(&original, w, h);
                    let after = image(&files, w, h);
                    if height == 400 && status == Status::Dirty {
                        let top = ((h - 19 * factor) * w) as usize;
                        assert!(before[..top] == after[..top]);
                        assert!(before[top..] != after[top..]);
                    } else {
                        assert!(
                            before == after,
                            "{status:?} {w}x{h} high contrast {contrast}"
                        );
                    }
                }
            }
        }
    }
}
