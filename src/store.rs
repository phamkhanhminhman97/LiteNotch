//! Clipboard history in SQLite. Image bytes live in files next to the database.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Result, params, params_from_iter};

use crate::classify::{Kind, Query};

/// Characters of text loaded for a card. The full text is read again when pasting.
const PREVIEW_CHARS: usize = 600;

#[derive(Clone, Debug)]
pub struct Item {
    pub id: i64,
    pub kind: Kind,
    /// Unix seconds.
    pub ts: f64,
    pub app_id: String,
    /// Text, URL or colour string, file paths separated by newlines, or empty for an image.
    pub text: String,
    pub bytes: i64,
    pub pinned: bool,
}

pub struct NewItem<'a> {
    pub kind: Kind,
    pub ts: f64,
    pub app_id: &'a str,
    pub app_name: &'a str,
    pub text: &'a str,
    /// Folded copy of the text that searches run against.
    pub search: &'a str,
    pub hash: i64,
    pub bytes: i64,
    pub rtf: Option<&'a [u8]>,
    pub html: Option<&'a [u8]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub all: i64,
    pub pinned: i64,
    pub by_kind: [i64; 5],
}

pub struct Store {
    conn: Connection,
    dir: PathBuf,
}

impl Store {
    pub fn open(dir: &Path) -> Result<Store> {
        for sub in ["images", "thumbs"] {
            let _ = std::fs::create_dir_all(dir.join(sub));
        }
        let conn = Connection::open(dir.join("history.sqlite"))?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
        Store::with_connection(conn, dir.to_path_buf())
    }

    #[cfg(test)]
    fn in_memory() -> Store {
        Store::with_connection(
            Connection::open_in_memory().unwrap(),
            PathBuf::from("/nonexistent"),
        )
        .unwrap()
    }

