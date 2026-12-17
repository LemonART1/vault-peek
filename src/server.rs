use std::{
    fs::{self, File, OpenOptions},
    io::{self, Cursor, Read, Seek, SeekFrom, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::{
    audio,
    cache::ThumbnailCache,
    demo,
    error::{AppError, AppResult, guard, io_error},
    files::{self, FileEntry, FileKind},
    font,
    image_view::{self, Pixels},
    model, text, window,
};

#[derive(Default)]
pub struct Options {
    pub path: Option<PathBuf>,
    /// Further files named on the command line, added to the list after `path`.
    pub more: Vec<PathBuf>,
    pub serve_only: bool,
    pub demo: bool,
}

#[derive(Serialize, Deserialize)]
struct Instance {
    port: u16,
    token: String,
}

#[derive(Default, Serialize)]
struct Catalog {
    generation: u64,
    files: Vec<FileEntry>,
    selected: Option<usize>,
    truncated: bool,
    error: Option<&'static str>,
    demo: bool,
    dropped: bool,
}

struct State {
    instance: Instance,
    catalog: Mutex<Catalog>,
    folder: PathBuf,
    cache: ThumbnailCache,
    waveforms: Mutex<std::collections::VecDeque<(String, Value)>>,
    dialog: Mutex<()>,
    drop_folder: Mutex<Option<PathBuf>>,
    last_seen: Mutex<Instant>,
    stopping: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Catalog {
    fn load(path: &Path) -> AppResult<Self> {
        let path = path
            .canonicalize()
            .map_err(|e| io_error("file_not_found", e))?;
        let folder = if path.is_dir() {
            &path
        } else {
            path.parent()
                .ok_or_else(|| AppError::new("folder_not_found"))?
        };
        let listing = files::scan_folder(folder, files::MAX_FILES);
        let (mut entries, truncated) = match listing {
            Ok(listing) => (listing.entries, listing.truncated),
            Err(error) if path.is_file() && error.code == "folder_forbidden" => (Vec::new(), false),
            Err(error) => return Err(error),
        };
        let selected = if path.is_file() {
            let entry = files::entry_for_file(&path)?;
            Some(
                entries
                    .iter()
                    .position(|item| item.path == entry.path)
                    .unwrap_or_else(|| {
                        entries.push(entry);
                        entries.len() - 1
                    }),
            )
        } else if entries.is_empty() {
            None
        } else {
            Some(0)
        };
        Ok(Self {
            files: entries,
            selected,
            truncated,
            ..Self::default()
        })
    }
}

impl State {
    fn open(&self, path: &Path) -> AppResult<()> {
        let mut next = Catalog::load(path)?;
        let mut current = lock(&self.catalog);
        next.generation = current.generation + 1;
        *current = next;
        Ok(())
    }

    /// Adds files or folders to the current list and selects the first new one.
    fn add(&self, paths: &[PathBuf]) -> AppResult<()> {
        let mut found = Vec::new();
        for path in paths {
            let path = path
                .canonicalize()
                .map_err(|e| io_error("file_not_found", e))?;
            if path.is_dir() {
                found.extend(files::scan_folder(&path, files::MAX_FILES)?.entries);
            } else {
                found.push(files::entry_for_file(&path)?);
            }
        }
        let mut catalog = lock(&self.catalog);
        if catalog.demo || catalog.error.is_some() {
            *catalog = Catalog {
                generation: catalog.generation,
                ..Catalog::default()
            };
        }
        let mut first = None;
        for entry in found {
            let index = match catalog
                .files
                .iter()
                .position(|item| item.path == entry.path)
            {
                Some(index) => index,
                None if catalog.files.len() >= files::MAX_FILES => {
                    catalog.truncated = true;
                    continue;
                }
                None => {
                    catalog.files.push(entry);
                    catalog.files.len() - 1
                }
            };
            first.get_or_insert(index);
        }
        catalog.selected = first.or(catalog.selected);
        catalog.generation += 1;
        Ok(())
    }

    fn remove(&self, index: usize) {
        let mut catalog = lock(&self.catalog);
        if index < catalog.files.len() {
            catalog.files.remove(index);
            catalog.selected = match catalog.files.len() {
                0 => None,
                len => Some(index.min(len - 1)),
            };
            catalog.generation += 1;
        }
    }

    /// Opens a path from outside: the folder context when nothing is open,
    /// otherwise the file joins the current list.
    fn open_or_add(&self, path: &Path) -> AppResult<()> {
        let empty = {
            let catalog = lock(&self.catalog);
            catalog.files.is_empty() || catalog.demo || catalog.error.is_some()
        };
        if empty {
            self.open(path)
        } else {
            self.add(&[path.to_path_buf()])
        }
    }

    fn lookup(&self, id: &str) -> AppResult<FileEntry> {
        let missing = || AppError::new("file_not_found");
        let (generation, index) = id.split_once('-').ok_or_else(missing)?;
        let generation: u64 = generation.parse().map_err(|_| missing())?;
        let index: usize = index.parse().map_err(|_| missing())?;
        let catalog = lock(&self.catalog);
        if generation != catalog.generation {
            return Err(missing());
        }
        let entry = catalog.files.get(index).ok_or_else(missing)?.clone();
        let path = entry.path_buf();
        if path
            .ancestors()
            .filter(|p| !p.as_os_str().is_empty())
            .any(files::is_reparse_point)
            || path.canonicalize().ok().as_ref() != Some(&path)
        {
            return Err(missing());
        }
        Ok(entry)
    }

    fn language(&self, set: Option<&str>) -> AppResult<Value> {
        let path = self.folder.join("lang.txt");
        if let Some(choice @ ("en" | "ru")) = set {
            fs::write(&path, choice).map_err(|e| io_error("settings_error", e))?;
        }
        let saved = fs::read_to_string(&path).unwrap_or_default();
        Ok(json!({"lang": if saved.trim() == "ru" { "ru" } else { "en" }}))
    }
}

fn random_token() -> io::Result<String> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub fn run(options: Options) -> io::Result<()> {
    let folder = std::env::var_os("LOCALAPPDATA")
        .map_or_else(|| PathBuf::from("."), PathBuf::from)
        .join("VaultPeek");
    let token = random_token()?;
    let folder = if options.serve_only {
        folder.join("sessions").join(random_token()?)
    } else {
        folder
    };
    fs::create_dir_all(&folder)?;
    let record = folder.join("instance.json");
    let _lease = if options.serve_only {
        None
    } else {
        let lease = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(folder.join("instance.lock"))?;
        {
            match lease.try_lock() {
                Ok(()) => Some(lease),
                Err(std::fs::TryLockError::WouldBlock) => {
                    let mut delivered = false;
                    for _ in 0..30 {
                        if let Ok(instance) = fs::read(&record)
                            && let Ok(instance) = serde_json::from_slice(&instance)
                            && forward(&instance, options.path.as_deref()).is_ok()
                        {
                            for extra in &options.more {
                                let _ = forward(&instance, Some(extra));
                            }
                            delivered = true;
                            break;
                        }
                        thread::sleep(Duration::from_millis(100));
                    }
                    if delivered {
                        return Ok(());
                    }
                    lease.try_lock().map_err(io::Error::other)?;
                    Some(lease)
                }
                Err(std::fs::TryLockError::Error(error)) => return Err(error),
            }
        }
    };
    let server = Arc::new(Server::http((Ipv4Addr::LOCALHOST, 0)).map_err(io::Error::other)?);
    let port = server
        .server_addr()
        .to_ip()
        .ok_or_else(|| io::Error::other("No listener address"))?
        .port();
    let state = Arc::new(State {
        catalog: Mutex::default(),
        waveforms: Mutex::default(),
        cache: ThumbnailCache::new(folder.join("thumbs"), 200 * 1024 * 1024),
        dialog: Mutex::default(),
        drop_folder: Mutex::default(),
        folder: folder.clone(),
        last_seen: Mutex::new(Instant::now() + Duration::from_secs(15)),
        stopping: AtomicBool::new(false),
        instance: Instance { port, token },
    });
    let demo_folder = folder.join(format!("demo-{}", random_token()?));
    if options.demo {
        demo::generate(&demo_folder)?;
    }
    let initial = options
        .path
        .as_deref()
        .or_else(|| options.demo.then_some(demo_folder.as_path()));
    if let (Some(first), false) = (initial, options.more.is_empty()) {
        // Several files named explicitly: show exactly those, no folder context.
        let mut all = vec![first.to_path_buf()];
        all.extend(options.more.iter().cloned());
        if let Err(error) = state.add(&all) {
            lock(&state.catalog).error = Some(error.code);
        }
    } else if let Some(path) = initial
        && let Err(error) = state.open(path)
    {
        lock(&state.catalog).error = Some(error.code);
    }
    if options.demo && options.path.is_none() {
        lock(&state.catalog).demo = true;
    }
    if !options.serve_only {
        fs::write(&record, serde_json::to_vec(&state.instance)?)?;
    }
    let url = format!("http://127.0.0.1:{port}/?t={}", state.instance.token);
    if options.serve_only {
        println!("{url}");
        io::stdout().flush()?;
    }
    let mut launch_error = None;
    thread::scope(|scope| {
        for _ in 0..6 {
            let server = Arc::clone(&server);
            let state = Arc::clone(&state);
            scope.spawn(move || {
                while !state.stopping.load(Ordering::Relaxed) {
                    match server.recv_timeout(Duration::from_millis(400)) {
                        Ok(Some(request)) => {
                            let started = state.authenticate(&request).is_ok();
                            handle(request, &state);
                            if started {
                                *lock(&state.last_seen) = Instant::now();
                            }
                        }
                        Ok(None)
                            if !options.serve_only
                                && lock(&state.last_seen).elapsed() > Duration::from_secs(90)
                                && state.dialog.try_lock().is_ok() =>
                        {
                            state.stopping.store(true, Ordering::Relaxed);
                        }
                        Ok(None) => {}
                        Err(_) => break,
                    }
                }
            });
        }
        if !options.serve_only {
            let dropped = Arc::clone(&state);
            let shown = window::run(
                &url,
                &folder.join("webview"),
                &state.stopping,
                move |paths| {
                    if let Err(error) = dropped.add(&paths) {
                        let mut current = lock(&dropped.catalog);
                        current.generation += 1;
                        current.error = Some(error.code);
                    }
                },
            );
            // Without the WebView2 runtime fall back to an Edge app window and
            // let the heartbeat end the session.
            if shown.is_err()
                && let Err(error) = open_window(&url, &folder)
            {
                launch_error = Some(error);
            }
            if shown.is_ok() || launch_error.is_some() {
                state.stopping.store(true, Ordering::Relaxed);
            }
        }
    });
    if !options.serve_only {
        let _ = fs::remove_file(record);
    }
    if let Some(error) = launch_error {
        if options.demo {
            let _ = fs::remove_dir_all(&demo_folder);
        }
        return Err(error);
    }
    if let Some(drop) = lock(&state.drop_folder).take() {
        let _ = fs::remove_dir_all(drop);
    }
    if options.demo {
        let _ = fs::remove_dir_all(demo_folder);
    }
    if options.serve_only {
        let _ = fs::remove_dir_all(folder);
    }
    Ok(())
}

fn forward(instance: &Instance, path: Option<&Path>) -> io::Result<()> {
    if instance.token.len() != 32
        || !instance
            .token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(io::Error::other("Invalid instance record"));
    }
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, instance.port));
    let mut connection = TcpStream::connect_timeout(&address, Duration::from_millis(200))?;
    connection.set_read_timeout(Some(Duration::from_secs(2)))?;
    let body = serde_json::to_string(
        &json!({"path": path.map(|p| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()))}),
    )?;
    write!(
        connection,
        "POST /api/forward HTTP/1.1\r\nHost: {address}\r\nX-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        instance.token,
        body.len()
    )?;
    let mut response = [0; 12];
    connection.read_exact(&mut response)?;
    if &response == b"HTTP/1.1 200" {
        Ok(())
    } else {
        Err(io::Error::other("Forward rejected"))
    }
}

