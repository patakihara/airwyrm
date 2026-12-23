//! Auralis, the backend airwyrm signs in to (github.com/patakihara/curly-spoon).
//!
//! The bearer token stays in this module. The app's pages call Auralis through `auralis_request`, and
//! everything that takes only an address (the native engine, an `<audio>`, a cover, the notification) uses a
//! small server on 127.0.0.1 that adds the token: `http://127.0.0.1:<port>/<secret>/api/media/...`. The secret
//! keeps other apps on the device out. An audio address also says what it belongs to: `item` is the ref the
//! play was planned for, and `at` is where in the item the file starts, in seconds.
//!
//! Positions are reported from here, not from the webview, which may sleep while the screen is off. The audio
//! worker tells `Tracker` what it plays, and one task turns that into reports, in order.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures::StreamExt;
use reqwest::{Client, Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};

use crate::audio::AudioEvent;

/// The server a build signs in to unless another is typed in, given at build time.
const DEFAULT_SERVER: Option<&str> = option_env!("AURALIS_SERVER");
const CALLBACK: &str = "auralis://auth/callback";
const REPORT_EVERY: Duration = Duration::from_secs(15);
const MAX_REQUEST_HEAD: usize = 16 * 1024;

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    server: String,
    token: Option<String>,
    username: Option<String>,
    device_id: Option<String>,
    /// A sign-in the browser has not finished. Kept on disk, as the browser may outlive the app.
    pending: Option<Pending>,
    /// The local server's, kept so that addresses in a restored queue still work.
    secret: String,
    port: u16,
}

#[derive(Clone, Serialize, Deserialize)]
struct Pending {
    server: String,
    verifier: String,
    state: String,
}

struct Auralis {
    app: AppHandle,
    file: PathBuf,
    saved: Mutex<Saved>,
    api: Client,
    media: Client,
    tracker: Mutex<Tracker>,
    jobs: mpsc::UnboundedSender<Job>,
}

static AURALIS: OnceLock<Auralis> = OnceLock::new();

fn auralis() -> Result<&'static Auralis, String> {
    AURALIS.get().ok_or_else(|| "Auralis is not ready".into())
}

#[derive(Clone, Serialize)]
pub struct Status {
    server: String,
    signed_in: bool,
    username: Option<String>,
    /// What to put before an `/api/media/...` path to load it.
    media_base: String,
}

impl Auralis {
    fn saved(&self) -> Saved {
        self.saved.lock().unwrap().clone()
    }

    fn update(&self, change: impl FnOnce(&mut Saved)) {
        let saved = {
            let mut saved = self.saved.lock().unwrap();
            change(&mut saved);
            saved.clone()
        };
        if let Err(e) = write_private(&self.file, &saved) {
            tracing::error!("[AURALIS] could not save the sign-in: {e}");
        }
    }

    fn status(&self) -> Status {
        let saved = self.saved();
        Status {
            media_base: media_base(&saved),
            signed_in: saved.token.is_some(),
            server: saved.server,
            username: saved.username,
        }
    }