    fn with_connection(conn: Connection, dir: PathBuf) -> Result<Store> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS items (
                id       INTEGER PRIMARY KEY AUTOINCREMENT,
                kind     INTEGER NOT NULL,
                ts       REAL NOT NULL,
                app_id   TEXT NOT NULL,
                app_name TEXT NOT NULL,
                text     TEXT NOT NULL,
                search   TEXT NOT NULL,
                hash     INTEGER NOT NULL,
                bytes    INTEGER NOT NULL,
                pinned   INTEGER NOT NULL DEFAULT 0,
                rtf      BLOB,
                html     BLOB
            );
            CREATE INDEX IF NOT EXISTS items_ts ON items(ts DESC);
            CREATE INDEX IF NOT EXISTS items_hash ON items(hash);",
        )?;
        Ok(Store { conn, dir })
    }

    pub fn image_path(&self, id: i64) -> PathBuf {
        self.dir.join("images").join(format!("{id}.png"))
    }

    pub fn thumb_path(&self, id: i64) -> PathBuf {
        self.dir.join("thumbs").join(format!("{id}.jpg"))
    }

    /// Adds an item, or moves an identical older one to the front. Returns (id, already existed).
    pub fn insert(&self, new: &NewItem) -> Result<(i64, bool)> {
        let existing: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM items WHERE hash = ?1 AND kind = ?2 LIMIT 1",
                params![new.hash, new.kind as i64],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            self.conn.execute(
                "UPDATE items SET ts = ?1, app_id = ?2, app_name = ?3 WHERE id = ?4",
                params![new.ts, new.app_id, new.app_name, id],
            )?;
            return Ok((id, true));
        }
        self.conn.execute(
            "INSERT INTO items (kind, ts, app_id, app_name, text, search, hash, bytes, rtf, html)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                new.kind as i64,
                new.ts,
                new.app_id,
                new.app_name,
                new.text,
                new.search,
                new.hash,
                new.bytes,
                new.rtf,
                new.html
            ],
        )?;
        Ok((self.conn.last_insert_rowid(), false))
    }

    /// Newest first. The text of each item is cut to a preview length.
    pub fn list(&self, query: &Query, limit: usize) -> Vec<Item> {
        let mut sql = format!(
            "SELECT id, kind, ts, app_id, substr(text, 1, {PREVIEW_CHARS}), bytes, pinned FROM items WHERE 1 = 1"
        );
        let mut args: Vec<Value> = Vec::new();
        if !query.kinds.is_empty() {
            let list: Vec<String> = query
                .kinds
                .iter()
                .map(|k| (*k as i64).to_string())
                .collect();
            sql.push_str(&format!(" AND kind IN ({})", list.join(",")));
        }
        if query.pinned {
            sql.push_str(" AND pinned = 1");
        }
        if let Some(app) = &query.app {
            sql.push_str(
                " AND (lower(app_name) LIKE ? ESCAPE '\\' OR lower(app_id) LIKE ? ESCAPE '\\')",
            );
            let pattern = like_pattern(app);
            args.push(Value::Text(pattern.clone()));
            args.push(Value::Text(pattern));
        }
        for word in query.text.split_whitespace() {
            sql.push_str(" AND search LIKE ? ESCAPE '\\'");
            args.push(Value::Text(like_pattern(word)));
        }
        sql.push_str(" ORDER BY ts DESC LIMIT ?");
        args.push(Value::Integer(limit as i64));

        let Ok(mut stmt) = self.conn.prepare_cached(&sql) else {
            return Vec::new();
        };
        let rows = stmt.query_map(params_from_iter(args), |row| {
            Ok(Item {
                id: row.get(0)?,
                kind: Kind::from_i64(row.get(1)?),
                ts: row.get(2)?,
                app_id: row.get(3)?,
                text: row.get(4)?,
                bytes: row.get(5)?,
                pinned: row.get::<_, i64>(6)? != 0,
            })
        });
        match rows {
            Ok(rows) => rows.filter_map(Result::ok).collect(),
            Err(_) => Vec::new(),
        }
    }

    pub fn full_text(&self, id: i64) -> Option<String> {
        self.conn
            .query_row("SELECT text FROM items WHERE id = ?1", params![id], |row| {
                row.get(0)
            })
            .optional()
            .ok()
            .flatten()
    }

    /// The rich text and HTML that were captured with a text item, if any.
    pub fn rich(&self, id: i64) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        self.conn
            .query_row(
                "SELECT rtf, html FROM items WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap_or((None, None))
    }

    pub fn set_pinned(&self, id: i64, pinned: bool) {
        let _ = self.conn.execute(
            "UPDATE items SET pinned = ?1 WHERE id = ?2",
            params![pinned as i64, id],
        );
    }

    pub fn touch(&self, id: i64, ts: f64) {
        let _ = self
            .conn
            .execute("UPDATE items SET ts = ?1 WHERE id = ?2", params![ts, id]);
    }

    pub fn delete(&self, id: i64) {
        let _ = self
            .conn
            .execute("DELETE FROM items WHERE id = ?1", params![id]);
    }

    pub fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        let Ok(mut stmt) = self
            .conn
            .prepare_cached("SELECT kind, COUNT(*), SUM(pinned) FROM items GROUP BY kind")
        else {
            return counts;
        };
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        });
        if let Ok(rows) = rows {
            for (kind, n, pinned) in rows.filter_map(Result::ok) {
                counts.all += n;
                counts.pinned += pinned;
                counts.by_kind[Kind::from_i64(kind) as usize] += n;
            }
        }
        counts
    }

    /// Drops unpinned items older than the cutoff, then the oldest unpinned ones beyond max_items.
    pub fn prune(&self, max_items: usize, cutoff_ts: f64) -> usize {
        let old = self
            .conn
            .execute(
                "DELETE FROM items WHERE pinned = 0 AND ts < ?1",
                params![cutoff_ts],
            )
            .unwrap_or(0);
        let extra = self
            .conn
            .execute(
                "DELETE FROM items WHERE pinned = 0 AND id NOT IN
                 (SELECT id FROM items WHERE pinned = 0 ORDER BY ts DESC LIMIT ?1)",
                params![max_items as i64],
            )
            .unwrap_or(0);
        old + extra
    }

    pub fn clear_unpinned(&self) -> usize {
        self.conn
            .execute("DELETE FROM items WHERE pinned = 0", [])
            .unwrap_or(0)
    }

    /// Removes image and thumbnail files whose item no longer exists.
    pub fn sweep_files(&self) {
        let ids: HashSet<i64> = match self.conn.prepare("SELECT id FROM items WHERE kind = ?1") {
            Ok(mut stmt) => match stmt.query_map(params![Kind::Image as i64], |row| row.get(0)) {
                Ok(rows) => rows.filter_map(Result::ok).collect(),
                Err(_) => return,
            },
            Err(_) => return,
        };
        for sub in ["images", "thumbs"] {
            let Ok(entries) = std::fs::read_dir(self.dir.join(sub)) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let id = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.parse::<i64>().ok());
                if id.is_none_or(|id| !ids.contains(&id)) {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
    }
}

