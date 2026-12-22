//! Saving protected documents through the worker: protection is kept,
//! changed only with the permissions password, and reported on open.

use super::*;
use crate::engine::protect::tests::{
    fixture, page_texts, protection_of, restricted, set, test_pdfium, PAGE_TEXT,
};
use crate::engine::protect::{PermissionSet, ProtectRequest};

fn quiet(pdfium: &Pdfium) -> WorkerState<'_> {
    WorkerState::new(
        pdfium.bindings(),
        pdfium,
        OcrService::new(Arc::new(|_: &[u8]| None), Arc::new(|_| {})),
        false,
    )
}

/// Both fixture pages kept, a highlight added to the first.
fn highlight_plan() -> EditPlan {
    let page = |i: u32, annots: serde_json::Value| {
        serde_json::json!({
            "srcIndex": i, "widthPt": 300.0, "heightPt": 400.0, "rotation": 0,
            "annots": annots, "texts": [], "images": []
        })
    };
    let highlight = serde_json::json!([{
        "kind": "highlight",
        "rect": { "x": 30.0, "y": 290.0, "w": 120.0, "h": 24.0 },
        "color": "#ffd400", "opacity": 0.4
    }]);
    serde_json::from_value(serde_json::json!({
        "pages": [page(0, highlight), page(1, serde_json::json!([]))],
        "form": []
    }))
    .expect("plan")
}

fn annotation_count(pdfium: &Pdfium, path: &Path, password: Option<&str>) -> usize {
    let document = pdfium.load_pdf_from_file(path, password).expect("opens");
    let page = document.pages().get(0).expect("page");
    page.annotations().len()
}

/// The fixture, protected with an open password "user" and a permissions
/// password "owner" that withholds most rights.
fn protected_fixture(state: &mut WorkerState, dir: &Path) -> PathBuf {
    let plain = dir.join("plain.pdf");
    let src = dir.join("protected.pdf");
    fixture(state.pdfium, &plain);
    let doc = do_open(state, plain.to_str().unwrap().into(), None)
        .unwrap()
        .doc_id;
    let saved = do_save(
        state,
        doc,
        highlight_plan(),
        src.clone(),
        set("user", "owner", restricted()),
        false,
        false,
    )
    .expect("protect");
    assert_eq!(saved.reopen_password.as_deref(), Some("owner"));
    src
}

#[test]
fn a_protected_document_reports_its_protection_on_open() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let dir = tempfile::tempdir().unwrap();
    let mut state = quiet(&pdfium);
    let src = protected_fixture(&mut state, dir.path());

    let plain = do_open(
        &mut state,
        dir.path().join("plain.pdf").to_str().unwrap().into(),
        None,
    )
    .unwrap();
    assert!(!plain.protection.encrypted);

    let user = do_open(
        &mut state,
        src.to_str().unwrap().into(),
        Some("user".into()),
    )
    .unwrap();
    let p = &user.protection;
    assert!(p.encrypted && p.open_password && !p.owner_unlocked && p.restricted());
    assert_eq!((p.revision, p.method.as_str()), (6, "AES-256"));
    assert_eq!(p.permissions, restricted());

    let owner = do_open(
        &mut state,
        src.to_str().unwrap().into(),
        Some("owner".into()),
    )
    .unwrap();
    assert!(owner.protection.owner_unlocked && owner.protection.open_password);
}

#[test]
fn saving_keeps_the_protection_it_was_opened_with() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let dir = tempfile::tempdir().unwrap();
    let mut state = quiet(&pdfium);
    let src = protected_fixture(&mut state, dir.path());
    let out = dir.path().join("kept.pdf");

    let doc = do_open(
        &mut state,
        src.to_str().unwrap().into(),
        Some("user".into()),
    )
    .unwrap()
    .doc_id;
    let saved = do_save(
        &mut state,
        doc,
        highlight_plan(),
        out.clone(),
        ProtectRequest::Keep,
        false,
        false,
    )
    .expect("save");
    assert_eq!(saved.reopen_password.as_deref(), Some("user"));
    assert_eq!(page_texts(&pdfium, &out, Some("user")).unwrap(), PAGE_TEXT);
    assert!(
        page_texts(&pdfium, &out, None).is_err(),
        "still asks for a password"
    );
    let kept = protection_of(&pdfium, &out, Some("user")).unwrap();
    assert_eq!((kept.revision, kept.permissions), (6, restricted()));
    assert!(
        protection_of(&pdfium, &out, Some("owner"))
            .unwrap()
            .owner_unlocked
    );
    assert_eq!(
        annotation_count(&pdfium, &out, Some("user")),
        2,
        "both highlights"
    );

    // Over its own file, too.
    let saved = do_save(
        &mut state,
        doc,
        highlight_plan(),
        src.clone(),
        ProtectRequest::Keep,
        false,
        false,
    )
    .expect("save in place");
    let reopened = do_open(
        &mut state,
        src.to_str().unwrap().into(),
        saved.reopen_password.clone(),
    )
    .unwrap();
    assert!(reopened.protection.encrypted && reopened.protection.restricted());
}