    fn tell_status(&self) {
        let _ = self.app.emit("auralis-status", self.status());
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<(u16, Value), String> {
        let saved = self.saved();
        let token = saved.token.clone().ok_or("Not signed in to Auralis")?;
        if !path.starts_with("/api/") {
            return Err("Not an Auralis address".into());
        }
        let mut request = self
            .api
            .request(method, format!("{}{path}", saved.server))
            .bearer_auth(&token);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(unreachable_server)?;
        let status = response.status();
        // A refused token never works again, unless a new sign-in has replaced it meanwhile.
        if status == StatusCode::UNAUTHORIZED && self.saved().token.as_deref() == Some(&token) {
            self.update(|s| s.token = None);
            self.tell_status();
        }
        let text = response.text().await.map_err(unreachable_server)?;
        Ok((status.as_u16(), serde_json::from_str(&text).unwrap_or(Value::Null)))
    }

    /// Opens a play for `item`. The server closes this device's previous one.
    async fn plan(&self, item: &str) -> Result<Value, String> {
        let (source, id) = item.split_once(':').ok_or("Not an Auralis item")?;
        let body = json!({ "ref": { "source": source, "id": id } });
        match self.call(Method::POST, "/api/play", Some(body)).await? {
            (200, plan) => Ok(plan),
            (status, answer) => Err(refusal(status, &answer)),
        }
    }
}

fn unreachable_server(e: reqwest::Error) -> String {
    tracing::warn!("[AURALIS] request failed: {}", e.without_url());
    "Could not reach Auralis".into()
}

fn refusal(status: u16, answer: &Value) -> String {
    match answer.get("error").and_then(Value::as_str) {
        Some(error) => format!("Auralis refused: {error}"),
        None => format!("Auralis answered {status}"),
    }
}

fn media_base(saved: &Saved) -> String {
    format!("http://127.0.0.1:{}/{}", saved.port, saved.secret)
}

fn write_private(file: &PathBuf, saved: &Saved) -> std::io::Result<()> {
    let next = file.with_extension("json.new");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    std::io::Write::write_all(&mut options.open(&next)?, &serde_json::to_vec_pretty(saved)?)?;
    std::fs::rename(next, file)
}

/// 32 random bytes, base64url.
fn random_string() -> String {
    let mut bytes = Vec::with_capacity(32);
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    base64url(&bytes)
}

fn base64url(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// `https://host[:port]`, from what a person typed.
fn server_origin(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    let full = if typed.contains("://") { typed.to_string() } else { format!("https://{typed}") };
    let url = url::Url::parse(&full).map_err(|_| "That is not a web address")?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("That is not a web address".into());
    }
    Ok(url.origin().ascii_serialization())
}

/// Starts everything here. Called once, while the app is set up.
pub fn start(app: &AppHandle) {
    let Ok(dir) = app.path().app_data_dir() else {
        tracing::error!("[AURALIS] no app data folder");
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("auralis.json");
    let mut saved: Saved = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    if saved.server.is_empty() {
        saved.server = DEFAULT_SERVER.and_then(|s| server_origin(s).ok()).unwrap_or_default();
    }
    if saved.secret.is_empty() {
        saved.secret = random_string();
    }
    let listener = std::net::TcpListener::bind(("127.0.0.1", saved.port))
        .or_else(|_| std::net::TcpListener::bind(("127.0.0.1", 0)));
    let listener = match listener {
        Ok(listener) => listener,
        Err(e) => {
            tracing::error!("[AURALIS] no local port: {e}");
            return;
        }
    };
    saved.port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let _ = listener.set_nonblocking(true);

    let client = || Client::builder().connect_timeout(Duration::from_secs(10));
    let (jobs, queue) = mpsc::unbounded_channel();
    let started = AURALIS.set(Auralis {
        app: app.clone(),
        file,
        saved: Mutex::new(saved),
        api: client().timeout(Duration::from_secs(40)).build().expect("an HTTP client"),
        media: client().read_timeout(Duration::from_secs(60)).build().expect("an HTTP client"),
        tracker: Mutex::new(Tracker::default()),
        jobs,
    });
    if started.is_err() {
        return;
    }
    let me = AURALIS.get().expect("just set");
    me.update(|_| ());
    tauri::async_runtime::spawn(serve(me, listener));
    tauri::async_runtime::spawn(report(me, queue));
}

// ── Signing in ──────────────────────────────────────────────────────────────

pub fn is_callback(url: &str) -> bool {
    url.starts_with(CALLBACK)
}

/// The browser came back from signing in: swaps its one-time code for this device's token.
pub fn finish_sign_in(url: &str) {
    let Ok(me) = auralis() else { return };
    // Only the sign-in this app started is accepted, and once: the same link can arrive twice.
    let Some(pending) = me.saved().pending else { return };
    let Ok(url) = url::Url::parse(url) else { return };
    let find = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
    if find("state").as_deref() != Some(&pending.state) {
        tracing::warn!("[AURALIS] a sign-in this app did not start was ignored");
        return;
    }
    me.update(|s| s.pending = None);
    let code = find("code");
    tauri::async_runtime::spawn(async move {
        match exchange(me, pending, code).await {
            Ok(()) => me.tell_status(),
            Err(e) => {
                let _ = me.app.emit("auralis-sign-in-failed", e);
            }
        }
    });
}

async fn exchange(me: &Auralis, pending: Pending, code: Option<String>) -> Result<(), String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        token: String,
        device_id: String,
    }
    let code = code.ok_or("Auralis sent no code")?;
    let response = me
        .api
        .post(format!("{}/api/auth/token", pending.server))
        .json(&json!({ "code": code, "codeVerifier": pending.verifier }))
        .send()
        .await
        .map_err(unreachable_server)?;
    let status = response.status().as_u16();
    if status != 200 {
        return Err(refusal(status, &response.json().await.unwrap_or(Value::Null)));
    }
    let answer: Answer = response.json().await.map_err(|_| "Auralis sent an odd answer")?;
    me.update(|s| {
        s.server = pending.server;
        s.token = Some(answer.token);
        s.device_id = Some(answer.device_id);
        s.username = None;
    });
    if let Ok((200, who)) = me.call(Method::GET, "/api/auth/me", None).await {
        me.update(|s| s.username = who["username"].as_str().map(str::to_string));
    }
    Ok(())
}