fn open_window(url: &str, folder: &Path) -> io::Result<()> {
    if let Some(edge) = edge_path() {
        Command::new(edge)
            .arg(format!("--app={url}"))
            .arg(format!(
                "--user-data-dir={}",
                folder.join("window").display()
            ))
            .args([
                "--window-size=1200,780",
                "--no-first-run",
                "--no-default-browser-check",
            ])
            .spawn()?;
    } else {
        // The URL is generated locally and has no command shell metacharacters.
        Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()?;
    }
    Ok(())
}

pub fn edge_path() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .map(|path| path.join("msedge.exe"))
        .chain(
            ["ProgramFiles(x86)", "ProgramFiles"]
                .into_iter()
                .filter_map(std::env::var_os)
                .map(|base| PathBuf::from(base).join("Microsoft/Edge/Application/msedge.exe")),
        );
    path.into_iter().find(|path| path.is_file())
}

fn header<'a>(request: &'a Request, name: &str) -> &'a str {
    request
        .headers()
        .iter()
        .find(|header| header.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map_or("", |header| header.value.as_str())
}

fn token_matches(provided: &str, token: &str) -> bool {
    provided.len() == token.len()
        && provided
            .bytes()
            .zip(token.bytes())
            .fold(0, |sum, (a, b)| sum | (a ^ b))
            == 0
}

