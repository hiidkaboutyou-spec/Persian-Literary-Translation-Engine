//! An opt-in private loopback proof for an explicitly bounded chapter range.
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::{Bytes, Incoming},
    header::{HeaderMap, CONTENT_TYPE, HOST, ORIGIN},
    server::conn::http1,
    service::service_fn,
    Method, Request, Response, StatusCode,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use project_engine::application::{
    ApplicationError, ApplicationService, BookEditorLiveChapter, CheckedChapterTitle,
    OfflineBookEditBundle, Project, VecEventSink,
};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
use tokio::{
    net::TcpListener,
    sync::Semaphore,
    time::{timeout, Instant},
};

const MAX_CHAPTERS: usize = 8;
const MAX_REQUEST: usize = 2 * 1024 * 1024;
const MAX_TITLE_REQUEST: usize = 32 * 1024;
const MAX_SNAPSHOT: usize = 8 * 1024 * 1024;
const DEADLINE: Duration = Duration::from_secs(30 * 60);
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; object-src 'none'";
const PAGE: &str = include_str!("browser_probe/index.html");
const SCRIPT: &str = include_str!("browser_probe/editor.js");
const STYLE: &str = include_str!("browser_probe/editor.css");

#[derive(Clone, Copy)]
enum Action {
    Chapter,
    Save,
    SaveTitle,
    Close,
}

impl Action {
    fn body_limit(self) -> usize {
        match self {
            Self::Chapter => 64,
            Self::Close => 2,
            Self::Save => MAX_REQUEST,
            Self::SaveTitle => MAX_TITLE_REQUEST,
        }
    }
}

/// Refuse ordinary directory moves/replacements until the editor is reopened.
/// This check does not defend against a malicious local process concurrently
/// changing directories between OS calls.
struct ProjectRoot {
    canonical: PathBuf,
    #[cfg(unix)]
    directory: std::fs::File,
}

impl ProjectRoot {
    #[cfg(unix)]
    fn capture(path: &Path) -> Result<Self> {
        let canonical = std::fs::canonicalize(path)
            .map_err(|_| "could not resolve the local project directory")?;
        let directory = std::fs::File::open(&canonical)
            .map_err(|_| "could not hold the local project directory")?;
        if !directory.metadata().is_ok_and(|meta| meta.is_dir()) {
            return Err("local project path is not a directory".into());
        }
        Ok(Self {
            canonical,
            directory,
        })
    }

    #[cfg(not(unix))]
    fn capture(_: &Path) -> Result<Self> {
        Err("loopback editor proof needs local directory identity support".into())
    }

    #[cfg(unix)]
    fn still_here(&self) -> bool {
        use std::os::unix::fs::MetadataExt;
        match (
            self.directory.metadata(),
            std::fs::symlink_metadata(&self.canonical),
        ) {
            (Ok(open), Ok(current)) => {
                current.is_dir() && open.dev() == current.dev() && open.ino() == current.ino()
            }
            _ => false,
        }
    }

    #[cfg(not(unix))]
    fn still_here(&self) -> bool {
        false
    }
}

struct Session {
    project: Project,
    root: ProjectRoot,
    closed: AtomicBool,
    operation: Mutex<()>,
    project_id: String,
    chapters: Vec<usize>,
    host: String,
    origin: String,
    token: String,
}

type Result<T> = std::result::Result<T, String>;

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match serve(&ApplicationService, &args) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChapterRequest {
    chapter_index: Option<usize>,
}

#[derive(Serialize)]
struct BrowserSnapshot<'a> {
    #[serde(flatten)]
    snapshot: BookEditorLiveChapter,
    session_chapters: &'a [usize],
}

fn chapter_number(value: &std::ffi::OsStr) -> Result<usize> {
    value
        .to_str()
        .and_then(|value| value.parse::<usize>().ok())
        .and_then(|n| n.checked_sub(1))
        .ok_or_else(|| "chapter must be a positive number".into())
}

