//! New episodes of the podcasts that a person follows, which Android shows as notifications. Android runs this about
//! once an hour (`AuralisNews.kt`), also while the app is closed. The server says what is new, and the same each time for
//! a week, so what was told of is kept here.

use std::time::Duration;

use futures::StreamExt;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::files::{file_of, read_kept, write_private};
use super::library::Ref;
use super::{AURALIS, Auralis, car, offline, outside};

const NEW: &str = "/api/feed/new";
/// How long the covers may take, which are shown where they come in time.
const COVERS_TAKE: Duration = Duration::from_secs(15);
/// How long the server may take to say what the queue plays next.
const QUEUE_TAKES: Duration = Duration::from_secs(60);
/// For how long it is kept what was told of: longer than the server names an episode, in milliseconds.
const KEPT_FOR: i64 = 30 * 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Episode {
    #[serde(rename = "ref")]
    id: Ref,
    title: String,
    /// The podcast.
    sub: Option<String>,
    art: Option<String>,
    #[serde(rename = "publishedAt")]
    at: i64,
}

/// An episode that the person was told of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Told {
    id: String,
    /// Of a YouTube channel's, the id changes once the server has the file of it.
    name: String,
    at: i64,
}

impl From<&Episode> for Told {
    fn from(it: &Episode) -> Told {
        Told { id: it.id.key(), name: format!("{}\n{}", it.sub.as_deref().unwrap_or(""), it.title), at: it.at }
    }
}

fn read(answer: &Value) -> Option<Vec<Episode>> {
    let items = answer["items"].as_array()?;
    Some(items.iter().filter_map(|item| Episode::deserialize(item).ok()).collect())
}

/// Those of `all` to tell of, the oldest first, and what was told of from then on. `told` is None at the very first look,
/// when what there is was there before anyone asked to be told.
fn news(all: &[Episode], told: Option<Vec<Told>>, now: i64) -> (Vec<Episode>, Vec<Told>) {
    let is_first = told.is_none();
    let mut told = told.unwrap_or_default();
    told.retain(|one| one.at > now - KEPT_FOR);
    let mut fresh = vec![];
    for it in all.iter().rev() {
        let one = Told::from(it);
        if told.iter().any(|known| known.id == one.id || known.name == one.name) {
            continue;
        }
        told.push(one);
        if !is_first {
            fresh.push(it.clone());
        }
    }
    (fresh, told)
}

/// What to show: the `fresh` ones, and the ids of `all` that are news still, or null when nobody knows.
async fn look(me: &Auralis) -> Option<Value> {
    let saved = me.saved();
    let person = saved.token.and(saved.person)?;
    let all = match me.call(Method::GET, NEW, None).await {
        Ok((200, answer)) => read(&answer)?,
        // An older server, or one that is away: it is asked again in an hour.
        _ => return None,
    };
    if me.saved().person.as_ref() != Some(&person) {
        return None;
    }
    let file = file_of(me.file.parent()?, "news", &person);
    let kept = read_kept(&file);
    let told = Vec::<Told>::deserialize(&kept["told"]).ok();
    let (fresh, told) = news(&all, told, chrono::Utc::now().timestamp_millis());
    let mut shown = vec![];
    let covers = futures::stream::iter(&fresh).then(|it| async move {
        let cover = car::cover_of(me, it.art.as_deref()?).await?;
        Some((it.id.key(), cover))
    });
    let covers: Vec<(String, String)> = tokio::time::timeout(COVERS_TAKE, covers.filter_map(std::future::ready).collect())
        .await
        .unwrap_or_default();
    for it in &fresh {
        let id = it.id.key();
        let cover = covers.iter().find(|(of, _)| *of == id).map(|(_, cover)| cover);
        shown.push(json!({ "id": id, "podcast": it.sub, "title": it.title, "at": it.at, "cover": cover }));
    }
    if let Err(e) = write_private(&file, &json!({ "told": told })) {
        // Told now, each would be told again every hour.
        tracing::error!("[AURALIS] new episodes are not told of, as that could not be noted: {e}");
        return None;
    }
    Some(json!({ "fresh": shown, "still": all.iter().map(|it| it.id.key()).collect::<Vec<_>>() }))
}

/// Android has the app look for news, and is told once that is done. `tells` is whether the person wants to hear of new
/// episodes. False when nothing here can look.
pub(super) fn check(tells: bool) -> bool {
    let Some(me) = AURALIS.get() else { return false };
    tauri::async_runtime::spawn(async move {
        let found = if tells { look(me).await } else { None };
        // The queue may have moved on elsewhere, and what was heard may be due to go.
        let _ = tokio::time::timeout(QUEUE_TAKES, offline::ahead::look(me)).await;
        outside::tell(json!({ "type": "news", "found": found }));
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    /// The newest first, as the server has them.
    fn answer(items: &[(&str, &str, i64)]) -> Vec<Episode> {
        let item = |(id, title, ago): &(&str, &str, i64)| {
            json!({ "ref": { "source": "abs", "id": id }, "kind": "episode", "title": title, "sub": "Slow Burn",
                "art": null, "publishedAt": NOW - ago * 3_600_000 })
        };
        read(&json!({ "items": items.iter().map(item).collect::<Vec<_>>() })).unwrap()
    }

    fn titles(found: &[Episode]) -> Vec<&str> {
        found.iter().map(|it| it.title.as_str()).collect()
    }

    #[test]
    fn the_first_look_tells_of_nothing_and_each_one_after_it_is_told_once() {
        let (fresh, told) = news(&answer(&[("a", "One", 20)]), None, NOW);
        assert_eq!(titles(&fresh), [""; 0]);
        let all = answer(&[("c", "Three", 0), ("b", "Two", 1), ("a", "One", 20)]);
        let (fresh, told) = news(&all, Some(told), NOW);
        assert_eq!(titles(&fresh), ["Two", "Three"]);
        assert!(news(&all, Some(told), NOW).0.is_empty());
    }

    #[test]
    fn with_nothing_new_at_the_first_look_the_next_episode_is_told_of() {
        let (_, told) = news(&[], None, NOW);
        assert_eq!(titles(&news(&answer(&[("a", "One", 0)]), Some(told), NOW).0), ["One"]);
    }

    #[test]
    fn an_episode_under_another_id_is_the_same_one() {
        let (_, told) = news(&answer(&[("youtube-x", "One", 2)]), Some(vec![]), NOW);
        assert!(news(&answer(&[("e1", "One", 2)]), Some(told), NOW).0.is_empty());
    }

    #[test]
    fn what_was_told_of_long_ago_is_forgotten() {
        let old = Told { id: "abs:z".into(), name: "x".into(), at: NOW - KEPT_FOR - 1 };
        assert!(news(&[], Some(vec![old]), NOW).1.is_empty());
    }
}