impl State {
    fn authenticate(&self, request: &Request) -> AppResult<()> {
        let forbidden = || AppError::new("forbidden");
        if header(request, "Host") != format!("127.0.0.1:{}", self.instance.port) {
            return Err(forbidden());
        }
        let (path, query) = request.url().split_once('?').unwrap_or((request.url(), ""));
        let supplied = match request.method() {
            Method::Post => header(request, "X-Token"),
            Method::Get if path.starts_with("/media/") || path.starts_with("/preview/") => {
                query_item(query, "t").unwrap_or("")
            }
            _ => return Ok(()),
        };
        if !token_matches(supplied, &self.instance.token) {
            Err(forbidden())
        } else {
            Ok(())
        }
    }
}

fn query_item<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(key, _)| *key == name)
        .map(|(_, value)| value)
        .next_back()
}

type Body = Box<dyn Read + Send>;

struct Reply {
    body: Body,
    size: usize,
    status: u16,
    kind: &'static str,
    headers: Vec<Header>,
}

impl Reply {
    fn bytes(status: u16, kind: &'static str, data: Vec<u8>) -> Self {
        Self {
            size: data.len(),
            body: Box::new(Cursor::new(data)),
            status,
            kind,
            headers: Vec::new(),
        }
    }

    fn json(status: u16, value: Value) -> Self {
        Self::bytes(
            status,
            "application/json; charset=utf-8",
            value.to_string().into_bytes(),
        )
    }

