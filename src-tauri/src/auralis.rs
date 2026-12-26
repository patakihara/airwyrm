//! Auralis, the backend Airwyrm signs in to (github.com/patakihara/curly-spoon).
//!
//! The bearer token stays in this module. The app's pages call Auralis through `auralis_request`, and
//! everything that takes only an address (the native engine, an `<audio>`, a cover, the notification) uses a
//! small server on 127.0.0.1 that adds the token: `http://127.0.0.1:<port>/<secret>/api/media/...`. The secret
//! keeps other apps on the device out. An audio address also says what it belongs to: `item` is the ref the
//! play was planned for, and `at` is where in the item the file starts, in seconds.
//!
//! Positions are reported from here, not from the webview, which may sleep while the screen is off. The audio
//! worker shows `Tracker` what it plays, and one task sends the reports that come of it, in order.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use base64::Engine as _;
use futures::StreamExt;
use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};

#[cfg(target_os = "android")]
mod android;
mod downloads;
mod files;
pub mod library;
mod line;
pub mod lists;
mod log;
pub mod outside;
pub mod plays;
mod queue;
mod remote;
mod rules;
mod shell;

use files::write_private;
use queue::Event;
use shell::Message;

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
    /// The Auralis id of who is signed in, once the server has said it. What they did here waits under it.
    person: Option<String>,
    /// A sign-in the browser has not finished. Kept on disk, as the browser may outlive the app.
    pending: Option<Pending>,
    /// The local server's, kept so that addresses in a restored queue still work.
    secret: String,
    port: u16,
    /// What the last sync of the music library brought, as a digest.
    library: Option<String>,
    /// Whether the server may not hear of the songs played.
    songs_private: bool,
    /// Whether what plays comes from the person's queue on the server. Set by hand while that is being built.
    server_queue: bool,
    /// Whether the person has Autoplay on for music, as the server last said it. None until it has.
    autoplays: Option<bool>,
}

impl Saved {
    /// Whether songs follow once the queue has run out. The server has that on unless the person turned it off.
    fn autoplays(&self) -> bool {
        self.autoplays.unwrap_or(true)
    }

    /// Whether songs played are told: the person is signed in and has not turned it off.
    fn learns(&self) -> bool {
        self.token.is_some() && !self.songs_private
    }

    /// Whether there is a queue on the server for the person, if this app may play from it.
    fn has_queue(&self) -> bool {
        self.server_queue && self.token.is_some()
    }