#[tauri::command]
pub fn auralis_status() -> Result<Status, String> {
    Ok(auralis()?.status())
}

/// Begins a sign-in and gives the page to open in the browser.
#[tauri::command]
pub fn auralis_sign_in(server: String) -> Result<String, String> {
    let me = auralis()?;
    let server = server_origin(&server)?;
    let (verifier, state) = (random_string(), random_string());
    let challenge = base64url(&Sha256::digest(verifier.as_bytes()));
    let mut page = url::Url::parse(&format!("{server}/api/auth/login")).map_err(|e| e.to_string())?;
    page.query_pairs_mut()
        .append_pair("client", "android")
        .append_pair("code_challenge", &challenge)
        .append_pair("app_state", &state);
    let saved = me.saved();
    if let Some(device) = saved.device_id.filter(|_| saved.server == server) {
        page.query_pairs_mut().append_pair("device_id", &device);
    }
    me.update(|s| s.pending = Some(Pending { server, verifier, state }));
    Ok(page.into())
}

#[tauri::command]
pub async fn auralis_sign_out() -> Result<(), String> {
    let me = auralis()?;
    // Signing out here holds even when the server cannot be told.
    let _ = me.call(Method::POST, "/api/auth/logout", None).await;
    me.update(|s| {
        s.token = None;
        s.username = None;
    });
    me.tell_status();
    Ok(())
}

#[derive(Serialize)]
pub struct Answer {
    status: u16,
    body: Value,
}

#[tauri::command]
pub async fn auralis_request(method: String, path: String, body: Option<Value>) -> Result<Answer, String> {
    let method = method.parse::<Method>().map_err(|e| e.to_string())?;
    let (status, body) = auralis()?.call(method, &path, body).await?;
    Ok(Answer { status, body })
}

/// Plans `item` for playing, its tracks' addresses ready to play.
#[tauri::command]
pub async fn auralis_play(item: String) -> Result<Value, String> {
    let me = auralis()?;
    // What was playing reports a last time before its play is closed by this one.
    me.tracker.lock().unwrap().leave(&me.jobs);
    let (reply, answer) = oneshot::channel();
    me.jobs
        .send(Job::Plan { item: item.clone(), reply })
        .map_err(|_| "Auralis is not ready")?;
    let mut plan = answer.await.map_err(|_| "Auralis is not ready")??;
    let base = media_base(&me.saved());
    for track in plan["tracks"].as_array_mut().into_iter().flatten() {
        let at = track["offset"].as_f64().unwrap_or(0.0);
        let path = track["url"].as_str().unwrap_or_default();
        track["url"] = format!("{base}{path}?item={item}&at={at}").into();
    }
    Ok(plan)
}

/// Where an `<audio>` is, for the few files the native engine cannot play.
#[tauri::command]
pub fn auralis_webview_position(url: String, position: f64, playing: bool) -> Result<(), String> {
    let me = auralis()?;
    let mut tracker = me.tracker.lock().unwrap();
    tracker.plays(&url, position, playing, &me.jobs);
    Ok(())
}

// ── Where playback is ───────────────────────────────────────────────────────

enum Job {
    Plan { item: String, reply: oneshot::Sender<Result<Value, String>> },
    Report(Report),
}

struct Report {
    item: String,
    position: f64,
    /// Seconds spent playing the item so far, by the clock.
    heard: f64,
    paused: bool,
}

/// What of Auralis is playing now, told by the audio worker.
#[derive(Default)]
struct Tracker {
    now: Option<Now>,
}

struct Now {
    url: String,
    item: String,
    /// Where in the item this file starts.
    at: f64,
    /// Where in the file playback was at `since`, or is while paused.
    position: f64,
    since: Option<Instant>,
    heard: f64,
    reported: Instant,
}

impl Now {
    fn settle(&mut self) {
        if let Some(since) = self.since.take() {
            let passed = since.elapsed().as_secs_f64();
            self.position += passed;
            self.heard += passed;
        }
    }

    fn report(&mut self, jobs: &mpsc::UnboundedSender<Job>) {
        let playing = self.since.is_some();
        self.settle();
        if playing {
            self.since = Some(Instant::now());
        }
        self.reported = Instant::now();
        let _ = jobs.send(Job::Report(Report {
            item: self.item.clone(),
            position: self.at + self.position,
            heard: self.heard,
            paused: !playing,
        }));
    }
}

