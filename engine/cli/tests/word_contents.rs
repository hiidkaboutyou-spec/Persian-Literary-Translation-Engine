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
    assert_eq!(std::fs::read(&plain).unwrap(), initial);
    assert_eq!(
        document_engine::load_docx_file(&plain).unwrap().text,
        document_engine::load_docx_file(&outlined).unwrap().text
    );
}