    /// Whether Auralis has the queue.
    fn owns_queue(&self) -> bool {
        self.server_queue && self.learns()
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Pending {
    server: String,
    verifier: String,
    state: String,
}

pub(crate) struct Auralis {
    app: AppHandle,
    file: PathBuf,
    saved: Mutex<Saved>,
    api: Client,
    media: Client,
    tracker: Mutex<Tracker>,
    jobs: mpsc::UnboundedSender<Job>,
    plays: mpsc::UnboundedSender<plays::Told>,
    /// To the player of Auralis's queue.
    queue: crossbeam::channel::Sender<Message>,
    /// Whether that plays now, and Audion's own player may not. Held while Audion's tells the engine something.
    queue_plays: RwLock<bool>,
    loudness: Mutex<outside::Loudness>,
    desk: remote::Desk,
    manner: Mutex<outside::Manner>,
    /// Whether that queue has the engine play as books and podcasts do.
    plays_spoken: AtomicBool,
}

/// How loud the engine was told to be, as the bits of a number.
static VOLUME: AtomicU32 = AtomicU32::new(1.0f32.to_bits());
/// How loud it is while another app speaks, as a part of that: a slider at 0.3 on the page.
const DUCKED: f32 = 0.3 * 0.3 * 0.3;

static AURALIS: OnceLock<Auralis> = OnceLock::new();

fn auralis() -> Result<&'static Auralis, String> {
    AURALIS.get().ok_or_else(|| "Auralis is not ready".into())
}

#[derive(Clone, Serialize)]
pub struct Status {
    server: String,
    signed_in: bool,
    username: Option<String>,
    learns: bool,
    /// Whether Auralis has the queue.
    owns_queue: bool,
    /// Whether it may, as `server_queue` has it.
    server_queue: bool,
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
            learns: !saved.songs_private,
            owns_queue: saved.owns_queue(),
            server_queue: saved.server_queue,
            server: saved.server,
            username: saved.username,
        }
    }

    fn tell_queue(&self, message: Message) {
        let _ = self.queue.send(message);
    }

    fn tell_status(&self) {
        // First, so that a tap of a page that now has Auralis's queue comes after it.
        self.tell_queue(Message::Look);
        let _ = self.app.emit("auralis-status", self.status());
    }

    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Result<(u16, Value), String> {
        let saved = self.saved();
        let token = saved.token.clone().ok_or("Not signed in to Auralis")?;
        if !path.starts_with("/api/") {
            return Err("Not an Auralis address".into());
        }
        let changes = method != Method::GET;
        let mut request = self
            .api
            .request(method, format!("{}{path}", saved.server))
            .bearer_auth(&token);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(unreachable_server)?;
        let status = response.status();
        let text = response.text().await.map_err(unreachable_server)?;
        let answer: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        // A refused token never works again, unless a new sign-in has replaced it meanwhile.
        let saved = self.saved();
        if is_refused(status.as_u16(), &answer, saved.server_queue) && saved.token.as_deref() == Some(&token) {
            self.update(|s| s.token = None);
            self.tell_status();
        }
        self.heard_of(path, status.as_u16(), &answer);
        if changes && status == 200 && path == SETTINGS && saved.server_queue {
            // The queue's style is one of them, and whether anything plays by itself after it.
            self.tell_queue(Message::Changed);
        }
        Ok((status.as_u16(), answer))
    }

    /// Takes from an answer what the queue needs of it: that the server is there, and whether Autoplay is on.
    fn heard_of(&self, path: &str, status: u16, answer: &Value) {
        if status != 200 || answer.is_null() || !self.saved.lock().unwrap().server_queue {
            return;
        }
        let autoplays = if path == SETTINGS { autoplays_in(answer) } else { None };
        if autoplays.is_some() && self.saved().autoplays != autoplays {
            self.update(|s| s.autoplays = autoplays);
        }
        // What the queue itself asks, it hears of anyway.
        if !path.starts_with("/api/sessions") {
            self.tell_queue(Message::Reached);
        }
    }

    /// Opens a play for `item`. The server closes this device's previous one.
    async fn plan(&self, item: &str) -> Result<Value, String> {
        let (source, id) = item.split_once(':').ok_or("Not an Auralis item")?;
        let body = json!({ "ref": { "source": source, "id": id } });
        match self.call(Method::POST, "/api/play", Some(body)).await? {
            (200, plan) => {
                if is_song(item) {
                    // A song may be planned with what plays on from it in its album.
                    let own = format!("/{item}/");
                    let mut tracks = plan["tracks"].as_array().into_iter().flatten();
                    let song = tracks.find(|t| t["url"].as_str().is_some_and(|url| url.contains(&own)));
                    if let Some(length) = song.and_then(|t| t["duration"].as_f64()) {
                        self.tracker.lock().unwrap().lengths.insert(item.to_string(), length);
                    }
                }
                Ok(plan)
            }
            (status, answer) => Err(refusal(status, &answer)),
        }
    }
}

impl plays::Listens for Auralis {
    fn listener(&self) -> plays::Listener {
        let learns = self.learns();
        let saved = self.saved();
        let owns_queue = saved.owns_queue();
        plays::Listener { person: saved.person, username: saved.username, learns, owns_queue }
    }

    async fn find_person(&self) -> Result<Option<String>, String> {
        let Saved { person, token, .. } = self.saved();
        if person.is_some() {
            return Ok(person);
        }
        let (status, session) = self.call(Method::GET, "/api/sessions/this", None).await?;
        let person = person_in(status, &session)?;
        // Unless someone else signed in meanwhile.
        if self.saved().token != token {
            return Err("The sign-in changed".into());
        }
        self.update(|s| s.person = person.clone());
        Ok(person)
    }
}

