//! CLI end-to-end test: `literary-engine project ...` drives the Phase 16
//! ApplicationService, so the CLI behavior is the application behavior.
//! Full offline flow: create → import → analyze → analyze-advanced (mock) →
//! review approve-all → promote → translate (echo) → export → reopen.

use std::path::PathBuf;
use std::process::Command;

fn binary() -> PathBuf {
    // Cargo sets CARGO_BIN_EXE_literary-engine for integration tests.
    PathBuf::from(env!("CARGO_BIN_EXE_literary-engine"))
}

fn temp_dir(tag: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("p16-cli-{tag}-{nonce}"))
}

fn write_book(path: &PathBuf) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        path,
        "# Chapter 1\n\nShirin walked into the garden of roses. The fountain murmured softly.\n\nFarhad watched from the terrace, his hands trembling with quiet longing.\n\nA nightingale sang from the cypress tree.\n\n# Chapter 2\n\nShirin sat by the fountain, remembering the nightingale's song.\n\nFarhad approached with a single red rose in his trembling hands.\n\nThe garden held its breath between them.\n\n# Chapter 3\n\nShirin and Farhad stood beneath the cypress tree at dusk.\n\nThe nightingale sang again, and this time it was a promise.\n\nFarhad placed the rose in Shirin's hands without a word.\n",
    )
    .unwrap();
}

fn run(args: &[&str]) -> (bool, String) {
    let output = Command::new(binary())
        .args(args)
        .output()
        .expect("run binary");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    (output.status.success(), format!("{stdout}\n{stderr}"))
}