    fn header(&mut self, name: &str, value: &str) {
        if let Ok(header) = Header::from_bytes(name, value) {
            self.headers.push(header);
        }
    }

    fn respond(mut self, request: Request) {
        self.header("Content-Type", self.kind);
        self.header("Cache-Control", "no-store");
        self.header("X-Content-Type-Options", "nosniff");
        self.header("Referrer-Policy", "no-referrer");
        self.header("Content-Security-Policy", "default-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; font-src 'self' blob:; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'");
        let _ = request.respond(Response::new(
            self.status.into(),
            self.headers,
            self.body,
            Some(self.size),
            None,
        ));
    }
}

fn handle(mut request: Request, state: &State) {
    let response = guard("internal_error", || {
        state.authenticate(&request)?;
        if request.method() == &Method::Post {
            *lock(&state.last_seen) = Instant::now();
            return post(&mut request, state);
        }
        if request.method() != &Method::Get {
            return Err(AppError::new("not_found"));
        }
        let (path, query) = request.url().split_once('?').unwrap_or((request.url(), ""));
        if let Some(id) = path.strip_prefix("/media/") {
            return media(state.lookup(id)?, header(&request, "Range"));
        }
        if let Some(id) = path.strip_prefix("/preview/") {
            return preview(state, state.lookup(id)?, query);
        }
        static_file(path)
    })
    .unwrap_or_else(|error| {
        let status = match error.code {
            "forbidden" => 403,
            "not_found" | "file_not_found" | "unknown_command" => 404,
            "range_invalid" => 416,
            "internal_error" => 500,
            _ => 400,
        };
        Reply::json(status, json!({"error": error.code}))
    });
    response.respond(request);
}