#[test]
fn changing_a_restricted_document_takes_its_permissions_password() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let dir = tempfile::tempdir().unwrap();
    let mut state = quiet(&pdfium);
    let src = protected_fixture(&mut state, dir.path());
    let out = dir.path().join("open.pdf");

    let doc = do_open(
        &mut state,
        src.to_str().unwrap().into(),
        Some("user".into()),
    )
    .unwrap()
    .doc_id;
    let refused = do_save(
        &mut state,
        doc,
        highlight_plan(),
        out.clone(),
        ProtectRequest::Remove,
        false,
        false,
    );
    assert!(matches!(refused, Err(AppError::Unsupported(_))));
    assert!(!out.exists());

    assert!(matches!(
        do_unlock_permissions(&mut state, doc, "user".into()),
        Err(AppError::PasswordRequired)
    ));
    let unlocked = do_unlock_permissions(&mut state, doc, "owner".into()).unwrap();
    assert!(unlocked.owner_unlocked && unlocked.open_password);

    let saved = do_save(
        &mut state,
        doc,
        highlight_plan(),
        out.clone(),
        ProtectRequest::Remove,
        false,
        false,
    )
    .expect("remove");
    assert_eq!(saved.reopen_password, None);
    assert_eq!(page_texts(&pdfium, &out, None).unwrap(), PAGE_TEXT);
    assert!(!protection_of(&pdfium, &out, None).unwrap().encrypted);
}

#[test]
fn new_protection_replaces_the_old() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let dir = tempfile::tempdir().unwrap();
    let mut state = quiet(&pdfium);
    let src = protected_fixture(&mut state, dir.path());
    let out = dir.path().join("changed.pdf");

    let doc = do_open(
        &mut state,
        src.to_str().unwrap().into(),
        Some("owner".into()),
    )
    .unwrap()
    .doc_id;
    let saved = do_save(
        &mut state,
        doc,
        highlight_plan(),
        out.clone(),
        set("new open", "", PermissionSet::all()),
        false,
        false,
    )
    .expect("change");
    assert_eq!(saved.reopen_password.as_deref(), Some("new open"));
    assert!(page_texts(&pdfium, &out, Some("user")).is_err());
    assert!(page_texts(&pdfium, &out, Some("owner")).is_err());
    let now = protection_of(&pdfium, &out, Some("new open")).unwrap();
    assert!(now.encrypted && now.open_password && !now.restricted());
}

#[test]
fn a_save_refuses_a_file_rewritten_since_it_was_opened() {
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("draft.pdf");
    fixture(&pdfium, &src);
    let doc = do_open(&mut state, src.to_str().unwrap().into(), None)
        .unwrap()
        .doc_id;

    // Another program writes a new version over it, in place.
    let mut newer = std::fs::read(&src).unwrap();
    newer.extend_from_slice(b"\n% recompiled\n");
    std::fs::write(&src, &newer).unwrap();

    let refused = do_save(
        &mut state,
        doc,
        highlight_plan(),
        src.clone(),
        ProtectRequest::Keep,
        false,
        false,
    );
    assert!(matches!(refused, Err(AppError::Changed)), "{refused:?}");
    assert_eq!(std::fs::read(&src).unwrap(), newer, "left as it was");
    assert!(state.docs.contains_key(&doc), "the edits stay open");

    // Opened again, the new version saves.
    let doc = do_open(&mut state, src.to_str().unwrap().into(), None)
        .unwrap()
        .doc_id;
    do_save(
        &mut state,
        doc,
        highlight_plan(),
        src.clone(),
        ProtectRequest::Keep,
        false,
        false,
    )
    .expect("saves");
    assert_eq!(annotation_count(&pdfium, &src, None), 1);
}

