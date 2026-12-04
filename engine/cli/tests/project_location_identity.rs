use std::path::Path;
use std::process::Command;

fn project(cwd: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_literary-engine"))
        .current_dir(cwd)
        .arg("project")
        .args(args)
        .output()
        .unwrap()
}

fn run(cwd: &Path, args: &[&str]) -> String {
    let output = project(cwd, args);
    assert!(
        output.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn editor_identity_survives_relative_paths_and_moving_the_project() {
    let work = tempfile::tempdir().unwrap();
    let root = work.path();
    let source = root.join("original.md");
    std::fs::write(
        &source,
        "# Book Title\n\n## Chapter A\n\nA complete source sentence.\n\nA second sentence.\n",
    )
    .unwrap();
    let absolute = root.join("project");
    let absolute_str = absolute.to_str().unwrap();
    run(root, &["create", absolute_str, "--name", "Identity test"]);
    run(root, &["import", absolute_str, source.to_str().unwrap()]);
    run(root, &["analyze", absolute_str]);
    run(root, &["translate", absolute_str, "--provider", "echo"]);
    run(
        root,
        &["editor-html", absolute_str, "1", "before-edit.html"],
    );
    let html = std::fs::read_to_string(root.join("before-edit.html")).unwrap();
    let data = html
        .split_once("<script id=\"snapshot\" type=\"application/json\">")
        .and_then(|(_, data)| data.split_once("</script>").map(|(data, _)| data))
        .unwrap();
    let snapshot: serde_json::Value = serde_json::from_str(data).unwrap();
    let first = &snapshot["paragraphs"][0];
    let revised = "شیرین دفتر را باز می‌کند.";
    let packet = serde_json::json!({
        "version": 1,
        "project_id": snapshot["project_id"],
        "chapter_index": snapshot["chapter_index"],
        "paragraph_id": first["paragraph_id"],
        "basis": first["basis"],
        "new_text": revised
    });
    std::fs::write(root.join("edit.json"), packet.to_string()).unwrap();
    run(root, &["editor-apply", absolute_str, "edit.json"]);
    run(root, &["editor-html", absolute_str, "1", "baseline.html"]);
    let snapshot = std::fs::read(root.join("baseline.html")).unwrap();

    run(root, &["editor-html", "./project", "1", "relative.html"]);
    assert_eq!(std::fs::read(root.join("relative.html")).unwrap(), snapshot);
    assert!(run(root, &["preview-html", "./project"]).contains(revised));
    // First analysis still uses the original document ID algorithm. Drop
    // the additive manifest field to exercise a legacy project's shape.
    let manifest = absolute.join("project.json");
    let mut legacy: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    let original_id = legacy["analysis"]
        .as_object_mut()
        .unwrap()
        .remove("manuscript_id")
        .unwrap();
    std::fs::write(&manifest, legacy.to_string()).unwrap();
    std::fs::rename(&absolute, root.join("moved")).unwrap();
    assert!(!absolute.exists());

    // A mismatched historical identity must be rejected, not guessed and
    // not used as a path to load another project.
    let evidence = root.join("moved/intelligence/deterministic.json");
    let expected_evidence = std::fs::read(&evidence).unwrap();
    let mut mismatch: serde_json::Value = serde_json::from_slice(&expected_evidence).unwrap();
    mismatch["manuscript_id"] = "doc-0123456789abcdef".into();
    std::fs::write(&evidence, mismatch.to_string()).unwrap();
    let blocked = project(root, &["preview-html", "moved"]);
    assert!(!blocked.status.success() && blocked.stdout.is_empty());
    assert!(String::from_utf8_lossy(&blocked.stderr).contains("legacy analysis does not match"));
    std::fs::write(&evidence, expected_evidence).unwrap();

    run(root, &["editor-html", "moved", "1", "moved.html"]);
    assert_eq!(std::fs::read(root.join("moved.html")).unwrap(), snapshot);
    run(root, &["analyze", "moved"]);
    let reanalyzed: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("moved/project.json")).unwrap()).unwrap();
    assert_eq!(reanalyzed["analysis"]["manuscript_id"], original_id);
    run(root, &["editor-html", "moved", "1", "reanalyzed.html"]);
    assert_eq!(
        std::fs::read(root.join("reanalyzed.html")).unwrap(),
        snapshot
    );
    run(root, &["export", "moved"]);
}
