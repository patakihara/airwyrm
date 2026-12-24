//! Songs played, told to the server once each is over, for what Home starts from. A play waits in
//! `auralis-plays.json` until the server has it, so one heard offline, or cut off by the app's end, is told
//! later. The server keeps one play of a song at a moment, so telling it twice adds nothing.
//!
//! Nothing here is on the way of playing: this task has its own queue, and what it cannot send waits.

use std::path::PathBuf;
use std::time::Duration;

use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::{Auralis, write_private};

const RETRY_EVERY: Duration = Duration::from_secs(5 * 60);
/// As many as the server takes at once.
const MOST_AT_ONCE: usize = 200;
const MOST_WAITING: usize = 10_000;

#[derive(Clone, Serialize, Deserialize)]
pub struct Play {
    pub item: String,
    /// When it began, in milliseconds since 1970.
    pub at: i64,
    /// Seconds spent playing it, by the clock.
    pub listened: f64,
    /// Where in it, in seconds, it was left. The server knows its length, and so whether it was skipped.
    pub position: f64,
    /// Whether the server planned it as it played, and so counted it already.
    pub planned: bool,
}

impl Play {
    fn body(&self) -> Option<Value> {
        let (source, id) = self.item.split_once(':')?;
        Some(json!({
            "ref": { "source": source, "id": id },
            "at": self.at,
            "listened": self.listened,
            "position": self.position,
            "planned": self.planned,
        }))
    }
}

pub enum Told {
    /// What plays, as if it were left now. Kept only for when the app ends before the song does.
    Playing(Play),
    Over(Play),
    /// What plays is not to be told.
    ForgetPlaying,
    /// Nor is anything that waits.
    Forget,
    /// The server may be there again.
    Retry,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    playing: Option<Play>,
    waiting: Vec<Play>,
}

pub async fn keep(me: &'static Auralis, mut told: mpsc::UnboundedReceiver<Told>, file: PathBuf) {
    let mut kept: Kept = std::fs::read(&file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let cut_off = kept.playing.take();
    kept.waiting.extend(cut_off);
    let mut tell_now = true;
    loop {
        if tell_now && !kept.waiting.is_empty() && me.learns() {
            tell(me, &mut kept.waiting).await;
            save(&file, &kept);
        }
        let next = if kept.waiting.is_empty() {
            told.recv().await
        } else {
            match tokio::time::timeout(RETRY_EVERY, told.recv()).await {
                Ok(next) => next,
                Err(_) => Some(Told::Retry),
            }
        };
        let Some(next) = next else { return };
        tell_now = matches!(next, Told::Over(_) | Told::Retry);
        match next {
            Told::Playing(play) => kept.playing = Some(play),
            Told::Over(play) => {
                kept.playing = None;
                kept.waiting.push(play);
                let over = kept.waiting.len().saturating_sub(MOST_WAITING);
                kept.waiting.drain(..over);
            }
            Told::ForgetPlaying => kept.playing = None,
            Told::Forget => kept = Kept::default(),
            Told::Retry => continue,
        }
        save(&file, &kept);
    }
}

fn save(file: &PathBuf, kept: &Kept) {
    if let Err(e) = write_private(file, kept) {
        tracing::error!("[AURALIS] could not keep the songs played: {e}");
    }
}

/// Takes out of `waiting` what the server has now.
async fn tell(me: &Auralis, waiting: &mut Vec<Play>) {
    while !waiting.is_empty() && me.learns() {
        let part = waiting.len().min(MOST_AT_ONCE);
        let plays: Vec<Value> = waiting[..part].iter().filter_map(Play::body).collect();
        match me.call(Method::POST, "/api/plays", Some(json!({ "plays": plays }))).await {
            Ok((200, _)) => {}
            // The same plays would be refused every time, and hold up the rest.
            Ok((400, _)) => tracing::warn!("[AURALIS] {part} plays were refused"),
            Ok((status, _)) => return tracing::warn!("[AURALIS] plays not taken: {status}"),
            Err(e) => return tracing::warn!("[AURALIS] plays wait: {e}"),
        }
        waiting.drain(..part);
    }
}