/// Whose session the server answered with. None when it has no word of that, as one of an older version.
fn person_in(status: u16, session: &Value) -> Result<Option<String>, String> {
    match status {
        200 if session.is_object() => Ok(session["person"].as_str().map(str::to_string)),
        404 if session["error"].is_string() => Ok(None),
        _ => Err(refusal(status, session)),
    }
}

/// Whether Auralis refused the sign-in. A login page on the way to it answers the same, but not in Auralis's words.
fn is_refused(status: u16, answer: &Value, server_queue: bool) -> bool {
    status == 401 && (answer["error"].is_string() || !server_queue)
}

const SETTINGS: &str = "/api/settings";

/// Whether music goes on by itself, as the answer about the person's settings has it.
fn autoplays_in(answer: &Value) -> Option<bool> {
    answer["autoplay"]["music"].as_bool()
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
    let (plays, told) = mpsc::unbounded_channel();
    let way = shell::way();
    let started = AURALIS.set(Auralis {
        queue: way.0.clone(),
        // Audion's player is not to start anything before this one has looked.
        queue_plays: RwLock::new(saved.owns_queue()),
        loudness: Mutex::default(),
        desk: remote::Desk::default(),
        manner: Mutex::default(),
        plays_spoken: AtomicBool::new(false),
        app: app.clone(),
        file,
        saved: Mutex::new(saved),
        api: client().timeout(Duration::from_secs(40)).build().expect("an HTTP client"),
        media: client().read_timeout(Duration::from_secs(60)).build().expect("an HTTP client"),
        tracker: Mutex::new(Tracker::default()),
        jobs,
        plays,
    });
    if started.is_err() {
        return;
    }
    let me = AURALIS.get().expect("just set");
    me.update(|_| ());
    tauri::async_runtime::spawn(serve(me, listener));
    tauri::async_runtime::spawn(report(me, queue));
    tauri::async_runtime::spawn(plays::keep(me, told, dir.clone()));
    let (player, talk) = shell::new(outside::Here::new(me), dir, way);
    std::thread::spawn(move || player.run());
    tauri::async_runtime::spawn(talk.run(me));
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
    // Whoever was signed in may not have signed out, as when the server took no more of their token.
    me.forget_song(plays::Told::SignedOut { username: me.saved().username });
    me.update(|s| {
        s.server = pending.server;
        s.token = Some(answer.token);
        s.device_id = Some(answer.device_id);
        s.username = None;
        s.person = None;
        s.autoplays = None;
    });
    me.tell_queue(Message::Look);
    if let Ok((200, who)) = me.call(Method::GET, "/api/auth/me", None).await {
        me.update(|s| s.username = who["username"].as_str().map(str::to_string));
    }
    // It finds out whose the sign-in is, and tells what they left here.
    let _ = me.plays.send(plays::Told::Retry);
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
    let username = me.saved().username;
    me.update(|s| {
        s.token = None;
        s.username = None;
        s.person = None;
    });
    me.forget_song(plays::Told::SignedOut { username });
    let cleared = library::clear(me);
    me.tell_status();
    cleared
}

