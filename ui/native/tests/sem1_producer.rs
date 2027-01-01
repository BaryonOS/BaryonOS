//! U04 S2: the Materiaal tree as SEM1 snapshots for every screen state at six
//! viewports. Host evidence only: no SEM1 channel, compositor, screen reader
//! or native run, and no U04 acceptance.
use nieuw_os_document_session::volume::ListEntry;
use nieuw_os_materiaal::{
    controller::{DocumentMenu, DocumentTool, Focus, Screen, Status, View},
    desktop::{Desktop, Target},
    render::{Frame, Role, SemanticId, SemanticNode, MAX_SEMANTIC_NODES},
    sem1, Scale, Viewport,
};
use ui_core::semantics::{
    self as sem, decode, Actions, Assembler, Live, States, CHUNK, MAX_SNAPSHOT_BYTES, MAX_VALUE,
};

fn view<'a>(viewport: Viewport, objects: &'a [ListEntry]) -> View<'a> {
    static WORKSPACE: nieuw_os_materiaal::workspace::Workspace =
        nieuw_os_materiaal::workspace::Workspace::new();
    View {
        draw_pointer: true,
        high_contrast: false,
        choosing: false,
        desktop: None,
        viewport,
        generation: 1,
        dirty: true,
        screen: Screen::Material,
        tool: DocumentTool::Write,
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
        title: b"Mijn document",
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

fn viewports() -> impl Iterator<Item = Viewport> {
    [
        (320, 240, Scale::Percent100),
        (640, 480, Scale::Percent200),
        (880, 510, Scale::Percent100),
        (1120, 660, Scale::Percent200),
        (960, 540, Scale::Percent100),
        (1920, 1080, Scale::Percent200),
    ]
    .map(|(w, h, s)| Viewport::new(w, h, s, 1).unwrap())
    .into_iter()
}

/// The long document: more than `MAX_VALUE` bytes with multi-byte characters
/// on both sides of the caret, so the window must respect char boundaries.
/// Numbered lines make every window occur once.
fn long_text() -> String {
    (0..120).map(|line| format!("regel {line} één\n")).collect()
}

/// Byte offset of character `index` of `text`; editor offsets are on character
/// boundaries.
fn char_offset(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(at, _)| at)
}