#[test]
fn a_new_modification_time_alone_is_not_a_change() {
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("synced.pdf");
    fixture(&pdfium, &src);
    let doc = do_open(&mut state, src.to_str().unwrap().into(), None)
        .unwrap()
        .doc_id;
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(&src)
        .unwrap()
        .set_modified(later)
        .unwrap();
    do_save(
        &mut state,
        doc,
        highlight_plan(),
        src.clone(),
        ProtectRequest::Keep,
        false,
        false,
    )
    .expect("saves");
}

/// A page's text through the document's own handle, as the reader gets it.
fn open_page_text(state: &mut WorkerState, doc: DocId, src: u32) -> Option<String> {
    let page = state.page_handle(doc, src).ok()?;
    let b = state.bindings;
    let text = b.FPDFText_LoadPage(page);
    let out = (0..b.FPDFText_CountChars(text))
        .filter_map(|i| char::from_u32(b.FPDFText_GetUnicode(text, i)))
        .collect::<String>();
    b.FPDFText_ClosePage(text);
    Some(out.trim().to_owned())
}

#[test]
fn an_open_document_outlives_its_file_being_rewritten() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("draft.pdf");
    fixture(&pdfium, &src);
    let size = std::fs::metadata(&src).unwrap().len() as usize;

    // Half written, then emptied: neither page has been read yet.
    for partial in [vec![b' '; size / 2], Vec::new()] {
        fixture(&pdfium, &src);
        let doc = do_open(&mut state, src.to_str().unwrap().into(), None)
            .unwrap()
            .doc_id;
        std::fs::write(&src, &partial).unwrap();
        for (i, text) in PAGE_TEXT.iter().enumerate() {
            assert_eq!(
                open_page_text(&mut state, doc, i as u32).as_deref(),
                Some(*text)
            );
        }
        // What is printed is built from the file, so it is refused.
        let out = dir.path().join("print.pdf");
        let printed = do_build_print_pdf(&mut state, doc, highlight_plan(), &out);
        assert!(matches!(printed, Err(AppError::Changed)), "{printed:?}");
    }
}

#[test]
fn a_file_over_the_limit_is_not_held_in_memory() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("large.pdf");
    fixture(&pdfium, &src);
    let size = std::fs::metadata(&src).unwrap().len();
    for (limit, held) in [(size, true), (size - 1, false)] {
        state.hold_limit = limit;
        let doc = do_open(&mut state, src.to_str().unwrap().into(), None)
            .unwrap()
            .doc_id;
        assert_eq!(state.docs[&doc]._held.is_some(), held);
        assert_eq!(
            open_page_text(&mut state, doc, 1).as_deref(),
            Some(PAGE_TEXT[1])
        );
    }
}

/// Pages of one or more lines of text, written over whatever is at `path`.
fn write_pages(pdfium: &Pdfium, path: &Path, pages: &[&[(&str, f32)]]) {
    let mut document = pdfium.create_new_pdf().unwrap();
    let font = document.fonts_mut().helvetica();
    for lines in pages {
        let mut page = document
            .pages_mut()
            .create_page_at_end(PdfPagePaperSize::Custom(
                PdfPoints::new(300.0),
                PdfPoints::new(400.0),
            ))
            .unwrap();
        for (line, y) in *lines {
            let mut text =
                PdfPageTextObject::new(&document, line, font, PdfPoints::new(10.0)).unwrap();
            text.translate(PdfPoints::new(30.0), PdfPoints::new(*y))
                .unwrap();
            page.objects_mut().add_text_object(text).unwrap();
        }
    }
    document.save_to_file(path).unwrap();
}

