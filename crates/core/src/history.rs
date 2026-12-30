//! The last clips, kept in SQLite on this device only.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OptionalExtension, Result, params};

use crate::MAX_BYTES;

const KEEP: u32 = 200;
/// A list needs only the start of a long clip.
const PREVIEW_CHARS: u32 = 300;

pub struct History(Mutex<Connection>);

/// A saved clip, with its text cut short for a list.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: i64,
    /// Where it was copied, such as `iPhone`.
    pub source: String,
    pub preview: String,
    /// UTC, as `YYYY-MM-DD HH:MM:SS`.
    pub copied_at: String,
}

impl History {
    /// Can share its file with `Devices`.
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        // Overwrites deleted text in the file, so cleared clips cannot be recovered from it.
        db.pragma_update(None, "secure_delete", true)?;
        // AUTOINCREMENT never reuses an ID, so an old list cannot point to a newer clip.
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS clips (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                source TEXT NOT NULL,
                text TEXT NOT NULL,
                copied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            )",
        )?;
        Ok(Self(Mutex::new(db)))
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Saves a clip as the newest. An older copy of the same text moves up instead of
    /// appearing twice, and the newest one stays as it is.
    pub(crate) fn add(&self, source: &str, text: &str) -> Result<()> {
        if text.trim().is_empty() || text.len() > MAX_BYTES {
            return Ok(());
        }
        let mut db = self.db();
        let change = db.transaction()?;
        let newest: Option<String> = change
            .query_row("SELECT text FROM clips ORDER BY id DESC LIMIT 1", (), |r| {
                r.get(0)
            })
            .optional()?;
        if newest.as_deref() == Some(text) {
            return Ok(());
        }
        change.execute("DELETE FROM clips WHERE text = ?1", params![text])?;
        change.execute(
            "INSERT INTO clips (source, text) VALUES (?1, ?2)",
            params![source, text],
        )?;
        change.execute(
            "DELETE FROM clips WHERE id NOT IN (SELECT id FROM clips ORDER BY id DESC LIMIT ?1)",
            params![KEEP],
        )?;
        change.commit()
    }

    /// Clips that contain `words`, newest first. An empty search finds everything.
    // ponytail: ignores case for A to Z only, like SQLite. Compare in Rust if É must match é.
    pub fn search(&self, words: &str) -> Result<Vec<Clip>> {
        let db = self.db();
        let mut query = db.prepare(
            "SELECT id, source, substr(text, 1, ?2), copied_at FROM clips
             WHERE instr(lower(text), lower(?1)) > 0 ORDER BY id DESC",
        )?;
        query
            .query_map(params![words, PREVIEW_CHARS], |row| {
                Ok(Clip {
                    id: row.get(0)?,
                    source: row.get(1)?,
                    preview: row.get(2)?,
                    copied_at: row.get(3)?,
                })
            })?
            .collect()
    }

    /// The whole text of a clip, unless it is gone.
    pub fn text(&self, id: i64) -> Result<Option<String>> {
        self.db()
            .query_row("SELECT text FROM clips WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .optional()
    }

    pub fn clear(&self) -> Result<()> {
        self.db().execute("DELETE FROM clips", ())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(history: &History, words: &str) -> Vec<String> {
        let clips = history.search(words).unwrap();
        clips.into_iter().map(|c| c.preview).collect()
    }

    fn history() -> History {
        History::open(":memory:".as_ref()).unwrap()
    }

    #[test]
    fn search_finds_text_as_typed() {
        let history = history();
        for text in ["Buy MILK", "100% sure", "1000 sure", "اردو متن"] {
            history.add("Mac", text).unwrap();
        }
        assert_eq!(found(&history, "milk"), ["Buy MILK"]);
        assert_eq!(found(&history, "100%"), ["100% sure"], "% is no wildcard");
        assert_eq!(found(&history, "متن"), ["اردو متن"]);
        assert_eq!(found(&history, "'; DROP TABLE clips; --"), [""; 0]);
        assert_eq!(found(&history, "").len(), 4);
    }

    #[test]
    fn keeps_the_newest_200_without_repeats() {
        let history = history();
        for n in 0..=200 {
            history.add("Mac", &format!("clip {n}")).unwrap();
        }
        let all = found(&history, "");
        assert_eq!((all.len(), all[0].as_str()), (200, "clip 200"));
        assert_eq!(found(&history, "clip 0"), [""; 0], "the oldest is gone");

        history.add("Mac", "clip 5").unwrap();
        let all = found(&history, "");
        assert_eq!((all.len(), all[0].as_str()), (200, "clip 5"));

        history.add("iPhone", "clip 5").unwrap();
        assert_eq!(history.search("").unwrap()[0].source, "Mac");
    }

    #[test]
    fn skips_blank_and_oversized_text_and_shortens_only_the_list() {
        let history = history();
        history.add("Mac", " \n\t").unwrap();
        history.add("Mac", &"x".repeat(MAX_BYTES + 1)).unwrap();
        assert_eq!(history.search("").unwrap(), []);

        let long = "é".repeat(5000);
        history.add("Mac", &long).unwrap();
        let clip = &history.search("").unwrap()[0];
        assert_eq!(clip.preview.chars().count(), 300);
        assert_eq!(history.text(clip.id).unwrap(), Some(long));
    }

    #[test]
    fn clearing_wipes_the_text_from_the_file_and_never_reuses_an_id() {
        let path = std::env::temp_dir().join(format!("cliplilt-hist-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let on_disk = |text: &[u8]| {
            let file = std::fs::read(&path).unwrap();
            file.windows(text.len()).any(|w| w == text)
        };
        let history = History::open(&path).unwrap();
        history.add("Mac", "find-me-on-disk").unwrap();
        let id = history.search("").unwrap()[0].id;
        assert!(on_disk(b"find-me-on-disk"));

        history.clear().unwrap();
        assert!(!on_disk(b"find-me-on-disk"));
        history.add("Mac", "after").unwrap();
        assert_eq!(history.text(id).unwrap(), None);
        drop(history); // Windows cannot delete an open file.
        std::fs::remove_file(&path).unwrap();
    }
}
