use std::process::Command;

#[test]
fn word_contents_export_is_opt_in_and_does_not_replace_plain_docx() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.md");
    std::fs::write(
        &source,
        "# فصل اول\n\nمتن داستان نخست.\n\n# فصل دوم\n\nمتن داستان دوم.\n",
    )
    .unwrap();
    let project = dir.path().join("project");
    let pr = project.to_str().unwrap();
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_literary-engine"))
            .arg("project")
            .args(args)
            .output()
            .unwrap()
    };
    for args in [
        vec!["create", pr, "--name", "نمونه"],
        vec!["import", pr, source.to_str().unwrap()],
        vec!["analyze", pr],
        vec!["translate", pr, "--provider", "echo"],
        vec!["export", pr],
    ] {
        let out = cli(&args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let plain = project.join("exports/manuscript.docx");
    let outlined = project.join("exports/manuscript-with-contents.docx");
    let initial = std::fs::read(&plain).unwrap();
    assert!(!outlined.exists());
    let wrong = cli(&["export", pr, "--export-format", "epub", "--word-contents"]);
    assert!(!wrong.status.success());
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("only with DOCX"));
    let out = cli(&["export", pr, "--word-contents"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains(outlined.to_str().unwrap()));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("recovered Word footnotes"));
    assert_eq!(std::fs::read(&plain).unwrap(), initial);
    assert_eq!(
        document_engine::load_docx_file(&plain).unwrap().text,
        document_engine::load_docx_file(&outlined).unwrap().text
    );
}

#[test]
fn cli_discloses_endnote_fallback_but_does_not_warn_for_retained_native_footnote() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("mixed.docx");
    let fixture = include_bytes!(
        "../../crates/project-engine/tests/fixtures/cycle14-mixed-word-stories.docx"
    );
    std::fs::write(&source, fixture).unwrap();
    let project = dir.path().join("project");
    let pr = project.to_str().unwrap();
    let cli = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_literary-engine"))
            .arg("project")
            .args(args)
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        o
    };
    for args in [
        vec!["create", pr, "--name", "Mixed note project"],
        vec!["import", pr, source.to_str().unwrap()],
        vec!["analyze", pr],
        vec!["translate", pr, "--provider", "echo"],
    ] {
        cli(&args);
    }
    let exported = cli(&["export", pr, "--word-contents"]);
    let warnings = String::from_utf8_lossy(&exported.stderr);
    assert!(!warnings.contains("endnotes are plain text"));
    assert!(!warnings.contains("recovered Word footnotes"));
    let native_path = project.join("exports/manuscript-with-contents.docx");
    let native_bytes = std::fs::read(&native_path).unwrap();
    let parsed = document_engine::ingest_file(&native_path).unwrap();
    assert!(parsed
        .translation_units()
        .any(|u| u.original_text == "98. متنِ ثبت‌شدهٔ یادداشتِ پایان کتاب." && u.source.docx_endnote));
    assert!(parsed
        .translation_units()
        .any(|u| u.original_text == "توضیحِ ثبت‌شده. بازگشت" && u.source.docx_footnote));

    let editor = dir.path().join("endnotes.html");
    cli(&["editor-html", pr, "2", editor.to_str().unwrap()]);
    let editor = std::fs::read_to_string(editor).unwrap();
    let snapshot = editor
        .split_once(r#"<script id="snapshot" type="application/json">"#)
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    let snapshot: serde_json::Value = serde_json::from_str(snapshot).unwrap();
    let item = &snapshot["paragraphs"][0];
    let packet = dir.path().join("unverified-ordinal.json");
    let text = "99. متن یادداشت را در نسخهٔ آفلاین ویرایش کردیم.";
    std::fs::write(
        &packet,
        serde_json::to_vec(&serde_json::json!({
            "version":1,"project_id":snapshot["project_id"],"chapter_index":1,
            "paragraph_id":item["paragraph_id"],"basis":item["basis"],"new_text":text,
        }))
        .unwrap(),
    )
    .unwrap();
    cli(&["editor-apply", pr, packet.to_str().unwrap()]);
    let exported = cli(&["export", pr, "--word-contents"]);
    let warnings = String::from_utf8_lossy(&exported.stderr);
    assert!(
        warnings.contains("endnotes are plain text in this Word copy; keep the original Word file")
    );
    assert!(!warnings.contains("recovered Word footnotes"));
    let json = cli(&["status", pr, "--format", "json"]);
    let json: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    let entry = json["exports"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["format"] == "docx" && e["docx_endnotes_as_text"] == true)
        .unwrap();
    assert!(entry.get("docx_footnotes_as_text").is_none());
    let fallback = document_engine::ingest_file(
        project
            .join("exports")
            .join(entry["relative_path"].as_str().unwrap()),
    )
    .unwrap();
    assert!(fallback
        .translation_units()
        .any(|u| u.original_text == text && !u.source.docx_endnote));
    assert!(fallback
        .translation_units()
        .any(|u| u.original_text == "توضیحِ ثبت‌شده. بازگشت" && u.source.docx_footnote));
    assert_eq!(std::fs::read(&native_path).unwrap(), native_bytes);
    assert_eq!(std::fs::read(&source).unwrap(), fixture);
}