#[test]
fn a_rewritten_document_reopens_at_the_same_text() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let shared = super::tests::test_shared(dir.path());
    let src = dir.path().join("draft.pdf");
    let reading: (&str, f32) = ("The line being read when it changed", 200.0);
    write_pages(
        &pdfium,
        &src,
        &[&[("The opening of the draft", 350.0)], &[reading]],
    );
    let old = do_open(&mut state, src.to_str().unwrap().into(), None)
        .unwrap()
        .doc_id;
    assert!(changed_documents(&state, &src).is_empty());

    // Half of a new version on disk: noticed, and not opened.
    let whole = std::fs::read(&src).unwrap();
    std::fs::write(&src, &whole[..whole.len() / 2]).unwrap();
    assert_eq!(changed_documents(&state, &src), [old]);
    assert!(do_reopen(&mut state, &shared, old, None).is_err());
    assert_eq!(state.docs.len(), 1, "nothing left behind");

    write_pages(
        &pdfium,
        &src,
        &[
            &[("The opening of the draft", 350.0)],
            &[("A page that was not there", 350.0)],
            &[("More that is new as well", 350.0), (reading.0, 100.0)],
        ],
    );
    let reopened = do_reopen(&mut state, &shared, old, Some((1, 0.4))).unwrap();
    assert_eq!(reopened.meta.page_count, 3);
    let (page, at) = reopened.place.expect("found");
    assert_eq!(page, 2);
    // 100 pt lower on a page of 400.
    assert!((at - 0.65).abs() < 0.005, "{at}");
    // The old one still reads, until it is closed; the new one is current.
    assert!(state.docs.contains_key(&old));
    assert_eq!(changed_documents(&state, &src), [old]);
}

#[test]
fn a_protected_document_reopens_with_its_password() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let shared = super::tests::test_shared(dir.path());
    let src = protected_fixture(&mut state, dir.path());
    let doc = do_open(
        &mut state,
        src.to_str().unwrap().into(),
        Some("user".into()),
    )
    .unwrap()
    .doc_id;
    let reopened = do_reopen(&mut state, &shared, doc, None).unwrap();
    assert_eq!(reopened.meta.page_count, 2);
    assert_eq!(reopened.place, None);
}

/// Work the queue until it is empty.
fn drain(state: &mut WorkerState, shared: &EngineShared) {
    while !shared.queue.is_empty() {
        let (meta, work) = shared.queue.pop_blocking().expect("work");
        handle_work(state, shared, meta, work);
    }
}

#[test]
fn a_documents_text_is_read_a_page_at_a_time_and_kept() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().expect("temp dir");
    let shared = super::tests::test_shared(dir.path());
    let path = dir.path().join("plain.pdf");
    fixture(&pdfium, &path);
    let doc = do_open(&mut state, path.to_string_lossy().to_string(), None)
        .expect("opens")
        .doc_id;
    let ask = |state: &mut WorkerState| {
        let (tx, rx) = std::sync::mpsc::channel();
        let meta = JobMeta {
            doc,
            gen: shared.gens.current(doc),
            epoch: shared.cancels.current(doc),
        };
        let respond = Box::new(move |text| tx.send(text).expect("asked"));
        handle_work(state, &shared, meta, Work::DocText { doc, respond });
        rx
    };
    let (first, second) = (ask(&mut state), ask(&mut state));
    // One step per page for the two of them, each back in the queue.
    let mut steps = 0;
    while !shared.queue.is_empty() {
        let (meta, work) = shared.queue.pop_blocking().expect("work");
        assert!(matches!(work, Work::DocTextNext { .. }));
        handle_work(&mut state, &shared, meta, work);
        steps += 1;
    }
    assert_eq!(steps, 2);
    let text = first.recv().expect("answered").expect("text");
    assert!(Arc::ptr_eq(
        &text,
        &second.recv().expect("answered").expect("text")
    ));
    assert_eq!(text.sizes.len(), 2);
    let said = text.text(0..text.words.len());
    assert!(PAGE_TEXT.iter().all(|page| said.contains(page)), "{said}");
    // Asked again, it is there already.
    let again = ask(&mut state).try_recv().expect("at once").expect("text");
    assert!(Arc::ptr_eq(&text, &again));

    // Closed while it is read: whoever waits is told, and nothing is kept.
    shared.close_doc_text(doc);
    let waiting = ask(&mut state);
    let (meta, work) = shared.queue.pop_blocking().expect("work");
    handle_work(&mut state, &shared, meta, work);
    state.close_doc(doc, &shared);
    assert!(matches!(
        waiting.try_recv().expect("told"),
        Err(AppError::DocumentNotFound)
    ));
    drain(&mut state, &shared);
    assert!(shared.doc_texts.lock().get(doc).is_none());
    assert!(state.doc_pages.is_empty());
}

/// A file of more than 128 KB whose ends stay the same when its middle is
/// patched in place, which is all a fingerprint looks at.
fn padded_fixture(pdfium: &Pdfium, path: &Path) -> usize {
    fixture(pdfium, path);
    let mut bytes = std::fs::read(path).unwrap();
    let start = bytes.len();
    // After the trailer, where a reader skips it, ended like a PDF again.
    let trailer = bytes
        .windows(9)
        .rposition(|w| w == b"startxref")
        .expect("trailer");
    let trailer = bytes[trailer..].to_vec();
    bytes.extend(std::iter::repeat_n(b"% padding\n", 30_000).flatten());
    bytes.extend(trailer);
    std::fs::write(path, &bytes).unwrap();
    start + 150_000
}

