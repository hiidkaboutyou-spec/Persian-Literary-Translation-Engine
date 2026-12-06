use project_engine::application::{ApplicationService, VecEventSink};
use std::path::Path;
use std::process::{Command, Output};

fn preview(project: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_literary-engine"))
        .args(["project", "preview-html"])
        .arg(project)
        .args(args)
        .env_remove("OPENAI_API_KEY")
        .output()
        .unwrap()
}

fn run(project: &Path, operation: &str, args: &[&str]) {
    let output = Command::new(env!("CARGO_BIN_EXE_literary-engine"))
        .args(["project", operation])
        .arg(project)
        .args(args)
        .env_remove("OPENAI_API_KEY")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{operation}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn as_html(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn print_options_preview_persisted_edits_without_changing_project_state() {
    const ORIGINAL: &str = "Mina walked into the garden.";
    const EDITED: &str = "مینا به باغ می‌رود و برای editor@example.org نامه می‌نویسد.";
    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path().join("short.md");
    std::fs::write(&source, format!("# Chapter 1\n\n{ORIGINAL}\n")).unwrap();
    let root = fixture.path().join("project");
    run(&root, "create", &["--source", source.to_str().unwrap()]);
    run(&root, "analyze", &[]);
    run(&root, "translate", &["--provider", "echo"]);
    let service = ApplicationService;
    let project = ApplicationService::open_project(&root).unwrap();
    let chapter = service.get_translated_chapter(&project, 0).unwrap();
    let line = chapter
        .paragraphs
        .iter()
        .find(|line| line.source == ORIGINAL)
        .unwrap();
    service
        .apply_manual_translation_edit(
            &project,
            0,
            &line.paragraph_id,
            EDITED,
            None,
            &mut VecEventSink::new(),
        )
        .unwrap();

    let manifest = std::fs::read(root.join("project.json")).unwrap();
    let history = service.history(&project).unwrap().len();
    let default = as_html(preview(&root, &[]));
    assert!(!default.contains("@page"));
    let body = default.split_once("</head>").unwrap().1;
    assert!(body.contains("به باغ می‌رود"));
    assert!(body.contains("editor@example.org"));
    assert!(!body.contains(ORIGINAL));
    for (profile, size) in [
        ("compact-paperback", "148mm 210mm"),
        ("large-reading", "176mm 250mm"),
    ] {
        let html = as_html(preview(&root, &["--print-profile", profile]));
        assert!(html.contains(&format!("@page {{ size: {size};")));
        assert_eq!(html.split_once("</head>").unwrap().1, body);
    }
    let font_only = as_html(preview(&root, &["--font-profile", "vazirmatn"]));
    assert!(!font_only.contains("@page"));
    assert_eq!(font_only.matches("data:font/woff2;base64,").count(), 2);
    assert_eq!(font_only.split_once("</head>").unwrap().1, body);
    assert_eq!(
        as_html(preview(&root, &["--font-profile", "system"])),
        default,
    );
    let font_and_paper = as_html(preview(
        &root,
        &[
            "--font-profile",
            "vazirmatn",
            "--print-profile",
            "large-reading",
        ],
    ));
    assert!(font_and_paper.contains("@page { size: 176mm 250mm;"));
    assert_eq!(font_and_paper.split_once("</head>").unwrap().1, body);
    assert_eq!(font_and_paper.matches("data:font/woff2;base64,").count(), 2);
    assert_eq!(
        as_html(preview(
            &root,
            &[
                "--print-profile",
                "large-reading",
                "--font-profile",
                "vazirmatn"
            ],
        )),
        font_and_paper,
    );
    for profile in ["compact-paperback", "large-reading"] {
        let base_flags = ["--chapter-layout", "print-book", "--print-profile", profile];
        let system_print = as_html(preview(&root, &base_flags));
        let with_font_flags = [
            "--font-profile",
            "vazirmatn",
            "--print-profile",
            profile,
            "--chapter-layout",
            "print-book",
        ];
        let print_book_with_font = as_html(preview(&root, &with_font_flags));
        assert_eq!(
            system_print.split_once("</head>").unwrap().1,
            print_book_with_font.split_once("</head>").unwrap().1,
        );
        assert!(print_book_with_font.contains("print-book-cover"));
        assert!(print_book_with_font.contains("counter(page, persian)"));
        assert!(print_book_with_font.contains("font-src data:;"));
        assert_eq!(
            print_book_with_font
                .matches("data:font/woff2;base64,")
                .count(),
            2
        );
    }
    for profile in ["compact-paperback", "large-reading"] {
        let opts = ["--print-profile", profile, "--chapter-layout", "print-book"];
        let baseline = as_html(preview(&root, &opts));
        let with_default = [opts.as_slice(), &["--paragraph-style", "spaced"]].concat();
        assert_eq!(as_html(preview(&root, &with_default)), baseline);
        let with_indent = [opts.as_slice(), &["--paragraph-style", "first-line"]].concat();
        let styled = as_html(preview(&root, &with_indent));
        assert!(styled.contains("text-indent: 1.25em"));
        assert_eq!(
            styled.split_once("</head>").unwrap().1,
            baseline.split_once("</head>").unwrap().1
        );
    }
    let b5 = [
        "--print-profile",
        "large-reading",
        "--chapter-layout",
        "print-book",
    ];
    let ordinary = as_html(preview(&root, &b5));
    let tighter = [b5.as_slice(), &["--print-text", "tighter-b5"]].concat();
    let tighter = as_html(preview(&root, &tighter));
    assert_eq!(
        tighter.replacen("\n@media print { body { line-height: 1.76; } }\n", "", 1),
        ordinary
    );
    let invalid_path = fixture.path().join("invalid-spacing.html");
    for mut args in [
        vec!["--print-text", "tighter-b5"],
        vec![
            "--print-profile",
            "compact-paperback",
            "--print-text",
            "tighter-b5",
        ],
    ] {
        args.extend(["--output", invalid_path.to_str().unwrap()]);
        let wrong = preview(&root, &args);
        assert!(!wrong.status.success() && wrong.stdout.is_empty());
        assert!(String::from_utf8_lossy(&wrong.stderr)
            .contains("requires --print-profile large-reading"));
        assert!(!invalid_path.exists());
    }
    let destination = fixture.path().join("private book.HTML");
    let file_options = [
        "--output",
        destination.to_str().unwrap(),
        "--font-profile",
        "vazirmatn",
        "--print-profile",
        "large-reading",
        "--chapter-layout",
        "print-book",
        "--paragraph-style",
        "first-line",
    ];
    let expected_html = as_html(preview(&root, &file_options[2..]));
    let created = preview(&root, &file_options);
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    assert!(created.stdout.is_empty() && created.stderr.is_empty());
    assert_eq!(
        std::fs::read(&destination).unwrap(),
        expected_html.as_bytes()
    );
    let refused = preview(&root, &file_options);
    assert!(!refused.status.success() && refused.stdout.is_empty());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("without overwriting"));
    assert_eq!(
        std::fs::read(&destination).unwrap(),
        expected_html.as_bytes()
    );

    let no_parent = fixture.path().join("not-created/book.html");
    let refused = preview(&root, &["--output", no_parent.to_str().unwrap()]);
    assert!(!refused.status.success() && refused.stdout.is_empty());
    assert!(!no_parent.parent().unwrap().exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::{symlink, PermissionsExt};

        let mode = std::fs::metadata(&destination)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o077,
            0,
            "private output must not grant group or other access"
        );
        let target = fixture.path().join("outside.html");
        let link = fixture.path().join("link.html");
        symlink(&target, &link).unwrap();
        let refused = preview(&root, &["--output", link.to_str().unwrap()]);
        assert!(!refused.status.success() && refused.stdout.is_empty());
        assert!(!target.exists());
        assert_eq!(std::fs::read_link(link).unwrap(), target);
    }

    assert_eq!(as_html(preview(&root, &[])), default);
    assert_eq!(std::fs::read(root.join("project.json")).unwrap(), manifest);
    assert_eq!(service.history(&project).unwrap().len(), history);
}