fn static_file(path: &str) -> AppResult<Reply> {
    let (kind, bytes): (&str, &[u8]) = match path {
        "/" | "/index.html" => (
            "text/html; charset=utf-8",
            include_bytes!("../web/index.html"),
        ),
        "/app.css" => ("text/css; charset=utf-8", include_bytes!("../web/app.css")),
        "/app.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/app.js"),
        ),
        "/strings.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/strings.js"),
        ),
        "/icons.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/icons.js"),
        ),
        "/model.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/model.js"),
        ),
        "/vendor/three.module.min.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/vendor/three.module.min.js"),
        ),
        "/vendor/OrbitControls.js" => (
            "text/javascript; charset=utf-8",
            include_bytes!("../web/vendor/OrbitControls.js"),
        ),
        _ => return Err(AppError::new("not_found")),
    };
    Ok(Reply::bytes(200, kind, bytes.to_vec()))
}

fn post(request: &mut Request, state: &State) -> AppResult<Reply> {
    let name = request
        .url()
        .strip_prefix("/api/")
        .ok_or_else(|| AppError::new("unknown_command"))?
        .to_owned();
    if name == "ping" {
        return Ok(Reply::json(200, json!({})));
    }
    if name == "drop" {
        let folder = request.as_reader();
        state.receive_drop(folder)?;
        return Ok(Reply::json(200, json!(*lock(&state.catalog))));
    }
    let mut bytes = Vec::new();
    request
        .as_reader()
        .take(65537)
        .read_to_end(&mut bytes)
        .map_err(|_| AppError::new("invalid_request"))?;
    if bytes.len() > 65536 {
        return Err(AppError::new("invalid_request"));
    }
    let body: Value = if bytes.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&bytes).map_err(|_| AppError::new("invalid_request"))?
    };
    let value = match name.as_str() {
        "state" => json!(*lock(&state.catalog)),
        "lang" => state.language(body["set"].as_str())?,
        "settings" => {
            let path = state.folder.join("settings.json");
            if let Some(set) = body["set"].as_object() {
                let mut settings = serde_json::Map::new();
                for (key, values) in [
                    ("background", &["dark", "light", "checker", "custom"][..]),
                    ("layout", &["bottom", "left"][..]),
                    ("mode", &["lit", "matcap", "wire", "normals", "uvCheck"][..]),
                ] {
                    if let Some(value) = set
                        .get(key)
                        .and_then(Value::as_str)
                        .filter(|value| values.contains(value))
                    {
                        settings.insert(key.to_owned(), json!(value));
                    }
                }
                if let Some(color) = set.get("color").and_then(Value::as_str)
                    && color.len() == 7
                    && color.starts_with('#')
                    && color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
                {
                    settings.insert("color".to_owned(), json!(color));
                }
                if let Some(rotate) = set.get("rotate").and_then(Value::as_bool) {
                    settings.insert("rotate".to_owned(), json!(rotate));
                }
                fs::write(&path, Value::Object(settings).to_string())
                    .map_err(|e| io_error("settings_error", e))?;
            }
            fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_else(|| json!({}))
        }
        "forward" => {
            if let Some(path) = body["path"].as_str()
                && let Err(error) = state.open_or_add(Path::new(path))
            {
                let mut current = lock(&state.catalog);
                current.generation += 1;
                current.error = Some(error.code);
            }
            json!({})
        }
        "pick-file" | "pick-folder" => {
            let _dialog = lock(&state.dialog);
            let dialog = rfd::FileDialog::new();
            if name == "pick-file" {
                if let Some(paths) = dialog.pick_files() {
                    state.add(&paths)?;
                }
            } else if let Some(path) = dialog.pick_folder() {
                state.open(&path)?;
            }
            json!(*lock(&state.catalog))
        }
        "remove" => {
            if let Some(index) = body["index"].as_u64() {
                state.remove(index as usize);
            }
            json!(*lock(&state.catalog))
        }
        "clear" => {
            let mut catalog = lock(&state.catalog);
            let generation = catalog.generation + 1;
            *catalog = Catalog {
                generation,
                ..Catalog::default()
            };
            json!(*catalog)
        }
        "clear-cache" => {
            state.cache.clear()?;
            json!({})
        }
        "close" => {
            state.stopping.store(true, Ordering::Relaxed);
            json!({})
        }
        "reveal" => {
            let id = body["id"]
                .as_str()
                .ok_or_else(|| AppError::new("invalid_request"))?;
            let entry = state.lookup(id)?;
            Command::new("explorer.exe")
                .arg(format!(
                    "/select,{}",
                    entry.path.trim_start_matches(r"\\?\")
                ))
                .spawn()
                .map_err(|error| io_error("file_unreadable", error))?;
            json!({})
        }
        _ => return Err(AppError::new("unknown_command")),
    };
    Ok(Reply::json(200, value))
}