#[test]
fn a_patch_in_the_middle_of_a_large_file_is_a_change() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("large.pdf");
    let middle = padded_fixture(&pdfium, &src);
    let doc = do_open(&mut state, src.to_str().unwrap().into(), None)
        .unwrap()
        .doc_id;
    let before = library::content_fingerprint(&src);
    let mut bytes = std::fs::read(&src).unwrap();
    bytes[middle] ^= 1;
    std::fs::write(&src, &bytes).unwrap();
    set_later(&src);
    assert_eq!(library::content_fingerprint(&src), before);
    assert_eq!(changed_documents(&state, &src), [doc]);
    let saved = do_save(
        &mut state,
        doc,
        highlight_plan(),
        src.clone(),
        ProtectRequest::Keep,
        false,
        false,
    );
    assert!(matches!(saved, Err(AppError::Changed)), "{saved:?}");
}

fn set_later(path: &Path) {
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(later).unwrap();
}

#[test]
fn only_the_open_version_is_signed() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    for limit in [u64::MAX / 8, 0] {
        let mut state = quiet(&pdfium);
        state.hold_limit = limit;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("contract.pdf");
        fixture(&pdfium, &src);
        let opened = std::fs::read(&src).unwrap();
        let doc = do_open(&mut state, src.to_str().unwrap().into(), None)
            .unwrap()
            .doc_id;
        assert_eq!(do_sign_source(&mut state, doc, &src).unwrap(), opened);

        // Rewritten while the signature is being made: kept as it is.
        let rewritten = [opened.as_slice(), b"\n% another version\n"].concat();
        std::fs::write(&src, &rewritten).unwrap();
        set_later(&src);
        let written = do_write_signed(&mut state, doc, opened.clone(), src.clone());
        assert!(matches!(written, Err(AppError::Changed)), "{written:?}");
        assert_eq!(std::fs::read(&src).unwrap(), rewritten);
        assert!(state.docs.contains_key(&doc));

        // Rewritten before: nothing to sign. A copy saved from the document
        // is signed as it is, and may be written over.
        let refused = do_sign_source(&mut state, doc, &src);
        assert!(matches!(refused, Err(AppError::Changed)));
        let copy = dir.path().join("copy.pdf");
        std::fs::write(&copy, &opened).unwrap();
        assert_eq!(do_sign_source(&mut state, doc, &copy).unwrap(), opened);
        do_write_signed(&mut state, doc, opened, copy).expect("writes the copy");
    }
}

#[test]
fn files_held_in_memory_have_a_limit_together() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("one.pdf");
    fixture(&pdfium, &src);
    state.hold_limit = std::fs::metadata(&src).unwrap().len();
    let mut open = || do_open(&mut state, src.to_str().unwrap().into(), None).unwrap();
    let held: Vec<bool> = (0..HELD_FILES + 2).map(|_| open().held).collect();
    assert_eq!(held, [true, true, true, true, false, false]);
}

#[test]
fn what_is_found_in_an_old_version_is_not_kept_for_the_new_one() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let shared = super::tests::test_shared(dir.path());
    let src = dir.path().join("draft.pdf");
    write_pages(&pdfium, &src, &[&[("The first version", 350.0)]]);
    let old_print = library::content_fingerprint(&src).unwrap();
    let old = do_open(&mut state, src.to_str().unwrap().into(), None)
        .unwrap()
        .doc_id;
    write_pages(&pdfium, &src, &[&[("Another version of it", 350.0)]]);
    let new_print = library::content_fingerprint(&src).unwrap();
    assert_ne!(old_print, new_print);

    while !do_generated_outline(&mut state, &shared, old).unwrap().done {}
    let kept = |print: &str| {
        let file = shared
            .app_data_dir
            .join("outlines")
            .join(format!("{print}.json"));
        file.exists()
    };
    assert!(kept(&old_print) && !kept(&new_print));
    start_hover_index(&mut state, &shared, old, 1);
    assert_eq!(state.hovers[&old].fingerprint.as_ref(), Some(&old_print));
}