/// Every screen state the producer serves, visited in order.
fn exercise(viewport: Viewport, visit: &mut dyn FnMut(&str, View<'_>)) {
    let mut entries = Vec::new();
    for index in 0..12u64 {
        let mut entry = ListEntry::EMPTY;
        entry.object = 17 + index;
        let name = format!("Map {index}");
        entry.name[..name.len()].copy_from_slice(name.as_bytes());
        entry.name_length = name.len();
        entries.push(entry);
    }
    let base = view(viewport, &[]);
    visit("empty", base);
    let mut list = view(viewport, &entries);
    list.focus = Focus::Object(0);
    visit("list", list);
    list.list_scroll = 4;
    list.focus = Focus::Next;
    visit("list-scrolled", list);
    let mut editor = base;
    editor.screen = Screen::Editor;
    editor.contents = Some("WWW Mijn eigen tekst\nTweede regel");
    editor.focus = Focus::Document;
    editor.status = Status::Dirty;
    editor.caret = 3;
    editor.document_dirty = true;
    editor.can_save = true;
    visit("write", editor);
    editor.caret = 0;
    editor.anchor = 3;
    visit("reversed-selection", editor);
    let long = long_text();
    let mut windowed = editor;
    windowed.contents = Some(&long);
    windowed.anchor = char_offset(&long, 800);
    windowed.caret = char_offset(&long, 1000);
    visit("long-document", windowed);
    let mut saving = editor;
    saving.saving = true;
    saving.status = Status::Saving {
        completed: 1,
        total: 3,
    };
    saving.focus = Focus::CancelSave;
    visit("saving", saving);
    editor.tool = DocumentTool::Read;
    editor.editable = false;
    visit("read", editor);
    let mut dialog = editor;
    dialog.screen = Screen::ConfirmClose;
    dialog.focus = Focus::SaveAndBack;
    visit("confirm-close", dialog);
    let mut menu = editor;
    menu.document_menu = Some(DocumentMenu {
        bounds: nieuw_os_materiaal::Rect {
            x: 24,
            y: 24,
            width: viewport.logical_width() - 48,
            height: 192,
        },
        selected: 0,
    });
    menu.focus = Focus::ContextMenu;
    visit("menu", menu);
    for (name, screen, focus) in [
        ("rename", Screen::Rename, Focus::FormInput),
        ("organize", Screen::Organize, Focus::FormInput),
        ("history", Screen::History, Focus::FormCancel),
        ("filter", Screen::Filter, Focus::FormCancel),
    ] {
        let mut form = base;
        form.screen = screen;
        form.focus = focus;
        visit(name, form);
    }
    let mut desktop = Desktop::new();
    let mut overlay = base;
    overlay.desktop = Some(&desktop);
    visit("accounts", overlay);
    desktop.activate(Target::Personal);
    let mut overlay = base;
    overlay.desktop = Some(&desktop);
    visit("login-empty", overlay);
    assert!(desktop.set_password("synthetic-password"));
    let mut overlay = base;
    overlay.desktop = Some(&desktop);
    visit("login-filled", overlay);
    desktop.home();
    let mut overlay = base;
    overlay.desktop = Some(&desktop);
    visit("home", overlay);
    desktop.activate(Target::Search);
    let mut overlay = base;
    overlay.desktop = Some(&desktop);
    visit("search", overlay);
    assert!(desktop.set_query("xyz"));
    let mut overlay = base;
    overlay.desktop = Some(&desktop);
    visit("no-results", overlay);
}

/// Sends `body` through the SEM1 assembler in `CHUNK`-byte pieces.
fn reassemble(body: &[u8], generation: u64) -> Vec<u8> {
    let mut buffer = vec![0; body.len()];
    let mut asm = Assembler::new(&mut buffer);
    asm.begin(generation, body.len() as u32).unwrap();
    for (index, part) in body.chunks(CHUNK).enumerate() {
        asm.chunk(generation, (index * CHUNK) as u32, part).unwrap();
    }
    asm.commit(generation).unwrap().to_vec()
}

fn role(role: Role, masked: bool) -> sem::Role {
    match role {
        Role::Window => sem::Role::Window,
        Role::Heading => sem::Role::Heading,
        Role::List => sem::Role::List,
        Role::Button => sem::Role::Button,
        Role::ListItem => sem::Role::ListItem,
        Role::Text => sem::Role::Text,
        Role::TextEditor if masked => sem::Role::SecureTextField,
        Role::TextEditor => sem::Role::TextEditor,
        Role::Status => sem::Role::Status,
        Role::Dialog => sem::Role::Dialog,
    }
}

/// Checks one state: the SEM1 tree mirrors the Materiaal tree node by node,
/// and the encoded body survives chunking and decoding unchanged.
fn check(name: &str, state: View<'_>) -> Vec<u8> {
    let mut source = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let expected_count = Frame::new(state).semantics(&mut source).unwrap();
    let mut scratch = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let mut nodes = [sem::Node::default(); MAX_SEMANTIC_NODES];
    let count =
        sem1::nodes(state, &mut scratch, &mut nodes).unwrap_or_else(|e| panic!("{name}: {e:?}"));
    assert_eq!(count, expected_count, "{name}");
    for (node, src) in nodes[..count].iter().zip(&source[..count]) {
        assert_eq!(node.id, sem1::id(src.id), "{name}");
        assert_eq!(node.parent, src.parent.map_or(0, sem1::id), "{name}");
        assert_eq!(
            node.role,
            role(src.role, src.masked.is_some()),
            "{name} {:?}",
            src.id
        );
        assert_eq!(node.label, src.label, "{name}");
        assert_eq!(node.states.contains(States::FOCUSED), src.focused, "{name}");
        assert_eq!(node.states.contains(States::ENABLED), src.enabled, "{name}");
        assert_eq!(node.states.contains(States::READ_ONLY), src.read_only);
        assert_eq!(
            node.actions.contains(Actions::ACTIVATE),
            src.actions.activate
        );
        let full = src.value.is_some_and(|v| v.len() <= MAX_VALUE);
        if src.value.is_none() || full {
            assert_eq!(node.value, src.value, "{name} {:?}", src.id);
            assert_eq!(
                node.actions.contains(Actions::SET_VALUE),
                src.actions.set_value && src.masked.is_none(),
                "{name} {:?}",
                src.id
            );
        }
        let b = node.bounds;
        assert_eq!((b.x, b.y, b.width, b.height), {
            let r = src.bounds;
            (r.x, r.y, r.width, r.height)
        });
        assert_eq!(
            node.live,
            if src.id == SemanticId::Status {
                Live::Polite
            } else {
                Live::Off
            }
        );
        if let Some((completed, total)) = src.progress {
            assert_eq!(node.range, Some((completed as i64, 0, total as i64)));
        }
    }
    let mut body = vec![0; MAX_SNAPSHOT_BYTES];
    let length = sem1::encode(state, &mut body).unwrap();
    body.truncate(length);
    let assembled = reassemble(&body, state.generation);
    assert_eq!(assembled, body, "{name}");
    let mut decoded = vec![sem::Node::default(); MAX_SEMANTIC_NODES];
    let decoded_count = decode(&assembled, sem1::surface(&state), &mut decoded).unwrap();
    assert_eq!(&decoded[..decoded_count], &nodes[..count], "{name}");
    body
}

fn run(f: fn()) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn every_screen_state_round_trips_through_assembler_and_decoder() {
    run(|| {
        for viewport in viewports() {
            let mut states = 0;
            exercise(viewport, &mut |name, state| {
                check(name, state);
                states += 1;
            });
            assert_eq!(states, 20);
        }
    });
}

#[test]
fn ids_are_stable_nonzero_and_distinct() {
    let ids = [
        SemanticId::Window,
        SemanticId::Empty,
        SemanticId::Object(0),
        SemanticId::Object(1),
        SemanticId::CollectionSlot(0),
        SemanticId::FilterSlot(0),
        SemanticId::HistoryVersion(1),
        SemanticId::Desktop(Target::Guest),
        SemanticId::Desktop(Target::Password),
        SemanticId::Status,
        SemanticId::KeepMine,
        SemanticId::UseStored,
        SemanticId::OpenInSheets,
    ];
    let mapped: Vec<u32> = ids.iter().map(|id| sem1::id(*id)).collect();
    assert!(mapped.iter().all(|id| *id != 0));
    let mut unique = mapped.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), mapped.len());
    // The same control keeps its id when the screen state around it changes.
    let viewport = Viewport::new(960, 540, Scale::Percent100, 1).unwrap();
    let mut first = view(viewport, &[]);
    let mut second = first;
    second.generation = 9;
    second.status = Status::Saved { revision: 2 };
    first.focus = Focus::Refresh;
    let a = sem1::resolve(first, sem1::id(SemanticId::Refresh)).unwrap();
    let b = sem1::resolve(second, sem1::id(SemanticId::Refresh)).unwrap();
    assert_eq!(a.map(|r| r.0), Some(SemanticId::Refresh));
    assert_eq!(a, b);
}