fn media(entry: FileEntry, range: &str) -> AppResult<Reply> {
    let mut file = File::open(entry.path_buf()).map_err(|e| io_error("file_not_found", e))?;
    let total = file
        .metadata()
        .map_err(|e| io_error("file_unreadable", e))?
        .len();
    let (start, length, status) = media_range(total, range)?;
    file.seek(SeekFrom::Start(start))
        .map_err(|_| AppError::new("range_invalid"))?;
    let kind = match entry.ext.as_str() {
        "png" => "image/png",
        "jpeg" | "jpg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "mp3" => "audio/mpeg",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    };
    let mut reply = Reply {
        size: usize::try_from(length).map_err(|_| AppError::new("range_invalid"))?,
        body: Box::new(file.take(length)),
        status,
        kind,
        headers: Vec::new(),
    };
    reply.header("Accept-Ranges", "bytes");
    if status == 206 {
        reply.header(
            "Content-Range",
            &format!("bytes {start}-{}/{total}", start + length - 1),
        );
    }
    Ok(reply)
}

fn media_range(total: u64, header: &str) -> AppResult<(u64, u64, u16)> {
    let Some(value) = header.strip_prefix("bytes=") else {
        return Ok((0, total, 200));
    };
    let invalid = || AppError::new("range_invalid");
    let (first, last) = value
        .split(',')
        .next()
        .and_then(|part| part.split_once('-'))
        .ok_or_else(invalid)?;
    let (start, end) = if first.is_empty() {
        let suffix = last.parse::<u64>().map_err(|_| invalid())?;
        (total.saturating_sub(suffix), total.saturating_sub(1))
    } else {
        let start = first.parse::<u64>().map_err(|_| invalid())?;
        let end = if last.is_empty() {
            total.saturating_sub(1)
        } else {
            last.parse::<u64>().map_err(|_| invalid())?
        };
        (start, end.min(total.saturating_sub(1)))
    };
    if start >= total || end < start {
        return Err(invalid());
    }
    Ok((start, end - start + 1, 206))
}

fn preview(state: &State, entry: FileEntry, query: &str) -> AppResult<Reply> {
    let path = entry.path_buf();
    let mode = query_item(query, "mode").unwrap_or("");
    let number = |name| {
        query_item(query, name)
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0)
    };
    let value = match entry.kind {
        FileKind::Image if mode == "thumb" => {
            return Ok(Reply::bytes(200, "image/png", state.cache.get(&path)?));
        }
        FileKind::Image => {
            let image = image_view::decode_image(&path, number("mip"), number("face"))?;
            let info = json!({"width": image.width, "height": image.height, "format": image.format,
                "color_space": image.color_space, "bits": image.bits, "dds": image.dds,
                "animated": image.animated, "psd_channels": image.psd_channels});
            if mode == "info" {
                return Ok(Reply::json(200, info));
            }
            let longest = image.width.max(image.height);
            let side = if query_item(query, "full") == Some("1") {
                longest
            } else if mode == "rgba" && longest > 2048 {
                1536
            } else if longest > image_view::LARGE_SIDE {
                image_view::PREVIEW_SIDE
            } else {
                longest
            };
            let (width, height, pixels) = match image.pixels {
                Pixels::Rgba8(data) if longest == side => (image.width, image.height, data),
                Pixels::Rgba8(data) => {
                    image_view::downscale_rgba8(image.width, image.height, &data, side)
                }
                Pixels::Rgba32f(data) => {
                    let (w, h, data) =
                        image_view::downscale_rgba32f(image.width, image.height, &data, side);
                    let ev = query_item(query, "ev")
                        .and_then(|v| v.parse::<f32>().ok())
                        .filter(|v| v.is_finite())
                        .unwrap_or(0.0);
                    (
                        w,
                        h,
                        image_view::tonemap_f32_to_rgba8(&data, ev.clamp(-10.0, 10.0)),
                    )
                }
            };
            if mode == "rgba" {
                let mut reply = Reply::bytes(200, "application/octet-stream", pixels);
                reply.header("X-Width", &width.to_string());
                reply.header("X-Height", &height.to_string());
                reply.header("X-Image-Info", &info.to_string());
                return Ok(reply);
            }
            let mut reply = Reply::bytes(
                200,
                "image/png",
                image_view::encode_png(width, height, &pixels)?,
            );
            reply.header("X-Image-Info", &info.to_string());
            return Ok(reply);
        }
        FileKind::Model => {
            let mesh = model::inspect(&path)?;
            let mut reply = Reply::bytes(200, "application/octet-stream", mesh.to_bytes());
            reply.header("X-Model-Info", &json!(mesh.info()).to_string());
            return Ok(reply);
        }
        FileKind::Audio => {
            let key = crate::cache::key(&path)?;
            let cached = lock(&state.waveforms)
                .iter()
                .find(|(id, _)| *id == key)
                .map(|(_, waveform)| waveform.clone());
            if let Some(cached) = cached {
                cached
            } else {
                let waveform = json!(audio::inspect(&path)?);
                let mut cache = lock(&state.waveforms);
                if cache.len() >= 64 {
                    cache.pop_front();
                }
                cache.push_back((key, waveform.clone()));
                waveform
            }
        }
        FileKind::Font => json!(font::inspect_font(&path)?),
        FileKind::Text => json!(text::read_text_preview(&path)?),
        FileKind::Other => json!(text::read_hex_preview(&path)?),
        FileKind::Unsupported => return Err(AppError::new("unsupported_format")),
    };
    Ok(Reply::json(200, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_mime_and_instance_forwarding() {
        let root = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let original = root.path().join("a.txt");
        let next = root.path().join("b.txt");
        fs::write(&original, "123456").unwrap();
        fs::write(&next, "abcdef").unwrap();
        let server = Server::http((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = server.server_addr().to_ip().unwrap();
        let state = State {
            instance: Instance {
                port: address.port(),
                token: random_token().unwrap(),
            },
            catalog: Mutex::default(),
            waveforms: Mutex::default(),
            folder: root.path().to_path_buf(),
            cache: ThumbnailCache::new(root.path().join("cache"), 1024),
            dialog: Mutex::default(),
            drop_folder: Mutex::default(),
            last_seen: Mutex::new(Instant::now()),
            stopping: AtomicBool::new(false),
        };
        state.open(&original).unwrap();
        thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..5 {
                    handle(
                        server
                            .recv_timeout(Duration::from_secs(5))
                            .unwrap()
                            .unwrap(),
                        &state,
                    );
                }
            });
            let get = |resource: &str, extra: &str, host: &str| {
                let mut socket = TcpStream::connect(address).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                write!(
                    socket,
                    "GET {resource} HTTP/1.1\r\nHost: {host}\r\n{extra}Connection: close\r\n\r\n"
                )
                .unwrap();
                let mut response = String::new();
                socket.read_to_string(&mut response).unwrap();
                response
            };
            let token = &state.instance.token;
            let host = address.to_string();
            let uri = format!("/media/1-0?t={token}");
            let partial = get(&uri, "Range: bytes=1-3\r\n", &host);
            assert!(partial.starts_with("HTTP/1.1 206"), "{partial}");
            assert!(partial.ends_with("\r\n\r\n234"));
            assert!(get("/media/1-0", "", &host).starts_with("HTTP/1.1 403"));
            assert!(
                get(&format!("/media/missing?t={token}"), "", &host).starts_with("HTTP/1.1 404")
            );
            assert!(get(&uri, "", "localhost").starts_with("HTTP/1.1 403"));
            forward(&state.instance, Some(&next)).unwrap();
            assert_eq!(lock(&state.catalog).selected, Some(1));
        });
    }
}