/// Whether songs played are told to the server. Off, nothing of them is sent or kept, from this song on.
#[tauri::command]
pub fn auralis_learn(on: bool) -> Result<(), String> {
    let me = auralis()?;
    me.update(|s| s.songs_private = !on);
    me.forget_song(match on {
        true => plays::Told::Retry,
        false if me.saved().server_queue => plays::Told::Forget,
        false => plays::Told::ForgetPlaying,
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
    {
        // What was playing reports a last time before its play is closed by this one.
        let mut tracker = me.tracker.lock().unwrap();
        tracker.leaving = tracker.now.as_ref().map(|now| now.item.clone()).filter(|old| *old != item);
        tracker.leave(&me.jobs);
    }
    let (reply, answer) = oneshot::channel();
    me.jobs
        .send(Job::Plan { item: item.clone(), reply })
        .map_err(|_| "Auralis is not ready")?;
    let plan = answer.await.map_err(|_| "Auralis is not ready")?;
    if plan.is_err() {
        me.tracker.lock().unwrap().leaving = None;
    }
    let mut plan = plan?;
    let base = media_base(&me.saved());
    for track in plan["tracks"].as_array_mut().into_iter().flatten() {
        let at = track["offset"].as_f64().unwrap_or(0.0);
        let path = track["url"].as_str().unwrap_or_default();
        track["url"] = format!("{base}{path}?item={item}&at={at}").into();
    }
    Ok(plan)
}

// ── Where playback is ───────────────────────────────────────────────────────

enum Job {
    Plan { item: String, reply: oneshot::Sender<Result<Value, String>> },
    Report(Report),
    /// A song that plays, or is `over`: told on to `plays` once the reports before it are sent.
    Song { play: plays::Play, over: bool },
}

struct Report {
    item: String,
    position: f64,
    /// Seconds spent playing since the report before, by the clock.
    listened: f64,
    paused: bool,
}

/// What a player is doing: the file loaded, where in it playback is, and whether it moves.
pub struct Seen<'a> {
    pub path: &'a str,
    pub position: f64,
    /// How long the file is, in seconds, where that is known.
    pub duration: Option<f64>,
    pub playing: bool,
    pub speed: f64,
}

#[derive(Clone, Copy, PartialEq)]
enum Player {
    Native,
    Webview,
}

/// What of Auralis is playing now, from what the players say of themselves many times a second.
#[derive(Default)]
struct Tracker {
    now: Option<Now>,
    /// The item about to be replaced by one being planned: the server closes its play, so what is still heard
    /// of it is not reported.
    leaving: Option<String>,
    /// The address each file saved by the audio cache came from.
    saved_files: HashMap<String, String>,
    /// How long the songs planned are, as the engine does not know it of a stream.
    lengths: HashMap<String, f64>,
    /// What the player of Auralis's queue was told that plays: by which player, its path, when, and whether it moved.
    queued: Option<(Player, String, Instant, bool)>,
    /// How fast the engine was last said to play.
    speed: f64,
}

struct Now {
    player: Player,
    item: String,
    /// Where in the whole item playback is.
    position: f64,
    playing: bool,
    seen: Instant,
    listened: f64,
    reported: Instant,
    /// The play of the song this is, from its start to its end. None once it is over, and for a book or an episode.
    song: Option<Song>,
}

struct Song {
    at: i64,
    listened: f64,
}

/// Where a song counts as heard to its end, as a part of it.
const NEAR_END: f64 = 0.9;

/// A song's ref, not a book's or an episode's.
fn is_song(item: &str) -> bool {
    item.starts_with("jellyfin:") || item.starts_with("ytmusic:")
}

fn near_end(position: f64, duration: Option<f64>) -> bool {
    duration.is_some_and(|all| position >= all * NEAR_END)
}

impl Song {
    fn starting() -> Song {
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        Song { at: at.map_or(0, |at| at.as_millis() as i64), listened: 0.0 }
    }

    fn left_at(&self, item: &str, position: f64) -> plays::Play {
        plays::Play {
            item: item.to_string(),
            at: self.at,
            listened: self.listened,
            position,
            planned: false,
        }
    }
}

impl Now {
    /// Ends the song's play, if it was heard at all.
    fn over(&mut self, jobs: &mpsc::UnboundedSender<Job>) {
        if let Some(song) = self.song.take().filter(|song| song.listened > 0.0) {
            let _ = jobs.send(Job::Song { play: song.left_at(&self.item, self.position), over: true });
        }
    }

    fn report(&mut self, jobs: &mpsc::UnboundedSender<Job>) {
        self.reported = Instant::now();
        let _ = jobs.send(Job::Report(Report {
            item: self.item.clone(),
            position: self.position,
            listened: std::mem::take(&mut self.listened),
            paused: !self.playing,
        }));
        if let Some(song) = &self.song {
            let _ = jobs.send(Job::Song { play: song.left_at(&self.item, self.position), over: false });
        }
    }
}

impl Tracker {
    /// For how many seconds `seen` was heard since it was last seen.
    fn heard(&mut self, player: Player, seen: &Seen) -> f64 {
        let before = self.queued.replace((player, seen.path.into(), Instant::now(), seen.playing));
        let before = before.filter(|(by, path, _, playing)| *playing && *by == player && path == seen.path);
        before.map_or(0.0, |(.., at, _)| at.elapsed().as_secs_f64())
    }

    /// Has the player of Auralis's queue tell of what Audion's own plays, which it does of songs only.
    fn overhear(&mut self, player: Player, seen: Option<&Seen>, me: &Auralis) {
        let what = match seen {
            Some(seen) => {
                let listened = self.heard(player, seen);
                Some(shell::Overheard { path: seen.path.into(), at: seen.position, listened, playing: seen.playing })
            }
            None if self.queued.take_if(|(by, ..)| *by == player).is_some() => None,
            None => return,
        };
        me.tell_queue(Message::Overheard(what));
    }

    fn see(&mut self, player: Player, seen: Option<Seen>, me: &Auralis) {
        let owns_queue = me.saved.lock().unwrap().owns_queue();
        if owns_queue && !queue_plays() {
            self.overhear(player, seen.as_ref(), me);
        } else if !owns_queue {
            self.queued = None;
        }
        let playing_here = seen.and_then(|seen| {
            let url = self.saved_files.get(seen.path).map_or(seen.path, String::as_str);
            let (item, at) = me.belongs_to(url)?;
            // As if nothing played, when nothing is told or kept, or the player of Auralis's queue does that.
            if is_song(&item) && (owns_queue || !me.learns()) {
                return None;
            }
            Some((item, at + seen.position, seen.playing, seen.speed, seen.duration))
        });
        let Some((item, position, playing, speed, duration)) = playing_here else {
            if self.now.as_ref().is_some_and(|now| now.player == player) {
                self.leave(&me.jobs);
            }
            return;
        };
        if self.leaving.as_ref() == Some(&item) {
            return;
        }
        self.leaving = None;
        let duration = duration.or_else(|| self.lengths.get(&item).copied());
        if self.now.as_ref().is_some_and(|now| now.item != item) {
            self.leave(&me.jobs);
        }
        let Some(now) = &mut self.now else {
            // Nothing is known of an item loaded but not yet played.
            if playing {
                self.now = Some(Now {
                    player,
                    song: is_song(&item).then(Song::starting),
                    item,
                    position,
                    playing,
                    seen: Instant::now(),
                    listened: 0.0,
                    reported: Instant::now(),
                });
            }
            return;
        };
        let passed = if now.playing { now.seen.elapsed().as_secs_f64() } else { 0.0 };
        let jumped = (position - now.position - passed * speed).abs() > 2.0;
        let turned = now.playing != playing;
        now.listened += passed;
        if let Some(song) = &mut now.song {
            song.listened += passed;
        }
        // Played again from its start after its end, it is a second play.
        if position < now.position && position < 5.0 && near_end(now.position, duration) {
            now.over(&me.jobs);
        }
        if playing && now.song.is_none() && is_song(&now.item) && !near_end(position, duration) {
            now.song = Some(Song::starting());
        }
        now.player = player;
        now.position = position;
        now.playing = playing;
        now.seen = Instant::now();
        if jumped || turned && !playing || playing && now.reported.elapsed() >= REPORT_EVERY {
            now.report(&me.jobs);
        }
        if !playing && duration.is_some_and(|all| position >= all - 1.0) {
            now.over(&me.jobs);
        }
    }

    fn leave(&mut self, jobs: &mpsc::UnboundedSender<Job>) {
        if let Some(mut now) = self.now.take() {
            if now.playing {
                now.playing = false;
                now.report(jobs);
            }
            now.over(jobs);
        }
    }
}

impl Auralis {
    /// Whether the engine is there to be told.
    fn set_volume(&self, volume: f32) -> bool {
        let engine = self.app.try_state::<crate::audio::PlaybackStateSync>();
        engine.is_some_and(|engine| engine.send(crate::audio::worker::AudioCommand::SetVolume(volume)).is_ok())
    }

    fn learns(&self) -> bool {
        self.saved.lock().unwrap().learns()
    }

    /// Drops the play of the song that plays now, and has `plays` do as `told`.
    fn forget_song(&self, told: plays::Told) {
        let mut tracker = self.tracker.lock().unwrap();
        tracker.now.take_if(|now| is_song(&now.item));
        let _ = self.plays.send(told);
    }

    /// The item an address here belongs to, and where in it the file starts.
    fn belongs_to(&self, url: &str) -> Option<(String, f64)> {
        if !url.starts_with(&media_base(&self.saved.lock().unwrap())) {
            return None;
        }
        let url = url::Url::parse(url).ok()?;
        let find = |name: &str| url.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
        Some((find("item")?, find("at")?.parse().ok()?))
    }
}

/// The audio cache plays `file` for `url`.
pub fn saved_as(url: &str, file: &str) {
    let Some(me) = AURALIS.get() else { return };
    if url != file && me.belongs_to(url).is_some() {
        me.tracker.lock().unwrap().saved_files.insert(file.into(), url.into());
    }
}

/// What the native engine plays, or none. Called on its every tick.
pub fn engine_plays(seen: Option<Seen>) {
    let Some(me) = AURALIS.get() else { return };
    let mut tracker = me.tracker.lock().unwrap();
    let seen = match seen {
        // That player tells of its songs itself.
        Some(seen) if queue_plays() => {
            let listened = tracker.heard(Player::Native, &seen);
            if std::mem::replace(&mut tracker.speed, seen.speed) != seen.speed {
                me.tell_queue(Message::Speed(seen.speed));
            }
            me.tell_queue(Message::Engine(Event::Position { path: seen.path.into(), at: seen.position, listened }));
            None
        }
        seen => seen,
    };
    tracker.see(Player::Native, seen, me);
}

/// What the native engine says as it goes. Whether it is Auralis's queue that is to hear it, and so Audion's is not.
pub fn engine_says(event: &crate::audio::AudioEvent) -> bool {
    let Some(me) = AURALIS.get().filter(|_| queue_plays()) else { return false };
    if let Some(event) = outside::heard(event) {
        me.tell_queue(Message::Engine(event));
    }
    true
}

/// The engine broke, and has nothing any more. It may be back already.
pub fn engine_crashed(message: String) {
    engine_says(&crate::audio::AudioEvent::Error { message });
}

/// Songs are to fade into each other over so many seconds. How many it is for what plays now.
pub fn crossfade_is(seconds: u32) -> u32 {
    let Some(me) = AURALIS.get() else { return seconds };
    me.manner.lock().unwrap().crossfade = seconds;
    if me.plays_spoken.load(Relaxed) { 0 } else { seconds }
}

pub fn volume_is(volume: f32) {
    VOLUME.store(volume.to_bits(), Relaxed);
}

/// Whether what is shown outside the page comes from Auralis's queue, and the page is not to change it.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn writes() -> bool {
    AURALIS.get().is_some_and(|me| me.desk.writes(queue_plays()))
}