#[test]
fn long_document_is_a_bounded_window_without_set_value() {
    run(|| {
        let viewport = Viewport::new(960, 540, Scale::Percent100, 1).unwrap();
        let long = long_text();
        assert!(long.len() > MAX_VALUE);
        let mut state = view(viewport, &[]);
        state.screen = Screen::Editor;
        state.contents = Some(&long);
        state.focus = Focus::Document;
        state.editable = true;
        let document = sem1::id(SemanticId::Document);
        let (a, b) = (char_offset(&long, 800), char_offset(&long, 1000));
        for (anchor, caret) in [(0, 0), (a, b), (b, a), (long.len(), long.len())] {
            state.anchor = anchor;
            state.caret = caret;
            let mut scratch = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let mut nodes = [sem::Node::default(); MAX_SEMANTIC_NODES];
            let count = sem1::nodes(state, &mut scratch, &mut nodes).unwrap();
            let node = nodes[..count].iter().find(|n| n.id == document).unwrap();
            let value = node.value.unwrap();
            assert!(value.len() <= MAX_VALUE && value.len() > MAX_VALUE - 4);
            let start = long.find(value).unwrap();
            assert!(start <= caret && caret <= start + value.len());
            let (low, high) = node.selection.unwrap();
            assert!(low <= high);
            assert_eq!(start + low as usize, anchor.min(caret).max(start));
            assert!(!node.actions.contains(Actions::SET_VALUE));
            assert_eq!(
                sem1::resolve(state, document).unwrap(),
                Some((SemanticId::Document, Actions::NONE))
            );
        }
    });
}