#[cfg(test)]
#[test]
fn translations_have_identical_nonempty_keys() {
    let source = include_str!("../web/strings.js");
    let entries: Value = serde_json::from_str(
        source
            .trim()
            .strip_prefix("export default ")
            .unwrap()
            .strip_suffix(';')
            .unwrap(),
    )
    .unwrap();
    let en = entries["en"].as_object().unwrap();
    let ru = entries["ru"].as_object().unwrap();
    assert_eq!(en.keys().collect::<Vec<_>>(), ru.keys().collect::<Vec<_>>());
    assert!(
        en.values()
            .chain(ru.values())
            .all(|entry| entry.as_str().is_some_and(|value| !value.trim().is_empty()))
    );
}

impl State {
    fn receive_drop(&self, input: &mut dyn Read) -> AppResult<()> {
        let mut active = lock(&self.drop_folder);
        let token = random_token().map_err(|e| io_error("internal_error", e))?;
        let next = self.folder.join(format!("drop-{token}"));
        fs::create_dir(&next).map_err(|e| io_error("file_unreadable", e))?;
        if let Err(error) = self.store_drop(input, &next) {
            let _ = fs::remove_dir_all(&next);
            return Err(error);
        }
        if let Some(previous) = active.replace(next) {
            let _ = fs::remove_dir_all(previous);
        }
        Ok(())
    }