fn selected_chapters(start: usize, last: usize) -> Result<Vec<usize>> {
    if !last
        .checked_sub(start)
        .is_some_and(|delta| delta < MAX_CHAPTERS)
    {
        return Err("select an ascending range of at most eight chapters".into());
    }
    Ok((start..=last).collect())
}

fn serve(service: &ApplicationService, args: &[std::ffi::OsString]) -> Result<()> {
    let (dir, start, last) = match args {
        [dir, chapter] => (dir, chapter_number(chapter)?, chapter_number(chapter)?),
        [dir, start, through, last] if through == "--through" => {
            (dir, chapter_number(start)?, chapter_number(last)?)
        }
        _ => return Err(
            "Usage: local-browser-editor-probe <dir> <1-based chapter> [--through <last chapter>]"
                .into(),
        ),
    };
    let chapters = selected_chapters(start, last)?;
    let root = ProjectRoot::capture(Path::new(dir))?;
    let project = ApplicationService::open_project(&root.canonical)
        .map_err(|error| error.code().to_owned())?;
    let mut project_id = None;
    for &index in &chapters {
        let snapshot = service
            .live_book_editor_chapter(&project, index)
            .map_err(|error| error.code().to_owned())?;
        if snapshot.chapter.chapter_index != index
            || project_id
                .as_ref()
                .is_some_and(|id| id != &snapshot.chapter.project_id)
        {
            return Err("saved chapter identity changed; reopen the editor".into());
        }
        if project_id.is_none() {
            project_id = Some(snapshot.chapter.project_id.clone());
        }
        let size = serde_json::to_vec(&BrowserSnapshot {
            snapshot,
            session_chapters: &chapters,
        })
        .map_err(|_| "could not encode an allowed chapter")?;
        if size.len() > MAX_SNAPSHOT {
            return Err("a selected chapter exceeds the browser draft limit".into());
        }
    }
    let project_id = project_id.expect("selected chapter range is nonempty");
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|_| "could not obtain a private session token")?;
    let mut token = String::with_capacity(64);
    for byte in random {
        write!(token, "{byte:02x}").expect("writing to a String cannot fail");
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "could not initialize the loopback editor")?
        .block_on(async {
            let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
                .await
                .map_err(|_| "could not bind a private loopback port")?;
            let host = listener
                .local_addr()
                .map_err(|_| "could not find the loopback port")?
                .to_string();
            let origin = format!("http://{host}");
            println!(
                "Open this private browser link on this computer only. It expires in 30 minutes."
            );
            println!("{origin}/#{token}");
            let session = Arc::new(Session {
                project,
                root,
                closed: AtomicBool::new(false),
                operation: Mutex::new(()),
                project_id,
                chapters,
                host,
                origin,
                token,
            });
            let slots = Arc::new(Semaphore::new(8));
            let expires = Instant::now() + DEADLINE;
            let mut active = tokio::task::JoinSet::new();
            while Instant::now() < expires && !session.closed.load(Ordering::Acquire) {
                while active.try_join_next().is_some() {}
                let next_poll = expires.min(Instant::now() + Duration::from_secs(1));
                let Ok(accepted) = tokio::time::timeout_at(next_poll, listener.accept()).await
                else {
                    continue;
                };
                let (stream, peer) = accepted.map_err(|_| "loopback listener stopped")?;
                if !peer.ip().is_loopback() {
                    continue;
                }
                let Ok(slot) = slots.clone().try_acquire_owned() else {
                    continue;
                };
                let session = session.clone();
                active.spawn(async move {
                    let _slot = slot;
                    let svc = service_fn(move |request| handle(session.clone(), request));
                    let mut http = http1::Builder::new();
                    http.keep_alive(false)
                        .max_headers(32)
                        .max_buf_size(16384)
                        .timer(TokioTimer::new())
                        .header_read_timeout(Duration::from_secs(5));
                    let _ = tokio::time::timeout_at(
                        expires.min(Instant::now() + Duration::from_secs(15)),
                        http.serve_connection(TokioIo::new(stream), svc),
                    )
                    .await;
                });
            }
            // Retire the listener first, then let already-accepted responses
            // finish; no project operation starts after the close is committed.
            drop(listener);
            session.closed.store(true, Ordering::Release);
            while active.join_next().await.is_some() {}
            Ok(())
        })
}