/// What Android says is done outside the page, by its name in `remote.rs`. Whether that was for Auralis's queue. It is
/// only passed on, as Android waits for the answer.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn action(name: &str) -> bool {
    let Some(me) = AURALIS.get() else { return false };
    let volume = f32::from_bits(VOLUME.load(Relaxed));
    match name {
        "duck" => me.desk.ducks(queue_plays()) && me.set_volume(volume * DUCKED),
        "unduck" => me.desk.unducks() && me.set_volume(volume),
        name => {
            let Some(press) = remote::Press::read(name) else { return false };
            let takes = me.desk.takes(press, queue_plays(), me.saved.lock().unwrap().owns_queue());
            if takes {
                me.tell_queue(Message::Press(press));
            }
            takes
        }
    }
}

/// The network is there again.
fn online() {
    let Some(me) = AURALIS.get().filter(|_| has_queue()) else { return };
    me.tell_queue(Message::Online);
    let _ = me.plays.send(plays::Told::Retry);
}

/// The page's word that the network is there again, where nothing else says so.
#[tauri::command]
pub fn auralis_online() {
    online();
}

/// Whether the page controls another device, and shows that one outside itself.
#[tauri::command]
pub fn auralis_elsewhere(on: bool) -> Result<(), String> {
    let me = auralis()?;
    if me.desk.elsewhere.swap(on, Relaxed) != on {
        me.tell_queue(Message::ShowAgain);
    }
    Ok(())
}