#[test]
fn invalid_options_fail_before_opening_a_project_or_writing_any_html() {
    let fixture = tempfile::tempdir().unwrap();
    let missing = fixture.path().join("missing");
    for options in [
        &["--print-profile", "custom"][..],
        &["--print-profile"][..],
        &[
            "--print-profile",
            "large-reading",
            "--print-profile",
            "compact-paperback",
        ][..],
        &["--font-profile", "remote-font"][..],
        &["--font-profile"][..],
        &["--font-profile", "system", "--font-profile", "vazirmatn"][..],
        &[
            "--chapter-layout",
            "print-book",
            "--font-profile",
            "vazirmatn",
        ][..],
        &["--paragraph-style", "first-line"][..],
        &["--paragraph-style", "not-a-style"][..],
        &["--paragraph-style"][..],
        &[
            "--paragraph-style",
            "spaced",
            "--paragraph-style",
            "first-line",
        ][..],
        &["--output"][..],
        &["--output", "output.html", "--output", "second.html"][..],
        &["--output", "book.pdf"][..],
        &["--unknown-option"][..],
    ] {
        let output = preview(&missing, options);
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(
            stderr.contains("usage:")
                || stderr.contains("unknown print profile")
                || stderr.contains("unknown font profile")
                || stderr.contains("unknown paragraph style")
                || stderr.contains("preview output must end in .html"),
            "{stderr}"
        );
        assert!(!stderr.contains("no project found"), "{stderr}");
    }
}