fn one<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

fn response(
    status: StatusCode,
    mime: &'static str,
    body: impl Into<Bytes>,
) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, mime)
        .header("content-security-policy", CSP)
        .header("referrer-policy", "no-referrer")
        .header("cache-control", "no-store")
        .header("x-content-type-options", "nosniff")
        .header("cross-origin-resource-policy", "same-origin")
        .header("cross-origin-opener-policy", "same-origin")
        .body(Full::new(body.into()))
        .expect("all response headers are static")
}

fn err(status: StatusCode, message: &'static str) -> Response<Full<Bytes>> {
    response(status, "text/plain; charset=utf-8", message)
}

async fn handle(
    session: Arc<Session>,
    request: Request<Incoming>,
) -> std::result::Result<Response<Full<Bytes>>, std::convert::Infallible> {
    Ok(route(session, request).await)
}

async fn route(session: Arc<Session>, request: Request<Incoming>) -> Response<Full<Bytes>> {
    let headers = request.headers();
    let uri = request.uri();
    if one(headers, HOST.as_str()) != Some(&session.host)
        || uri.scheme().is_some()
        || uri.authority().is_some()
        || uri.query().is_some()
    {
        return err(StatusCode::NOT_FOUND, "Not found");
    }
    let path = uri.path();
    if request.method() == Method::GET
        && matches!(one(headers, "sec-fetch-site"), Some("none" | "same-origin"))
    {
        return match path {
            "/" => response(StatusCode::OK, "text/html; charset=utf-8", PAGE),
            "/editor.js" => response(StatusCode::OK, "text/javascript; charset=utf-8", SCRIPT),
            "/editor.css" => response(StatusCode::OK, "text/css; charset=utf-8", STYLE),
            _ => err(StatusCode::NOT_FOUND, "Not found"),
        };
    }
    let action = match path {
        "/chapter" => Action::Chapter,
        "/save" => Action::Save,
        "/save-title" => Action::SaveTitle,
        "/close" => Action::Close,
        _ => return err(StatusCode::NOT_FOUND, "Not found"),
    };
    if request.method() != Method::POST
        || one(headers, ORIGIN.as_str()) != Some(&session.origin)
        || one(headers, "sec-fetch-site") != Some("same-origin")
        || one(headers, "x-editor-capability") != Some(&session.token)
        || one(headers, CONTENT_TYPE.as_str()) != Some("application/json")
    {
        return err(StatusCode::NOT_FOUND, "Not found");
    }
    let maximum = action.body_limit();
    let bytes = match timeout(
        Duration::from_secs(5),
        Limited::new(request.into_body(), maximum).collect(),
    )
    .await
    {
        Ok(Ok(body)) => body.to_bytes(),
        Ok(Err(_)) => return err(StatusCode::PAYLOAD_TOO_LARGE, "Invalid request size"),
        Err(_) => return err(StatusCode::REQUEST_TIMEOUT, "Request timed out"),
    };
    if matches!(action, Action::Close) && bytes.as_ref() != b"{}" {
        return err(StatusCode::BAD_REQUEST, "Invalid request");
    }
    match tokio::task::spawn_blocking(move || {
        let Ok(_serialized) = session.operation.lock() else {
            return err(StatusCode::INTERNAL_SERVER_ERROR, "Result unavailable");
        };
        if session.closed.load(Ordering::Acquire) {
            return err(StatusCode::GONE, "Session closed");
        }
        if matches!(action, Action::Close) {
            session.closed.store(true, Ordering::Release);
            return response(
                StatusCode::OK,
                "application/json",
                br#"{"closed":true}"#.as_slice(),
            );
        }
        if !session.root.still_here() {
            session.closed.store(true, Ordering::Release);
            return err(
                StatusCode::GONE,
                "Project directory moved; reopen the editor",
            );
        }
        let service = ApplicationService;
        if matches!(action, Action::Chapter) {
            let Ok(which) = serde_json::from_slice::<ChapterRequest>(&bytes) else {
                return err(StatusCode::BAD_REQUEST, "Invalid chapter request");
            };
            let index = which.chapter_index.unwrap_or(session.chapters[0]);
            if !session.chapters.contains(&index) {
                return err(StatusCode::CONFLICT, "Chapter mismatch");
            }
            let chapter = match service.live_book_editor_chapter(&session.project, index) {
                Ok(chapter)
                    if chapter.chapter.project_id == session.project_id
                        && chapter.chapter.chapter_index == index =>
                {
                    chapter
                }
                _ => return err(StatusCode::CONFLICT, "Chapter unavailable"),
            };
            return match serde_json::to_vec(&BrowserSnapshot {
                snapshot: chapter,
                session_chapters: &session.chapters,
            }) {
                Ok(data) if data.len() <= MAX_SNAPSHOT => {
                    response(StatusCode::OK, "application/json", data)
                }
                _ => err(StatusCode::PAYLOAD_TOO_LARGE, "Chapter unavailable"),
            };
        }
        if matches!(action, Action::SaveTitle) {
            let Ok(title) = serde_json::from_slice::<CheckedChapterTitle>(&bytes) else {
                return err(StatusCode::BAD_REQUEST, "Invalid title");
            };
            if !session.chapters.contains(&title.chapter_index)
                || title.project_id != session.project_id
                || title.reviewer.is_some()
            {
                return err(StatusCode::CONFLICT, "Chapter mismatch");
            }
            let mut sink = VecEventSink::default();
            return match service.apply_checked_chapter_title(&session.project, &title, &mut sink) {
                Ok(count) => response(
                    StatusCode::OK,
                    "application/json",
                    serde_json::json!({"title_revision_count": count}).to_string(),
                ),
                Err(ApplicationError::InvalidProject(_))
                | Err(ApplicationError::EditStructureConflict) => {
                    err(StatusCode::BAD_REQUEST, "Title not accepted")
                }
                Err(ApplicationError::EditConflict) => err(
                    StatusCode::CONFLICT,
                    "Title not saved; check the current chapter",
                ),
                Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "Result unavailable"),
            };
        }
        let Ok(packet) = serde_json::from_slice::<OfflineBookEditBundle>(&bytes) else {
            return err(StatusCode::BAD_REQUEST, "Invalid edit");
        };
        if !session.chapters.contains(&packet.chapter_index)
            || packet.project_id != session.project_id
        {
            return err(StatusCode::CONFLICT, "Chapter mismatch");
        }
        let mut sink = VecEventSink::default();
        match service.apply_offline_book_edit_bundle(&session.project, &packet, &mut sink) {
            Ok(saved) => response(
                StatusCode::OK,
                "application/json",
                serde_json::json!({
                    "saved_paragraphs": saved.revisions.len(),
                    "plain_text_refreshed": saved.plain_text_refreshed
                })
                .to_string(),
            ),
            Err(_) => err(
                StatusCode::CONFLICT,
                "Edit not saved; check the current chapter",
            ),
        }
    })
    .await
    {
        Ok(reply) => reply,
        Err(_) => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Result unavailable; verify the chapter before retrying",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_small_explicit_ascending_range_is_allowed() {
        assert_eq!(selected_chapters(3, 3).unwrap(), [3]);
        assert_eq!(
            selected_chapters(1, 8).unwrap(),
            (1..=8).collect::<Vec<_>>()
        );
        assert!(selected_chapters(1, 9).is_err());
        assert!(selected_chapters(8, 1).is_err());
        assert!(selected_chapters(0, usize::MAX).is_err());
    }
}