/// Whether Auralis's queue may play, now or later.
pub fn has_queue() -> bool {
    AURALIS.get().is_some_and(|me| me.saved.lock().unwrap().server_queue)
}

/// Whether the engine plays from Auralis's queue, so that nothing else may tell it what to play.
pub fn queue_plays() -> bool {
    AURALIS.get().is_some_and(|me| *me.queue_plays.read().unwrap())
}

/// Has Audion's own player tell the engine something, unless Auralis's queue has that. It cannot come to have it
/// meanwhile, so that what Audion's says is always before what stops it.
pub fn unless_queue_plays(tell: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let Some(me) = AURALIS.get() else { return tell() };
    let plays = me.queue_plays.read().unwrap();
    if *plays { Ok(()) } else { tell() }
}

/// Pauses Auralis's queue. False when that does not play.
pub fn pause_queue() -> bool {
    let me = AURALIS.get().filter(|_| queue_plays());
    me.map(|me| me.tell_queue(Message::Tap(queue::Tap::Pause))).is_some()
}

/// What an `<audio>` plays, for the few files the native engine cannot.
#[tauri::command]
pub fn auralis_webview_plays(
    url: Option<String>,
    position: f64,
    duration: Option<f64>,
    playing: bool,
    speed: f64,
) -> Result<(), String> {
    let me = auralis()?;
    let seen = url.as_deref().map(|path| Seen { path, position, duration, playing, speed });
    me.tracker.lock().unwrap().see(Player::Webview, seen, me);
    Ok(())
}