#[test]
fn project_commands_run_the_full_offline_workflow() {
    let root = temp_dir("wf");
    let book = root.join("book.md");
    write_book(&book);
    let project = root.join("proj");

    // create
    let (ok, out) = run(&[
        "project",
        "create",
        project.to_str().unwrap(),
        "--name",
        "E2E",
    ]);
    assert!(ok, "create failed:\n{out}");
    // refuse to overwrite
    let (ok, _) = run(&["project", "create", project.to_str().unwrap()]);
    assert!(!ok, "second create on the same project must fail");

    // import
    let (ok, out) = run(&[
        "project",
        "import",
        project.to_str().unwrap(),
        book.to_str().unwrap(),
    ]);
    assert!(ok, "import failed:\n{out}");
    assert!(out.contains("3 chapters"));

    // status: Imported
    let (ok, out) = run(&[
        "project",
        "status",
        project.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(ok, "status failed:\n{out}");
    let snapshot: serde_json::Value = serde_json::from_str(&out).expect("valid json snapshot");
    assert_eq!(snapshot["status"], "imported");
    assert_eq!(snapshot["source"]["chapters"], 3);

    // analyze
    let (ok, out) = run(&["project", "analyze", project.to_str().unwrap()]);
    assert!(ok, "analyze failed:\n{out}");
    assert!(out.contains("review queue"));

    // analyze-advanced (offline mock)
    let (ok, out) = run(&["project", "analyze-advanced", project.to_str().unwrap()]);
    assert!(ok, "analyze-advanced failed:\n{out}");
    assert!(out.contains("advanced analysis complete"));

    // status: NeedsReview
    let (ok, out) = run(&[
        "project",
        "status",
        project.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(ok);
    let snapshot: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(snapshot["status"], "needs_review");
    assert!(snapshot["review"]["pending"].as_u64().unwrap() > 0);

    // review list
    let (ok, out) = run(&["project", "review", project.to_str().unwrap(), "list"]);
    assert!(ok, "review list failed:\n{out}");
    assert!(out.contains("items"));

    // approve-all + promote
    let (ok, out) = run(&[
        "project",
        "review",
        project.to_str().unwrap(),
        "approve-all",
    ]);
    assert!(ok, "approve-all failed:\n{out}");
    let (ok, out) = run(&["project", "review", project.to_str().unwrap(), "promote"]);
    assert!(ok, "promote failed:\n{out}");
    assert!(out.contains("promoted"));

    // translate (echo), export
    let (ok, out) = run(&[
        "project",
        "translate",
        project.to_str().unwrap(),
        "--provider",
        "echo",
    ]);
    assert!(ok, "translate failed:\n{out}");
    assert!(out.contains("Completed"));
    let (ok, out) = run(&["project", "export", project.to_str().unwrap()]);
    assert!(ok, "export failed:\n{out}");
    assert!(out.contains("exported docx"));

    // status: Exported
    let (ok, out) = run(&[
        "project",
        "status",
        project.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(ok);
    let snapshot: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(snapshot["status"], "exported");
    assert_eq!(snapshot["next_action"], "none");
    assert!(snapshot["canon"]["characters"].as_u64().unwrap() > 0);
    assert_eq!(snapshot["translation"]["completed_chapters"], 3);

    // history has the full lifecycle
    let (ok, out) = run(&[
        "project",
        "history",
        project.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert!(ok);
    let events: serde_json::Value = serde_json::from_str(&out).unwrap();
    let names: Vec<&str> = events
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["event"].as_str().unwrap())
        .collect();
    for expected in [
        "project_created",
        "source_imported",
        "analysis_completed",
        "advanced_analysis_completed",
        "canon_promoted",
        "translation_completed",
        "export_completed",
    ] {
        assert!(
            names.contains(&expected),
            "history missing {expected}: {names:?}"
        );
    }

    // Reopen after close: status still coherent.
    let (ok, out) = run(&["project", "progress", project.to_str().unwrap()]);
    assert!(ok, "progress after reopen failed:\n{out}");
    assert!(out.contains("Completed"));
}

#[test]
fn project_pause_resume_via_max_chapters() {
    let root = temp_dir("pause");
    let book = root.join("book.md");
    write_book(&book);
    let project = root.join("proj");

    for args in [
        vec!["project", "create", project.to_str().unwrap()],
        vec![
            "project",
            "import",
            project.to_str().unwrap(),
            book.to_str().unwrap(),
        ],
        vec!["project", "analyze", project.to_str().unwrap()],
    ] {
        let (ok, out) = run(&args);
        assert!(ok, "step failed: {out}");
    }
    let (ok, out) = run(&[
        "project",
        "review",
        project.to_str().unwrap(),
        "approve-all",
    ]);
    assert!(ok, "{out}");
    let (ok, out) = run(&["project", "review", project.to_str().unwrap(), "promote"]);
    assert!(ok, "{out}");

    // One chapter per run → Paused; then resume → Completed.
    let (ok, out) = run(&[
        "project",
        "translate",
        project.to_str().unwrap(),
        "--provider",
        "echo",
        "--max-chapters",
        "1",
    ]);
    assert!(ok, "{out}");
    assert!(out.contains("Paused"), "expected pause state:\n{out}");

    let (ok, out) = run(&[
        "project",
        "resume",
        project.to_str().unwrap(),
        "--provider",
        "echo",
    ]);
    assert!(ok, "{out}");
    assert!(
        out.contains("Completed"),
        "expected completion after resume:\n{out}"
    );
}

#[test]
fn offline_browser_edits_reach_persisted_preview_without_overwriting_newer_work() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("book.md");
    write_book(&book);
    let project = dir.path().join("project");
    let other = dir.path().join("other");
    let studio = dir.path().join("studio.html");
    let patch = dir.path().join("edit.json");
    let p = project.to_str().unwrap();
    let o = other.to_str().unwrap();
    let s = studio.to_str().unwrap();
    let e = patch.to_str().unwrap();
    for target in [p, o] {
        for args in [
            vec!["project", "create", target],
            vec!["project", "import", target, book.to_str().unwrap()],
            vec!["project", "analyze", target],
            vec!["project", "translate", target, "--provider", "echo"],
        ] {
            let (ok, out) = run(&args);
            assert!(ok, "{args:?} {out}");
        }
    }

    let history_path = project.join("history/history.json");
    let history = || std::fs::read(&history_path).unwrap();
    let before = history();
    let (ok, out) = run(&["project", "editor-html", p, "1", s]);
    assert!(ok, "offline editor must be generated: {out}");
    assert_eq!(history(), before, "capturing a draft must be read-only");
    let html = std::fs::read_to_string(&studio).unwrap();
    assert!(html.contains("lang=\"fa\" dir=\"rtl\""));
    assert!(html.contains("default-src 'none'"));
    assert!(html.contains("connect-src 'none'"));
    assert!(html.contains(r#"<html lang="fa" dir="rtl" translate="no">"#));
    assert!(html.contains(r#"<meta name="google" content="notranslate">"#));
    for field in [r#"id="draft""#, r#"id="find-text""#] {
        let control = html.lines().find(|line| line.contains(field)).unwrap();
        for hint in [
            r#"autocomplete="off""#,
            r#"autocapitalize="off""#,
            r#"autocorrect="off""#,
            r#"spellcheck="false""#,
            r#"writingsuggestions="false""#,
        ] {
            assert!(control.contains(hint), "missing {hint} for {field}");
        }
    }
    assert!(html.contains("Shirin walked into the garden"));
    assert!(!html.contains("<script src="));

    let snapshot = editor_snapshot(&html);
    let english_path = dir.path().join("studio-en.html");
    let (ok, out) = run(&[
        "project",
        "editor-html",
        p,
        "1",
        english_path.to_str().unwrap(),
        "--ui-language",
        "en",
    ]);
    assert!(ok, "English browser editor must generate: {out}");
    let english = std::fs::read_to_string(&english_path).unwrap();
    assert!(english.contains(r#"<html lang="en" dir="ltr" translate="no">"#));
    assert!(english.contains(r#"<textarea id="draft" lang="fa" dir="rtl""#));
    assert!(english.contains("Download chapter edits"));
    assert!(english.contains("connect-src 'none'"));
    assert_eq!(editor_snapshot(&english), snapshot);
    assert_eq!(
        history(),
        before,
        "changing language must not save a revision"
    );
    let invalid_path = dir.path().join("studio-invalid.html");
    assert!(
        !run(&[
            "project",
            "editor-html",
            p,
            "1",
            invalid_path.to_str().unwrap(),
            "--ui-language",
            "invalid",
        ])
        .0
    );
    assert!(!invalid_path.exists());
    let entry = &snapshot["paragraphs"][0];
    let updated = "شیرین می‌رود؛ نامه: editor@example.invalid";
    let edit = serde_json::json!({
        "version": 1,
        "project_id": snapshot["project_id"],
        "chapter_index": snapshot["chapter_index"],
        "paragraph_id": entry["paragraph_id"],
        "basis": entry["basis"],
        "new_text": updated,
    });
    let write_edit = |value: &serde_json::Value| {
        std::fs::write(&patch, value.to_string()).unwrap();
    };
    for (field, invalid) in [
        ("version", serde_json::json!(2)),
        ("new_text", serde_json::json!("   ")),
        ("new_text", serde_json::json!("text\u{0001}")),
        ("new_text", serde_json::json!("x".repeat(262_145))),
        ("chapter_index", serde_json::json!(42)),
        ("path", serde_json::json!("not part of the schema")),
    ] {
        let mut bad = edit.clone();
        bad[field] = invalid;
        write_edit(&bad);
        let (ok, out) = run(&["project", "editor-apply", p, e]);
        assert!(!ok && !out.contains(updated));
        assert_eq!(history(), before, "invalid edits must not append history");
    }
    write_edit(&edit);
    let other_history = other.join("history/history.json");
    let other_before = std::fs::read(&other_history).unwrap();
    let (ok, out) = run(&["project", "editor-apply", o, e]);
    assert!(!ok && !out.contains(updated));
    assert_eq!(std::fs::read(&other_history).unwrap(), other_before);

    let (ok, out) = run(&["project", "editor-apply", p, e]);
    assert!(ok && !out.contains(updated), "{out}");
    let after = history();
    assert_ne!(before, after);
    let (ok, out) = run(&["project", "editor-apply", p, e]);
    assert!(!ok && !out.contains(updated));
    assert_eq!(history(), after, "stale edits must not append history");
    let (ok, out) = run(&["project", "preview-html", p]);
    assert!(ok && out.contains("شیرین می‌رود؛"), "{out}");
    assert!(out.contains("editor@example.invalid"));
    let (ok, out) = run(&["project", "export", p, "--export-format", "docx"]);
    assert!(ok && out.contains("exported docx"), "{out}");
    let artifact = std::fs::read_dir(project.join("exports"))
        .unwrap()
        .filter_map(|entry| entry.ok().map(|file| file.path()))
        .find(|path| path.extension().and_then(|ext| ext.to_str()) == Some("docx"))
        .expect("generated DOCX");
    let reimported = document_engine::ingest_file(&artifact).unwrap();
    assert!(reimported.chapters.iter().any(|chapter| {
        chapter.content.contains("شیرین می‌رود؛")
            && chapter.content.contains("editor@example.invalid")
    }));
    let (ok, _) = run(&["project", "editor-html", p, "1", s]);
    assert!(!ok, "existing private editor file must not be overwritten");
    assert_eq!(std::fs::read_to_string(studio).unwrap(), html);

    let refreshed = dir.path().join("refreshed.html");
    let (ok, out) = run(&[
        "project",
        "editor-html",
        p,
        "1",
        refreshed.to_str().unwrap(),
    ]);
    assert!(ok, "{out}");
    let refreshed = editor_snapshot(&std::fs::read_to_string(refreshed).unwrap());
    assert_eq!(refreshed["paragraphs"][0]["translated"], updated);
    assert_eq!(
        refreshed["paragraphs"][0]["paragraph_id"],
        entry["paragraph_id"]
    );
    assert_eq!(
        refreshed["paragraphs"][1]["basis"],
        snapshot["paragraphs"][1]["basis"]
    );
    let mut revert = edit.clone();
    revert["basis"] = refreshed["paragraphs"][0]["basis"].clone();
    revert["new_text"] = entry["translated"].clone();
    write_edit(&revert);
    let (ok, out) = run(&["project", "editor-apply", p, e]);
    assert!(ok, "{out}");
    let after_revert = history();
    write_edit(&edit);
    let (ok, _) = run(&["project", "editor-apply", p, e]);
    assert!(
        !ok,
        "an older draft is stale even when the words were restored"
    );
    assert_eq!(history(), after_revert);
}

fn editor_snapshot(html: &str) -> serde_json::Value {
    let encoded = html
        .split_once("<script id=\"snapshot\" type=\"application/json\">")
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    serde_json::from_str(encoded).unwrap()
}

#[test]
fn offline_browser_chapter_bundle_rejects_stale_entries_before_saving_any() {
    let dir = tempfile::tempdir().unwrap();
    let book = dir.path().join("book.md");
    write_book(&book);
    let project = dir.path().join("project");
    let patch = dir.path().join("edits.json");
    let p = project.to_str().unwrap();
    let e = patch.to_str().unwrap();
    for args in [
        vec!["project", "create", p],
        vec!["project", "import", p, book.to_str().unwrap()],
        vec!["project", "analyze", p],
        vec!["project", "translate", p, "--provider", "echo"],
    ] {
        let (ok, out) = run(&args);
        assert!(ok, "{out}");
    }
    let fresh = |name| {
        let path = dir.path().join(name);
        let (ok, out) = run(&["project", "editor-html", p, "1", path.to_str().unwrap()]);
        assert!(ok, "{out}");
        editor_snapshot(&std::fs::read_to_string(path).unwrap())
    };
    let old = fresh("old.html");
    let item = |version: &serde_json::Value, index: usize, text: &str| {
        let para = &version["paragraphs"][index];
        serde_json::json!({"paragraph_id":para["paragraph_id"],"basis":para["basis"],"new_text":text})
    };
    let bundle = |version: &serde_json::Value, edits| {
        serde_json::json!({
            "version":2,"project_id":version["project_id"],"chapter_index":version["chapter_index"],"edits":edits
        })
    };
    let changes = |snapshot: &serde_json::Value| {
        vec![
            item(snapshot, 0, "شیرین به دیدن باغ می‌رود."),
            item(snapshot, 1, "فرهاد نامه‌ای می‌فرستد."),
        ]
    };
    let apply = |value: &serde_json::Value| {
        std::fs::write(&patch, value.to_string()).unwrap();
        run(&["project", "editor-apply", p, e])
    };
    let old_change = item(&old, 1, "تغییر هم‌زمان در بند دوم.");
    let (ok, out) = apply(&serde_json::json!({
        "version":1,"project_id":old["project_id"],"chapter_index":old["chapter_index"],
        "paragraph_id":old_change["paragraph_id"],"basis":old_change["basis"],"new_text":old_change["new_text"]
    }));
    assert!(ok, "old single-paragraph packet must remain usable: {out}");
    let history_path = project.join("history/history.json");
    let before = std::fs::read(&history_path).unwrap();
    let (ok, _) = apply(&bundle(&old, changes(&old)));
    assert!(!ok, "stale bundle must fail");
    assert_eq!(std::fs::read(&history_path).unwrap(), before);
    let current = fresh("current.html");
    assert_eq!(
        current["paragraphs"][0]["translated"],
        old["paragraphs"][0]["translated"]
    );
    assert_eq!(
        current["paragraphs"][1]["translated"],
        "تغییر هم‌زمان در بند دوم."
    );

    let repeated = item(&current, 0, "این بند نباید دوبار ذخیره شود.");
    let (ok, _) = apply(&bundle(&current, vec![repeated.clone(), repeated]));
    assert!(!ok);
    assert_eq!(std::fs::read(&history_path).unwrap(), before);

    let corrected = bundle(&current, changes(&current));
    let (ok, out) = apply(&corrected);
    assert!(
        ok && out.contains("2 paragraphs saved"),
        "chapter bundle should apply: {out}"
    );
    let after = std::fs::read(&history_path).unwrap();
    assert_ne!(before, after);
    let final_snapshot = fresh("finished.html");
    assert_eq!(
        final_snapshot["paragraphs"][0]["translated"],
        "شیرین به دیدن باغ می‌رود."
    );
    assert_eq!(
        final_snapshot["paragraphs"][1]["translated"],
        "فرهاد نامه‌ای می‌فرستد."
    );
    assert_eq!(
        final_snapshot["paragraphs"][2]["basis"],
        old["paragraphs"][2]["basis"]
    );
    assert!(!apply(&corrected).0, "replay must be rejected");
    assert_eq!(std::fs::read(&history_path).unwrap(), after);

    let previous_mirror = std::fs::read_dir(project.join("translation/chapters"))
        .unwrap()
        .filter_map(|entry| entry.ok().map(|file| file.path()))
        .find(|path| {
            path.extension().and_then(|ext| ext.to_str()) == Some("txt")
                && std::fs::read_to_string(path).is_ok_and(|text| text.contains("دیدن باغ"))
        })
        .expect("first chapter must have a derived text mirror");
    std::fs::create_dir(previous_mirror.with_extension("tmp")).unwrap();
    let mirror_blocked = bundle(
        &final_snapshot,
        vec![
            item(&final_snapshot, 0, "این دو تغییر با هم ذخیره می‌شوند."),
            item(&final_snapshot, 1, "نسخهٔ اصلی هر دو را دارد."),
        ],
    );
    let (ok, out) = apply(&mirror_blocked);
    assert!(
        ok && out.contains("2 paragraphs saved") && out.contains("derived plain-text copy"),
        "{out}"
    );
    let authoritative = fresh("authoritative.html");
    assert_eq!(
        authoritative["paragraphs"][0]["translated"],
        "این دو تغییر با هم ذخیره می‌شوند."
    );
    assert_eq!(
        authoritative["paragraphs"][1]["translated"],
        "نسخهٔ اصلی هر دو را دارد."
    );
    assert!(!apply(&mirror_blocked).0);
}

#[test]
fn print_book_preview_is_opt_in_and_keeps_saved_project_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.md");
    write_book(&source);
    let project = dir.path().join("project");
    let p = project.to_str().unwrap();
    for args in [
        vec!["project", "create", p],
        vec!["project", "import", p, source.to_str().unwrap()],
        vec!["project", "analyze", p],
        vec!["project", "translate", p, "--provider", "echo"],
    ] {
        let (ok, out) = run(&args);
        assert!(ok, "{out}");
    }
    let history_path = project.join("history/history.json");
    let before = std::fs::read(&history_path).unwrap();
    let (ok, continuous) = run(&[
        "project",
        "preview-html",
        p,
        "--print-profile",
        "large-reading",
    ]);
    assert!(ok, "{continuous}");
    let (ok, explicit) = run(&[
        "project",
        "preview-html",
        p,
        "--chapter-layout",
        "continuous",
        "--print-profile",
        "large-reading",
    ]);
    assert!(
        ok,
        "existing preview must accept an explicit continuous mode: {explicit}"
    );
    assert_eq!(continuous, explicit);

    let (ok, print) = run(&[
        "project",
        "preview-html",
        p,
        "--chapter-layout",
        "print-book",
        "--print-profile",
        "large-reading",
    ]);
    assert!(ok, "{print}");
    assert_eq!(print.matches("data-print-chapter=\"new-page\"").count(), 3);
    assert!(print.contains("<header class=\"print-book-cover\">"));
    assert!(print.contains("counter(page, persian)"));
    assert!(print.contains("@page:first"));
    assert!(!continuous.contains("data-print-chapter=\"new-page\""));
    assert!(print.contains("default-src 'none'"));
    assert!(!print.contains("<script"));
    assert_eq!(std::fs::read(&history_path).unwrap(), before);

    let bad_project = dir.path().join("no-project");
    let missing = bad_project.to_str().unwrap();
    for flags in [
        vec!["--chapter-layout", "print-book"],
        vec!["--chapter-layout", "not-a-layout"],
        vec![
            "--chapter-layout",
            "continuous",
            "--chapter-layout",
            "print-book",
        ],
        vec!["--chapter-layout"],
    ] {
        let mut args = vec!["project", "preview-html", missing];
        args.extend(flags);
        let (ok, out) = run(&args);
        assert!(
            !ok && !out.contains("no project found") && !out.contains("<!doctype html>"),
            "{out}"
        );
    }
}

#[test]
fn offline_editor_review_proves_structure_and_reports_counts_without_any_write() {
    use serde_json::json;
    let d = tempfile::tempdir().unwrap();
    let source = d.path().join("fixture.epub");
    std::fs::write(
        &source,
        include_bytes!("../../crates/project-engine/tests/fixtures/cycle14-inline-edit.epub"),
    )
    .unwrap();
    let project = d.path().join("project");
    let p = project.to_str().unwrap();
    for argv in [
        vec!["project", "create", p],
        vec!["project", "import", p, source.to_str().unwrap()],
        vec!["project", "analyze", p],
        vec!["project", "translate", p, "--provider", "echo"],
        vec!["project", "export", p, "--export-format", "epub"],
    ] {
        let (ok, text) = run(&argv);
        assert!(ok, "{argv:?}\n{text}");
    }
    let snapshot = d.path().join("snapshot.html");
    assert!(run(&["project", "editor-html", p, "1", snapshot.to_str().unwrap()]).0);
    let original = editor_snapshot(&std::fs::read_to_string(&snapshot).unwrap());
    let entry = &original["paragraphs"][0];
    let packet = d.path().join("draft.json");
    let e = packet.to_str().unwrap();
    let mut data = json!({
        "version":1,"project_id":original["project_id"],"chapter_index":0,
        "paragraph_id":entry["paragraph_id"],"basis":entry["basis"],
        "new_text":"محتوای ساختگی بدون نشان‌های منبع",
    });
    let history = std::fs::read(project.join("history/history.json")).unwrap();
    let manifest = std::fs::read(project.join("project.json")).unwrap();
    let exported = std::fs::read(project.join("exports/manuscript.epub")).unwrap();
    let assert_unchanged = || {
        assert_eq!(
            std::fs::read(project.join("history/history.json")).unwrap(),
            history
        );
        assert_eq!(
            std::fs::read(project.join("project.json")).unwrap(),
            manifest
        );
        assert_eq!(
            std::fs::read(project.join("exports/manuscript.epub")).unwrap(),
            exported
        );
    };
    std::fs::write(&packet, serde_json::to_vec(&data).unwrap()).unwrap();
    let (ok, message) = run(&["project", "editor-review", p, e]);
    assert!(!ok && !message.contains("محتوای ساختگی"));
    assert_unchanged();
    let valid = "شیرین به <m2>یادداشت</m2> و <m1>قول قدیمی</m1> فکر می‌کند.";
    data["new_text"] = json!(valid);
    std::fs::write(&packet, serde_json::to_vec(&data).unwrap()).unwrap();
    let (ok, message) = run(&["project", "editor-review", p, e]);
    assert!(ok, "{message}");
    assert!(
        message.contains("Chapter: 1")
            && message.contains("Chapter-title revisions: 0")
            && message.contains("Paragraph revisions: 1")
            && message.contains("Paragraph layout changes: 0")
            && message.contains("nothing saved")
    );
    assert!(!message.contains(valid));
    assert_unchanged();
    assert!(run(&["project", "editor-apply", p, e]).0);
    assert_ne!(
        std::fs::read(project.join("history/history.json")).unwrap(),
        history
    );
    let (ok, message) = run(&["project", "editor-review", p, e]);
    assert!(!ok && !message.contains(valid));
}

#[test]
fn private_browser_workspace_captures_the_book_read_only_and_refuses_existing_paths() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("book.md");
    write_book(&source);
    let source_before = std::fs::read(&source).unwrap();
    let source_path = source.to_str().unwrap();
    let project = dir.path().join("project");
    let p = project.to_str().unwrap();
    let output = dir.path().join("browser-workspace");
    let o = output.to_str().unwrap();
    for args in [
        vec![
            "project",
            "create",
            p,
            "--name",
            "Book <side> & __CHAPTER_LINKS__",
        ],
        vec!["project", "import", p, source_path],
        vec!["project", "analyze", p],
    ] {
        let (ok, log) = run(&args);
        assert!(ok, "{args:?}: {log}");
    }
    assert!(!run(&["project", "workspace-html", p, o]).0);
    assert!(
        !output.exists(),
        "an incomplete translation must not create output"
    );
    assert!(run(&["project", "translate", p, "--provider", "echo"]).0);
    let history = project.join("history/history.json");
    let history_before = std::fs::read(&history).unwrap();
    let (ok, log) = run(&["project", "workspace-html", p, o]);
    assert!(ok, "{log}");
    let index = std::fs::read_to_string(output.join("index.html")).unwrap();
    assert!(index.contains("Book &lt;side&gt; &amp; __CHAPTER_LINKS__"));
    assert!(!index.contains("Book <side>"));
    assert!(index.contains("connect-src 'none'"));
    assert!(!index.contains("<script"));
    for chapter in 1..=3 {
        let anchor = format!("chapter-{chapter:03}");
        let file = format!("{anchor}.html");
        assert!(
            index.contains(&format!(
                r#"id="{anchor}" href="{file}"><bdi dir="auto">Chapter {chapter}</bdi></a>"#
            )),
            "chapter {chapter} must be a focusable return target in the index"
        );
        let page = std::fs::read_to_string(output.join(file)).unwrap();
        assert!(
            page.contains(&format!(r#"href="index.html#{anchor}">All chapters"#)),
            "chapter {chapter} must return to its own index entry"
        );
        assert!(page.contains(r#"<html lang="en" dir="ltr""#));
        assert_eq!(editor_snapshot(&page)["chapter_index"], chapter - 1);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            output.metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            output
                .join("index.html")
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    assert!(!run(&["project", "workspace-html", p, o]).0);
    assert_eq!(
        std::fs::read_to_string(output.join("index.html")).unwrap(),
        index
    );
    assert_eq!(std::fs::read(&history).unwrap(), history_before);
    assert_eq!(std::fs::read(&source).unwrap(), source_before);
}