fn like_pattern(fragment: &str) -> String {
    let mut out = String::with_capacity(fragment.len() + 2);
    out.push('%');
    for c in fragment.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::{content_hash, parse_query};

    fn add(store: &Store, kind: Kind, ts: f64, app: &str, text: &str) -> i64 {
        let lower = text.to_lowercase();
        let app_id = format!("com.example.{}", app.to_lowercase().replace(' ', ""));
        store
            .insert(&NewItem {
                kind,
                ts,
                app_id: &app_id,
                app_name: app,
                text,
                search: &lower,
                hash: content_hash(kind as u8, text.as_bytes()),
                bytes: text.len() as i64,
                rtf: None,
                html: None,
            })
            .unwrap()
            .0
    }

    #[test]
    fn insert_list_and_dedup() {
        let store = Store::in_memory();
        let a = add(&store, Kind::Text, 1.0, "Notes", "first");
        let b = add(
            &store,
            Kind::Link,
            2.0,
            "Google Chrome",
            "https://example.com",
        );
        let ids: Vec<i64> = store
            .list(&Query::default(), 10)
            .iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(ids, vec![b, a]);

        // Copying the same text again moves the old item to the front instead of adding a row.
        let again = add(&store, Kind::Text, 3.0, "Terminal", "first");
        assert_eq!(again, a);
        let items = store.list(&Query::default(), 10);
        assert_eq!(items.len(), 2);
        assert_eq!(
            (items[0].id, items[0].app_id.as_str()),
            (a, "com.example.terminal")
        );
        assert_eq!(
            store.counts(),
            Counts {
                all: 2,
                pinned: 0,
                by_kind: [1, 1, 0, 0, 0]
            }
        );
    }

    #[test]
    fn filters() {
        let store = Store::in_memory();
        add(&store, Kind::Text, 1.0, "Notes", "Sunset over the bay");
        add(
            &store,
            Kind::Link,
            2.0,
            "Google Chrome",
            "https://example.com/sunset",
        );
        let image = add(&store, Kind::Image, 3.0, "Google Chrome", "");
        add(&store, Kind::Text, 4.0, "Terminal", "100% done_now");

        let texts = |q: &str| -> Vec<String> {
            store
                .list(&parse_query(q), 10)
                .into_iter()
                .map(|i| i.text)
                .collect()
        };
        assert_eq!(
            texts("sunset"),
            vec!["https://example.com/sunset", "Sunset over the bay"]
        );
        assert_eq!(texts("@link sunset"), vec!["https://example.com/sunset"]);
        assert_eq!(texts("@chrome").len(), 2);
        assert_eq!(texts("@image").len(), 1);
        assert_eq!(texts("sunset bay"), vec!["Sunset over the bay"]);
        // LIKE wildcards in the query are matched literally.
        assert_eq!(texts("100%"), vec!["100% done_now"]);
        assert_eq!(texts("done_n"), vec!["100% done_now"]);
        assert!(texts("_").len() == 1);

        store.set_pinned(image, true);
        assert_eq!(store.list(&parse_query("@pin"), 10).len(), 1);
        assert_eq!(store.counts().pinned, 1);
    }

    #[test]
    fn preview_is_cut_but_full_text_is_kept() {
        let store = Store::in_memory();
        let long = "x".repeat(5000);
        let id = add(&store, Kind::Text, 1.0, "Notes", &long);
        assert_eq!(
            store.list(&Query::default(), 1)[0].text.len(),
            PREVIEW_CHARS
        );
        assert_eq!(store.full_text(id).unwrap().len(), 5000);
    }

    #[test]
    fn prune_keeps_pinned_and_newest() {
        let store = Store::in_memory();
        let old_pinned = add(&store, Kind::Text, 1.0, "Notes", "old pinned");
        store.set_pinned(old_pinned, true);
        add(&store, Kind::Text, 2.0, "Notes", "old");
        for i in 0..5 {
            add(
                &store,
                Kind::Text,
                100.0 + f64::from(i),
                "Notes",
                &format!("recent {i}"),
            );
        }
        // Cutoff removes "old", then the cap of 3 removes the two oldest recent ones.
        assert_eq!(store.prune(3, 50.0), 3);
        let left: Vec<String> = store
            .list(&Query::default(), 10)
            .into_iter()
            .map(|i| i.text)
            .collect();
        assert_eq!(left, vec!["recent 4", "recent 3", "recent 2", "old pinned"]);

        assert_eq!(store.clear_unpinned(), 3);
        assert_eq!(store.list(&Query::default(), 10).len(), 1);
    }

    #[test]
    fn rich_text_round_trip() {
        let store = Store::in_memory();
        let (id, _) = store
            .insert(&NewItem {
                kind: Kind::Text,
                ts: 1.0,
                app_id: "a",
                app_name: "A",
                text: "bold",
                search: "bold",
                hash: 1,
                bytes: 4,
                rtf: Some(b"{\\rtf1 bold}"),
                html: None,
            })
            .unwrap();
        let (rtf, html) = store.rich(id);
        assert_eq!(rtf.as_deref(), Some(&b"{\\rtf1 bold}"[..]));
        assert_eq!(html, None);
    }
}