    fn store_drop(&self, input: &mut dyn Read, folder: &Path) -> AppResult<()> {
        const BYTE_LIMIT: u64 = 512 * 1024 * 1024;
        let invalid = || AppError::new("invalid_request");
        let mut short = [0; 4];
        input.read_exact(&mut short).map_err(|_| invalid())?;
        let count = u32::from_le_bytes(short) as usize;
        if !(1..=files::MAX_FILES).contains(&count) {
            return Err(invalid());
        }
        let mut remaining = BYTE_LIMIT;
        let mut first = None;
        for _ in 0..count {
            let mut length = [0; 8];
            input
                .read_exact(&mut short)
                .and_then(|()| input.read_exact(&mut length))
                .map_err(|_| invalid())?;
            let name_size = u32::from_le_bytes(short) as usize;
            let length = u64::from_le_bytes(length);
            if length > remaining || !(1..=1024).contains(&name_size) {
                return Err(AppError::new("preview_limit"));
            }
            let mut name = vec![0; name_size];
            input.read_exact(&mut name).map_err(|_| invalid())?;
            let name = std::str::from_utf8(&name).map_err(|_| invalid())?;
            let stem = name
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end()
                .to_ascii_uppercase();
            let device = matches!(
                stem.as_str(),
                "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$"
            ) || ["COM", "LPT"].iter().any(|prefix| {
                stem.strip_prefix(prefix).is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            });
            if device
                || name.ends_with(['.', ' '])
                || name
                    .chars()
                    .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
            {
                return Err(invalid());
            }
            let target = folder.join(name);
            let mut output = File::options()
                .write(true)
                .create_new(true)
                .open(&target)
                .map_err(|_| invalid())?;
            let written = io::copy(&mut input.take(length), &mut output).map_err(|_| invalid())?;
            if written != length {
                return Err(invalid());
            }
            remaining -= length;
            if first.is_none() {
                first = Some(target);
            }
        }
        let selected = if count == 1 {
            first.as_deref().ok_or_else(invalid)?
        } else {
            folder
        };
        let mut next = Catalog::load(selected)?;
        let mut catalog = lock(&self.catalog);
        next.generation = catalog.generation + 1;
        next.dropped = true;
        *catalog = next;
        Ok(())
    }
}