fn save_as(state: &mut WorkerState, doc: DocId, plan: EditPlan, dest: &Path) -> AppResult<()> {
    let keep = ProtectRequest::Keep;
    do_save(state, doc, plan, dest.to_path_buf(), keep, false, false).map(|_| ())
}

#[test]
fn a_copy_is_saved_of_the_version_that_is_open() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let src = protected_fixture(&mut state, dir.path());
    let opened = std::fs::read(&src).unwrap();
    let copy = dir.path().join("copy.pdf");
    let mut open = |limit| {
        std::fs::write(&src, &opened).unwrap();
        state.hold_limit = limit;
        let path = src.to_str().unwrap().to_owned();
        do_open(&mut state, path, Some("owner".into()))
            .unwrap()
            .doc_id
    };
    let (held, also_held, not_held) = (open(u64::MAX / 8), open(u64::MAX / 8), open(0));

    // Another document altogether is at the path, then none.
    write_pages(&pdfium, &src, &[&[("Something else", 350.0)]]);
    set_later(&src);
    let other = std::fs::read(&src).unwrap();
    save_as(&mut state, held, highlight_plan(), &copy).expect("saves a copy");
    assert_eq!(
        page_texts(&pdfium, &copy, Some("owner")).unwrap(),
        PAGE_TEXT
    );
    assert_eq!(annotation_count(&pdfium, &copy, Some("owner")), 2);
    assert!(page_texts(&pdfium, &copy, None).is_err(), "still protected");
    let refused = save_as(&mut state, held, highlight_plan(), &src);
    assert!(matches!(refused, Err(AppError::Changed)), "{refused:?}");
    #[cfg(unix)]
    {
        // Nor by another name.
        let folder = dir.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &folder).unwrap();
        let by_link = folder.join("protected.pdf");
        let refused = save_as(&mut state, held, highlight_plan(), &by_link);
        assert!(matches!(refused, Err(AppError::Changed)), "{refused:?}");
    }
    assert_eq!(std::fs::read(&src).unwrap(), other, "left as it is");
    std::fs::remove_file(&copy).unwrap();
    let refused = save_as(&mut state, not_held, highlight_plan(), &copy);
    assert!(matches!(refused, Err(AppError::Changed)), "{refused:?}");
    assert!(!copy.exists());

    // The file deleted outright. Only where that can happen: Windows refuses
    // to delete a file another handle has open, and `not_held` has one. The
    // panic it raised here poisoned PDFium's shared lock and failed every
    // PDFium test after it.
    #[cfg(unix)]
    {
        std::fs::remove_file(&src).unwrap();
        save_as(&mut state, also_held, highlight_plan(), &copy).expect("saves a copy");
        assert_eq!(
            page_texts(&pdfium, &copy, Some("owner")).unwrap(),
            PAGE_TEXT
        );
    }
    #[cfg(not(unix))]
    let _ = also_held;
}

#[test]
fn inserted_pages_outlive_the_file_they_came_from() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let dir = tempfile::tempdir().unwrap();
    for (limit, gone) in [
        (u64::MAX / 8, true),
        (u64::MAX / 8, false),
        (0, true),
        (0, false),
    ] {
        // A file read from disk, not held in memory, stays open, and Windows
        // will not delete an open file. Its panic would poison PDFium's
        // shared lock and fail every PDFium test after it.
        if gone && limit == 0 && cfg!(windows) {
            continue;
        }
        let mut state = quiet(&pdfium);
        state.hold_limit = limit;
        let (src, other) = (dir.path().join("paper.pdf"), dir.path().join("cover.pdf"));
        let copy = dir.path().join("copy.pdf");
        let _ = std::fs::remove_file(&copy);
        fixture(&pdfium, &src);
        write_pages(&pdfium, &other, &[&[("The cover", 350.0)]]);
        let mut open = |path: &Path| {
            let path = path.to_str().unwrap().to_owned();
            do_open(&mut state, path, None).unwrap().doc_id
        };
        let (doc, cover) = (open(&src), open(&other));
        let mut plan = highlight_plan();
        plan.pages[1].src_index = Some(0);
        plan.pages[1].source = Some(cover);
        if gone {
            std::fs::remove_file(&other).unwrap();
        } else {
            write_pages(&pdfium, &other, &[&[("Another cover", 350.0)]]);
            set_later(&other);
        }
        let saved = save_as(&mut state, doc, plan, &copy);
        if limit == 0 {
            let why = saved.expect_err("not its pages any more").to_string();
            assert!(why.contains("cover.pdf"), "{why}");
            assert!(!copy.exists());
        } else {
            saved.expect("saves");
            let texts = page_texts(&pdfium, &copy, None).unwrap();
            assert_eq!(texts, [PAGE_TEXT[0], "The cover"]);
        }
    }
}