impl Tracker {
    fn plays(&mut self, url: &str, position: f64, playing: bool, jobs: &mpsc::UnboundedSender<Job>) {
        let Some((item, at)) = belongs_to(url) else {
            self.leave(jobs);
            return;
        };
        let mut heard = 0.0;
        let mut reported = Instant::now();
        let mut changed = true;
        if let Some(mut now) = self.now.take() {
            if now.item == item {
                changed = now.url != url || now.since.is_some() != playing;
                now.settle();
                heard = now.heard;
                reported = now.reported;
                if !changed {
                    self.now = Some(Now { position, since: playing.then(Instant::now), ..now });
                    return;
                }
            } else {
                now.since = None;
                now.report(jobs);
            }
        }
        let mut now = Now {
            url: url.to_string(),
            item,
            at,
            position,
            since: playing.then(Instant::now),
            heard,
            reported,
        };
        if changed && !playing {
            now.report(jobs);
        }
        self.now = Some(now);
    }

    fn moved(&mut self, position: f64, jobs: &mpsc::UnboundedSender<Job>) {
        if let Some(now) = &mut self.now {
            let playing = now.since.is_some();
            now.settle();
            now.position = position;
            now.since = playing.then(Instant::now);
            now.report(jobs);
        }
    }

    fn pause(&mut self, jobs: &mpsc::UnboundedSender<Job>) {
        if let Some(now) = self.now.as_mut().filter(|now| now.since.is_some()) {
            now.settle();
            now.report(jobs);
        }
    }

    fn resume(&mut self) {
        if let Some(now) = &mut self.now {
            now.since.get_or_insert_with(Instant::now);
        }
    }

    fn leave(&mut self, jobs: &mpsc::UnboundedSender<Job>) {
        self.pause(jobs);
        self.now = None;
    }
}

/// The item an address here belongs to, and where in it the file starts.
fn belongs_to(url: &str) -> Option<(String, f64)> {
    let secret = AURALIS.get()?.saved.lock().unwrap().secret.clone();
    let url = url::Url::parse(url).ok()?;
    if url.host_str() != Some("127.0.0.1") || !url.path().starts_with(&format!("/{secret}/")) {
        return None;
    }
    let find = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
    Some((find("item")?, find("at")?.parse().ok()?))
}

/// The audio worker's events: a file went live, playback was moved, or a file ended.
pub fn on_audio_event(event: &AudioEvent) {
    let Some(me) = AURALIS.get() else { return };
    let mut tracker = me.tracker.lock().unwrap();
    match event {
        AudioEvent::TrackAdvanced { new_path, .. } => tracker.plays(new_path, 0.0, true, &me.jobs),
        AudioEvent::StateChanged { position } => tracker.moved(*position, &me.jobs),
        AudioEvent::TrackFinished { .. } => tracker.leave(&me.jobs),
        _ => {}
    }
}

pub fn on_audio_paused() {
    if let Some(me) = AURALIS.get() {
        me.tracker.lock().unwrap().pause(&me.jobs);
    }
}

pub fn on_audio_resumed() {
    if let Some(me) = AURALIS.get() {
        me.tracker.lock().unwrap().resume();
    }
}

pub fn on_audio_stopped() {
    if let Some(me) = AURALIS.get() {
        me.tracker.lock().unwrap().leave(&me.jobs);
    }
}

/// The play held open on the server, which reports go to.
struct Open {
    item: String,
    play_id: String,
    seq: u64,
    /// How much of `heard` the server has taken.
    taken: f64,
}

/// Sends every plan and report, one at a time and in order.
async fn report(me: &'static Auralis, mut queue: mpsc::UnboundedReceiver<Job>) {
    let mut open: Option<Open> = None;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        let job = tokio::select! {
            job = queue.recv() => match job { Some(job) => job, None => return },
            _ = tick.tick() => {
                let mut tracker = me.tracker.lock().unwrap();
                if let Some(now) = tracker.now.as_mut().filter(|n| n.since.is_some() && n.reported.elapsed() >= REPORT_EVERY) {
                    now.report(&me.jobs);
                }
                continue;
            }
        };
        match job {
            Job::Plan { item, reply } => {
                let plan = me.plan(&item).await;
                if let Ok(plan) = &plan {
                    open = opened(&item, plan, 0.0);
                }
                let _ = reply.send(plan);
            }
            Job::Report(report) => {
                if let Err(e) = send(me, &mut open, report).await {
                    tracing::warn!("[AURALIS] position not saved: {e}");
                }
            }
        }
    }
}

fn opened(item: &str, plan: &Value, taken: f64) -> Option<Open> {
    let play_id = plan["progressTarget"]["playId"].as_str()?.to_string();
    Some(Open { item: item.to_string(), play_id, seq: 0, taken })
}