/// The play held open on the server, which reports go to.
struct Open {
    item: String,
    play_id: String,
    seq: u64,
    /// Seconds listened that the server has not taken yet.
    owed: f64,
    /// When the song's play that it stands for began. A repeat in the same play is another.
    song: Option<i64>,
}

impl Open {
    fn of(item: &str, plan: &Value, owed: f64) -> Option<Open> {
        let play_id = plan["progressTarget"]["playId"].as_str()?.to_string();
        Some(Open { item: item.to_string(), play_id, seq: 0, owed, song: None })
    }
}

/// Sends every plan and report, one at a time and in order.
async fn report(me: &'static Auralis, mut queue: mpsc::UnboundedReceiver<Job>) {
    let mut open: Option<Open> = None;
    while let Some(job) = queue.recv().await {
        match job {
            Job::Plan { item, reply } => {
                let plan = me.plan(&item).await;
                if let Ok(plan) = &plan {
                    open = Open::of(&item, plan, 0.0);
                }
                let _ = reply.send(plan);
            }
            // The songs were turned private since.
            Job::Report(Report { item, .. }) | Job::Song { play: plays::Play { item, .. }, .. }
                if is_song(&item) && !me.learns() => {}
            Job::Song { mut play, over } => {
                let same = open.as_mut().filter(|open| open.item == play.item);
                play.planned = same.is_some_and(|open| *open.song.get_or_insert(play.at) == play.at);
                let _ = me.plays.send(if over { plays::Told::Over(play) } else { plays::Told::Playing(play) });
            }
            Job::Report(report) => {
                if let Err(e) = send(me, &mut open, report).await {
                    tracing::warn!("[AURALIS] position not saved: {e}");
                }
            }
        }
    }
}