#[test]
fn a_copy_with_other_pages_is_signed() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let (src, copy) = (
        dir.path().join("contract.pdf"),
        dir.path().join("signed.pdf"),
    );
    fixture(&pdfium, &src);
    let doc = do_open(&mut state, src.to_str().unwrap().into(), None)
        .unwrap()
        .doc_id;
    let mut plan = highlight_plan();
    plan.pages.truncate(1);
    save_as(&mut state, doc, plan, &copy).unwrap();
    let bytes = do_sign_source(&mut state, doc, &copy).unwrap();
    do_write_signed(&mut state, doc, bytes, copy.clone()).expect("one page, as saved");

    // A file with other pages than were signed is still not let through.
    do_sign_source(&mut state, doc, &copy).unwrap();
    let whole = std::fs::read(&src).unwrap();
    assert!(do_write_signed(&mut state, doc, whole, copy).is_err());
}

#[test]
fn a_review_is_exported_only_onto_the_version_it_was_laid_out_for() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let shared = super::tests::test_shared(dir.path());
    let (src, dest) = (dir.path().join("draft.pdf"), dir.path().join("review.pdf"));
    fixture(&pdfium, &src);
    let doc = do_open(&mut state, src.to_str().unwrap().into(), None)
        .unwrap()
        .doc_id;
    let export = |state: &mut WorkerState| {
        let request = serde_json::from_value(serde_json::json!({
            "source": src, "dest": dest, "docId": doc, "marginPt": 180.0
        }))
        .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let work = Work::MarkupExport {
            request: Box::new(request),
            sheets: Vec::new(),
            respond: Box::new(move |result| tx.send(result).unwrap()),
        };
        let meta = JobMeta {
            doc: 0,
            gen: 0,
            epoch: 0,
        };
        handle_work(state, &shared, meta, work);
        rx.recv().unwrap()
    };
    export(&mut state).expect("exports");
    std::fs::remove_file(&dest).unwrap();

    write_pages(&pdfium, &src, &[&[("Recompiled", 350.0)]]);
    set_later(&src);
    let refused = export(&mut state);
    assert!(matches!(refused, Err(AppError::Changed)), "{refused:?}");
    state.close_doc(doc, &shared);
    let refused = export(&mut state);
    assert!(matches!(refused, Err(AppError::Changed)), "{refused:?}");
    assert!(!dest.exists());
}

#[test]
fn a_touched_file_is_read_through_once_and_a_replaced_version_never() {
    let _guard = pdfium_init::test_guard();
    let pdfium = test_pdfium();
    let mut state = quiet(&pdfium);
    let dir = tempfile::tempdir().unwrap();
    let shared = super::tests::test_shared(dir.path());
    let src = dir.path().join("draft.pdf");
    fixture(&pdfium, &src);
    let old = do_open(&mut state, src.to_str().unwrap().into(), None)
        .unwrap()
        .doc_id;
    set_later(&src);
    assert!(changed_documents(&state, &src).is_empty());
    let stamp = state.docs[&old].mark.as_ref().unwrap().stamp.get();
    assert_eq!(Some(stamp), library::file_stamp(&src));

    write_pages(&pdfium, &src, &[&[("The second version", 350.0)]]);
    let dropped = do_reopen(&mut state, &shared, old, None)
        .unwrap()
        .meta
        .doc_id;
    // Closed untaken: the old one is still the one on show.
    state.close_doc(dropped, &shared);
    assert_eq!(changed_documents(&state, &src), [old]);
    let new = do_reopen(&mut state, &shared, old, None)
        .unwrap()
        .meta
        .doc_id;
    assert_eq!(changed_documents(&state, &src), [old]);
    let meta = JobMeta {
        doc: new,
        gen: 0,
        epoch: 0,
    };
    handle_work(&mut state, &shared, meta, Work::StartIndexing { doc: new });
    assert!(changed_documents(&state, &src).is_empty());
    write_pages(&pdfium, &src, &[&[("The third", 350.0)]]);
    set_later(&src);
    assert_eq!(changed_documents(&state, &src), [new]);
}