async fn send(me: &Auralis, open: &mut Option<Open>, report: Report) -> Result<(), String> {
    // A second try only after the server forgot the play: closed, idle too long, or restarted.
    for _ in 0..2 {
        if open.as_ref().is_none_or(|open| open.item != report.item) {
            *open = opened(&report.item, &me.plan(&report.item).await?, 0.0);
        }
        let Some(play) = open.as_mut() else { return Err("the plan has no play".into()) };
        let listened = (report.heard - play.taken).max(0.0);
        let body = json!({
            "playId": play.play_id,
            "seq": play.seq,
            "position": report.position,
            "listened": listened,
            "paused": report.paused,
        });
        play.seq += 1;
        match me.call(Method::POST, "/api/progress", Some(body)).await? {
            (200, _) => {
                play.taken = report.heard;
                return Ok(());
            }
            (404, _) => {
                let taken = play.taken;
                *open = opened(&report.item, &me.plan(&report.item).await?, taken);
            }
            (status, answer) => return Err(refusal(status, &answer)),
        }
    }
    Err("the server keeps forgetting the play".into())
}

// ── The local server ────────────────────────────────────────────────────────

async fn serve(me: &'static Auralis, listener: std::net::TcpListener) {
    let listener = match TcpListener::from_std(listener) {
        Ok(listener) => listener,
        Err(e) => {
            tracing::error!("[AURALIS] the local server did not start: {e}");
            return;
        }
    };
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tauri::async_runtime::spawn(async move {
                    // A player that moves on hangs up half way, which is no error.
                    let _ = answer(me, stream).await;
                });
            }
            Err(e) => {
                tracing::warn!("[AURALIS] local server: {e}");
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
}

async fn read_head(stream: &mut TcpStream) -> std::io::Result<Option<String>> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 2048];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).await?;
        if n == 0 || head.len() > MAX_REQUEST_HEAD {
            return Ok(None);
        }
        head.extend_from_slice(&chunk[..n]);
    }
    Ok(Some(String::from_utf8_lossy(&head).into_owned()))
}

async fn plain(stream: &mut TcpStream, status: &str) -> std::io::Result<()> {
    let head = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).await
}

async fn answer(me: &Auralis, mut stream: TcpStream) -> std::io::Result<()> {
    let Some(head) = read_head(&mut stream).await? else { return Ok(()) };
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
    let saved = me.saved();
    let Some(path) = target.strip_prefix(&format!("/{}", saved.secret)).filter(|p| p.starts_with("/api/media/")) else {
        return plain(&mut stream, "404 Not Found").await;
    };
    if path.contains("..") || path.contains('\\') {
        return plain(&mut stream, "404 Not Found").await;
    }
    let (Ok(method @ (Method::GET | Method::HEAD)), Some(token)) = (method.parse::<Method>(), saved.token) else {
        return plain(&mut stream, "401 Unauthorized").await;
    };
    // `item` and `at` are for `belongs_to` only.
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let query: Vec<&str> = query
        .split('&')
        .filter(|p| !p.is_empty() && !p.starts_with("item=") && !p.starts_with("at="))
        .collect();
    let question = if query.is_empty() { String::new() } else { format!("?{}", query.join("&")) };
    let mut request = me
        .media
        .request(method.clone(), format!("{}{path}{question}", saved.server))
        .bearer_auth(token)
        .header("accept-encoding", "identity");
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("range") || name.eq_ignore_ascii_case("if-range") {
                request = request.header(name, value.trim());
            }
        }
    }
    let response = match request.send().await {
        Ok(response) => response,
        Err(e) => {
            tracing::warn!("[AURALIS] media: {}", e.without_url());
            return plain(&mut stream, "502 Bad Gateway").await;
        }
    };
    let status = response.status();
    let mut head = format!("HTTP/1.1 {} {}\r\n", status.as_u16(), status.canonical_reason().unwrap_or(""));
    for name in ["content-type", "content-length", "content-range", "accept-ranges", "etag", "last-modified", "cache-control"] {
        if let Some(value) = response.headers().get(name).and_then(|v| v.to_str().ok()) {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    head.push_str("access-control-allow-origin: *\r\nconnection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).await?;
    if method == Method::HEAD {
        return Ok(());
    }
    let mut body = response.bytes_stream();
    while let Some(chunk) = body.next().await {
        // Cut short, the length no longer matches, so the player asks for the rest.
        let Ok(chunk) = chunk else { return Ok(()) };
        stream.write_all(&chunk).await?;
    }
    stream.shutdown().await
}