async fn send(me: &Auralis, open: &mut Option<Open>, report: Report) -> Result<(), String> {
    if open.as_ref().is_none_or(|open| open.item != report.item) {
        *open = Open::of(&report.item, &me.plan(&report.item).await?, 0.0);
    }
    if let Some(play) = open {
        play.owed += report.listened;
    }
    // A second try only after the server forgot the play: closed, idle too long, or restarted.
    for _ in 0..2 {
        let Some(play) = open.as_mut() else { return Err("the plan has no play".into()) };
        let body = json!({
            "playId": play.play_id,
            "seq": play.seq,
            "position": report.position,
            "listened": play.owed,
            "paused": report.paused,
        });
        play.seq += 1;
        match me.call(Method::POST, "/api/progress", Some(body)).await? {
            (200, _) => {
                play.owed = 0.0;
                return Ok(());
            }
            (404, _) => {
                let owed = play.owed;
                *open = Open::of(&report.item, &me.plan(&report.item).await?, owed);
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

/// Audio and covers. Search has covers of its own, for what the library lacks.
fn is_media(path: &str) -> bool {
    let bare = path.split('?').next().unwrap_or(path);
    bare.starts_with("/api/media/") || (bare.starts_with("/api/search/") && bare.ends_with("/art"))
}

/// Whether an answer about a sound or a cover is a page, and so from something on the way to Auralis, which has none.
fn is_page(content_type: Option<&str>) -> bool {
    content_type.is_some_and(|kind| kind.trim_start().to_ascii_lowercase().starts_with("text/html"))
}

async fn answer(me: &Auralis, mut stream: TcpStream) -> std::io::Result<()> {
    let Some(head) = read_head(&mut stream).await? else { return Ok(()) };
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (first.next().unwrap_or_default(), first.next().unwrap_or_default());
    let saved = me.saved();
    let Some(path) = target.strip_prefix(&format!("/{}", saved.secret)).filter(|p| is_media(p)) else {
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
    let kind = response.headers().get("content-type").and_then(|kind| kind.to_str().ok());
    if saved.server_queue && is_page(kind) {
        tracing::warn!("[AURALIS] media: a page came in its place");
        return plain(&mut stream, "502 Bad Gateway").await;
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_of_a_sign_in_is_read_by_older_and_newer_versions() {
        // As version 1.6.3-9 wrote it.
        let older = json!({
            "server": "https://auralis.example", "token": "t", "username": "Kara", "device_id": "d", "pending": null,
            "secret": "s", "port": 4100, "library": null, "songs_private": true,
        });
        let mut saved: Saved = serde_json::from_value(older).unwrap();
        assert_eq!((saved.token.as_deref(), saved.person.as_deref()), (Some("t"), None));
        assert!(saved.songs_private);
        saved.person = Some("kara".into());
        let mut newer = serde_json::to_value(&saved).unwrap();
        newer["mood"] = json!("calm");
        let saved: Saved = serde_json::from_value(newer).unwrap();
        assert_eq!((saved.port, saved.person.as_deref()), (4100, Some("kara")));
    }

    #[test]
    fn a_login_page_on_the_way_is_no_word_of_auralis_s() {
        assert!(is_refused(401, &json!({ "error": "unauthorized" }), true));
        assert!(!is_refused(401, &Value::Null, true));
        assert!(!is_refused(403, &json!({ "error": "forbidden" }), true));
        // Without the queue it is as it was.
        assert!(is_refused(401, &Value::Null, false));
        assert!(is_page(Some("text/html; charset=utf-8")) && is_page(Some("Text/HTML")));
        assert!(!is_page(Some("audio/flac")) && !is_page(Some("image/jpeg")) && !is_page(None));
    }

    #[test]
    fn songs_follow_by_themselves_unless_the_person_turned_that_off() {
        assert!(Saved::default().autoplays());
        for on in [true, false] {
            let autoplays = autoplays_in(&json!({ "autoplay": { "music": on, "podcasts": true } }));
            assert_eq!(Saved { autoplays, ..Saved::default() }.autoplays(), on);
        }
        assert_eq!(autoplays_in(&json!({ "error": "x" })), None);
    }

    #[test]
    fn the_session_says_whose_the_sign_in_is() {
        let recorded: Value = serde_json::from_str(include_str!("auralis/fixtures/session.json")).unwrap();
        let person = recorded["person"].as_str().unwrap();
        assert_eq!(person_in(200, &recorded).unwrap().as_deref(), Some(person));
        assert_eq!(person_in(200, &json!({ "rev": 1 })), Ok(None));
        assert_eq!(person_in(404, &json!({ "error": "not_found" })), Ok(None));
        // Nothing that is not the server's own answer says so.
        assert!(person_in(200, &Value::Null).is_err());
        assert!(person_in(503, &json!({ "error": "down" })).is_err());
    }
}