#[test]
fn password_is_a_sensitive_field_whose_length_never_reaches_the_snapshot() {
    run(|| {
        let viewport = Viewport::new(960, 540, Scale::Percent100, 1).unwrap();
        let base = view(viewport, &[]);
        let password = sem1::id(SemanticId::Desktop(Target::Password));
        let mut bodies = Vec::new();
        for secret in ["", "a", "a-much-longer-synthetic-passphrase"] {
            let mut desktop = Desktop::new();
            desktop.activate(Target::Personal);
            assert!(secret.is_empty() || desktop.set_password(secret));
            assert_eq!(desktop.password_len(), secret.len());
            let mut state = base;
            state.desktop = Some(&desktop);
            let mut scratch = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
            let mut nodes = [sem::Node::default(); MAX_SEMANTIC_NODES];
            let count = sem1::nodes(state, &mut scratch, &mut nodes).unwrap();
            let node = nodes[..count].iter().find(|n| n.id == password).unwrap();
            assert_eq!(node.role, sem::Role::SecureTextField);
            assert!(node.states.contains(States::SENSITIVE));
            assert_eq!(
                node.states.contains(States::HAS_CONTENT),
                !secret.is_empty()
            );
            assert_eq!((node.value, node.selection), (None, None));
            // The app-local field accepts a value; SEM1 refuses AT set-value.
            let source = scratch[..count]
                .iter()
                .find(|n| n.id == SemanticId::Desktop(Target::Password));
            let source = source.unwrap();
            // Secure because the node is masked, not because of its id (B, #829 n1).
            assert_eq!(source.masked, Some(!secret.is_empty()));
            assert!(source.actions.set_value);
            assert!(!node.actions.contains(Actions::SET_VALUE));
            let body = check("password", state);
            if secret.len() > 8 {
                assert!(!body.windows(secret.len()).any(|w| w == secret.as_bytes()));
            }
            bodies.push(body);
        }
        // One and many characters encode identically; only has-content differs
        // from the empty field.
        assert_eq!(bodies[1], bodies[2]);
        assert_eq!(bodies[0].len(), bodies[1].len());
        assert_ne!(bodies[0], bodies[1]);
    });
}

#[test]
fn resolve_refuses_ids_absent_from_the_current_tree() {
    let viewport = Viewport::new(960, 540, Scale::Percent100, 1).unwrap();
    let state = view(viewport, &[]);
    for absent in [
        0,
        u32::MAX,
        sem1::id(SemanticId::Save),
        sem1::id(SemanticId::Object(17)),
        sem1::id(SemanticId::Desktop(Target::Password)),
    ] {
        assert_eq!(sem1::resolve(state, absent).unwrap(), None);
    }
}

#[test]
fn a_too_small_output_is_refused() {
    let viewport = Viewport::new(960, 540, Scale::Percent100, 1).unwrap();
    let state = view(viewport, &[]);
    let mut scratch = [SemanticNode::EMPTY; MAX_SEMANTIC_NODES];
    let mut nodes = [sem::Node::default(); 2];
    assert_eq!(
        sem1::nodes(state, &mut scratch, &mut nodes),
        Err(sem1::Error::Semantics(sem::Error::Capacity))
    );
    let mut body = [0u8; 16];
    assert_eq!(
        sem1::encode(state, &mut body),
        Err(sem1::Error::Semantics(sem::Error::Buffer))
    );
}

#[allow(dead_code)]
mod common;

#[test]
fn history_selection_follows_the_preview_even_when_tab_moves_focus() {
    use nieuw_os_document_session::{volume::Buffers, EditMode};
    use nieuw_os_input_core::Event;
    use nieuw_os_materiaal::controller::InputEnvelope;
    use ui_core::{KeyAction, KeyboardEvent, KeyboardModifiers, PhysicalKey};

    run(|| {
        let host = common::Host::new();
        for text in ["First", "Second", "Third"] {
            host.borrow_mut().seed(0, text.as_bytes());
        }
        let (mut draft, mut original, mut staging) = ([0; 512], [0; 512], [0; 512]);
        let mut ui = common::controller(
            &host,
            EditMode::ReadWrite,
            Buffers {
                draft: &mut draft,
                original: &mut original,
                staging: &mut staging,
            },
        );
        ui.open(0).unwrap();
        ui.begin_history().unwrap();
        for (sequence, slot) in [(1, 1), (2, 2)] {
            ui.select_history(slot).unwrap();
            ui.deliver(InputEnvelope {
                epoch: common::INPUT_EPOCH,
                sequence,
                generation: 1,
                event: Event::Key(KeyboardEvent {
                    key: PhysicalKey::Tab,
                    action: KeyAction::Press,
                    modifiers: KeyboardModifiers::default(),
                }),
            })
            .unwrap();
            let view = ui.view();
            assert_ne!(view.focus, Focus::HistoryVersion(slot));
            assert_eq!(
                view.proposed,
                Some(if slot == 1 { "Second" } else { "First" })
            );
            let body = check("history after tab", view);
            let mut nodes = [sem::Node::default(); MAX_SEMANTIC_NODES];
            let count = decode(&body, sem1::surface(&view), &mut nodes).unwrap();
            let selected: Vec<_> = nodes[..count]
                .iter()
                .filter(|node| node.states.contains(States::SELECTED))
                .map(|node| node.id)
                .collect();
            assert_eq!(selected, [sem1::id(SemanticId::HistoryVersion(slot))]);
        }
    });
}
