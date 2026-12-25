//! Clipboard history, shelf and tasks in SQLite. Image bytes live in files next to the database.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Result, params, params_from_iter};

use crate::classify::{Kind, Query};

const FILE: &str = "history.sqlite";
/// Characters of text loaded for a card. The full text is read again when pasting.
const PREVIEW_CHARS: usize = 600;
/// Files the shelf holds. Adding more takes the oldest ones off.
const MAX_SHELF: i64 = 60;
const MAX_TASK_CHARS: usize = 200;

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

#[derive(Clone, Debug, PartialEq)]
pub struct ShelfItem {
    pub id: i64,
    pub path: String,
    /// The file is no longer where it was, and could not be found elsewhere.
    pub missing: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: i64,
    pub text: String,
    pub done: bool,
}

pub struct Store {
    conn: Connection,
    dir: PathBuf,
}

impl Store {
    /// Opens the database. One that SQLite cannot read is renamed and kept, and a new one starts.
    pub fn open(dir: &Path) -> Result<Store> {
        let opened = Store::open_file(dir);
        let damaged = opened.as_ref().err().is_some_and(|error| {
            matches!(
                error.sqlite_error_code(),
                Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
            )
        });
        if !damaged {
            return opened;
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        for suffix in ["", "-wal", "-shm"] {
            let name = format!("{FILE}{suffix}");
            let _ = std::fs::rename(dir.join(&name), dir.join(format!("damaged-{stamp}-{name}")));
        }
        Store::open_file(dir)
    }

    fn open_file(dir: &Path) -> Result<Store> {
        for sub in ["images", "thumbs"] {
            let _ = std::fs::create_dir_all(dir.join(sub));
        }
        let conn = Connection::open(dir.join(FILE))?;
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
            CREATE INDEX IF NOT EXISTS items_hash ON items(hash);
            CREATE TABLE IF NOT EXISTS shelf (
                id       INTEGER PRIMARY KEY AUTOINCREMENT,
                path     TEXT NOT NULL UNIQUE,
                bookmark BLOB,
                ts       REAL NOT NULL,
                removed  REAL
            );
            CREATE TABLE IF NOT EXISTS tasks (
                id      INTEGER PRIMARY KEY AUTOINCREMENT,
                text    TEXT NOT NULL,
                created REAL NOT NULL,
                done    REAL,
                removed REAL
            );",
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

    /// Files on the shelf, the newest first.
    pub fn shelf(&self) -> Vec<ShelfItem> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT id, path FROM shelf WHERE removed IS NULL ORDER BY ts DESC, id DESC",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map([], |row| {
            Ok(ShelfItem {
                id: row.get(0)?,
                path: row.get(1)?,
                missing: false,
            })
        });
        rows.map_or_else(|_| Vec::new(), |rows| rows.filter_map(Result::ok).collect())
    }

    /// Puts a file at the front of the shelf, whether or not it was there before.
    pub fn shelf_add(&self, path: &str, bookmark: Option<&[u8]>, ts: f64) {
        let _ = self.conn.execute(
            "INSERT INTO shelf (path, bookmark, ts) VALUES (?1, ?2, ?3)
             ON CONFLICT(path) DO UPDATE SET bookmark = ?2, ts = ?3, removed = NULL",
            params![path, bookmark, ts],
        );
        let _ = self.conn.execute(
            "UPDATE shelf SET removed = ?1 WHERE removed IS NULL AND id NOT IN
             (SELECT id FROM shelf WHERE removed IS NULL ORDER BY ts DESC, id DESC LIMIT ?2)",
            params![ts, MAX_SHELF],
        );
    }

    pub fn shelf_bookmark(&self, id: i64) -> Option<Vec<u8>> {
        self.conn
            .query_row(
                "SELECT bookmark FROM shelf WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .ok()
            .flatten()
    }

    /// The file was found at a new path.
    pub fn shelf_moved(&self, id: i64, path: &str) {
        let _ = self.conn.execute(
            "UPDATE OR REPLACE shelf SET path = ?1 WHERE id = ?2",
            params![path, id],
        );
    }

    /// Marks items as removed at the given time. They stay in the table so they can come back.
    pub fn shelf_remove(&self, ids: &[i64], ts: f64) {
        for id in ids {
            let _ = self.conn.execute(
                "UPDATE shelf SET removed = ?1 WHERE id = ?2",
                params![ts, id],
            );
        }
    }

    pub fn shelf_has_removed(&self, since: f64) -> bool {
        self.conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM shelf WHERE removed >= ?1)",
                params![since],
                |row| row.get(0),
            )
            .unwrap_or(false)
    }

    pub fn shelf_restore_removed(&self) {
        let _ = self.conn.execute("UPDATE shelf SET removed = NULL", []);
    }

    /// Deletes the removed items and returns their paths.
    pub fn shelf_forget_removed(&self) -> Vec<String> {
        let Ok(mut stmt) = self
            .conn
            .prepare_cached("DELETE FROM shelf WHERE removed IS NOT NULL RETURNING path")
        else {
            return Vec::new();
        };
        let rows = stmt.query_map([], |row| row.get(0));
        rows.map_or_else(|_| Vec::new(), |rows| rows.filter_map(Result::ok).collect())
    }

    /// Open tasks, the oldest first, then the ones completed since the given time.
    pub fn tasks(&self, done_since: f64) -> Vec<Task> {
        let Ok(mut stmt) = self.conn.prepare_cached(
            "SELECT id, text, done IS NOT NULL FROM tasks
             WHERE removed IS NULL AND (done IS NULL OR done >= ?1)
             ORDER BY done IS NOT NULL, done DESC, created, id",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map(params![done_since], |row| {
            Ok(Task {
                id: row.get(0)?,
                text: row.get(1)?,
                done: row.get(2)?,
            })
        });
        rows.map_or_else(|_| Vec::new(), |rows| rows.filter_map(Result::ok).collect())
    }

    /// Adds a task on one line. Returns false for blank text.
    pub fn add_task(&self, text: &str, ts: f64) -> bool {
        let words: Vec<&str> = text.split_whitespace().collect();
        let line: String = words.join(" ").chars().take(MAX_TASK_CHARS).collect();
        !line.is_empty()
            && self
                .conn
                .execute(
                    "INSERT INTO tasks (text, created) VALUES (?1, ?2)",
                    params![line, ts],
                )
                .is_ok()
    }

    /// Completes a task at the given time, or opens it again.
    pub fn set_task_done(&self, id: i64, done: Option<f64>) {
        let _ = self.conn.execute(
            "UPDATE tasks SET done = ?1 WHERE id = ?2",
            params![done, id],
        );
    }

    /// Marks a task as removed at the given time. It stays in the table so it can come back.
    pub fn remove_task(&self, id: i64, ts: f64) {
        let _ = self.conn.execute(
            "UPDATE tasks SET removed = ?1 WHERE id = ?2",
            params![ts, id],
        );
    }

    pub fn remove_done_tasks(&self, ts: f64) {
        let _ = self.conn.execute(
            "UPDATE tasks SET removed = ?1 WHERE done IS NOT NULL AND removed IS NULL",
            params![ts],
        );
    }

    pub fn has_removed_tasks(&self, since: f64) -> bool {
        self.conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM tasks WHERE removed >= ?1)",
                params![since],
                |row| row.get(0),
            )
            .unwrap_or(false)
    }

    /// Brings back what the last removal took.
    pub fn restore_tasks(&self) {
        let _ = self.conn.execute(
            "UPDATE tasks SET removed = NULL WHERE removed = (SELECT MAX(removed) FROM tasks)",
            [],
        );
    }

    /// Deletes removed tasks, and the ones completed before the cutoff.
    pub fn prune_tasks(&self, cutoff_ts: f64) {
        let _ = self.conn.execute(
            "DELETE FROM tasks WHERE removed IS NOT NULL OR done < ?1",
            params![cutoff_ts],
        );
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

    #[test]
    fn a_damaged_database_is_kept_aside() {
        let dir = std::env::temp_dir().join(format!("lite-notch-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "not a database, just some text".repeat(40)).unwrap();
        let store = Store::open(&dir).unwrap();
        assert!(store.add_task("works again", 0.0));
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().any(|n| n.starts_with("damaged-")), "{names:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn shelf_keeps_order_and_gives_back_what_was_removed() {
        let store = Store::in_memory();
        let paths = |store: &Store| -> Vec<String> {
            store.shelf().into_iter().map(|item| item.path).collect()
        };
        for (i, path) in ["/a", "/b", "/c"].iter().enumerate() {
            store.shelf_add(path, Some(b"mark"), i as f64);
        }
        assert_eq!(paths(&store), ["/c", "/b", "/a"]);
        // Dropping a file again moves it to the front.
        store.shelf_add("/a", None, 5.0);
        assert_eq!(paths(&store), ["/a", "/c", "/b"]);

        let first = store.shelf()[0].id;
        store.shelf_remove(&[first], 10.0);
        assert_eq!(paths(&store), ["/c", "/b"]);
        assert!(store.shelf_has_removed(10.0));
        assert!(!store.shelf_has_removed(11.0));
        store.shelf_restore_removed();
        assert_eq!(paths(&store), ["/a", "/c", "/b"]);

        store.shelf_remove(&[first], 20.0);
        assert_eq!(store.shelf_forget_removed(), ["/a"]);
        store.shelf_restore_removed();
        assert_eq!(paths(&store), ["/c", "/b"]);
    }

    #[test]
    fn shelf_takes_the_oldest_off_when_full() {
        let store = Store::in_memory();
        for i in 0..MAX_SHELF + 2 {
            store.shelf_add(&format!("/{i}"), None, i as f64);
        }
        let items = store.shelf();
        assert_eq!(items.len() as i64, MAX_SHELF);
        assert_eq!(items.last().unwrap().path, "/2");
    }

    #[test]
    fn a_moved_file_replaces_an_older_entry_for_its_new_path() {
        let store = Store::in_memory();
        store.shelf_add("/new", None, 1.0);
        store.shelf_add("/old", None, 2.0);
        let moved = store.shelf()[0].id;
        store.shelf_moved(moved, "/new");
        let items = store.shelf();
        assert_eq!((items.len(), items[0].id), (1, moved));
    }

    #[test]
    fn tasks_list_open_ones_first_and_hide_old_completed_ones() {
        let store = Store::in_memory();
        assert!(!store.add_task("   ", 0.0));
        for (i, text) in ["  buy   milk ", "ship", "call"].iter().enumerate() {
            assert!(store.add_task(text, i as f64));
        }
        let texts = |since: f64| -> Vec<(String, bool)> {
            store
                .tasks(since)
                .into_iter()
                .map(|t| (t.text, t.done))
                .collect()
        };
        let id = store.tasks(0.0)[0].id;
        store.set_task_done(id, Some(100.0));
        let order = [("ship", false), ("call", false), ("buy milk", true)]
            .map(|(text, done)| (text.to_string(), done));
        assert_eq!(texts(50.0), order);
        assert_eq!(texts(200.0), order[..2]);
        store.set_task_done(id, None);
        assert_eq!(texts(200.0)[0].0, "buy milk");
        store.set_task_done(id, Some(300.0));
        store.remove_done_tasks(400.0);
        assert_eq!(texts(0.0).len(), 2);
        assert!(store.has_removed_tasks(400.0) && !store.has_removed_tasks(401.0));

        // Undo takes back the last removal only.
        let ship = store.tasks(0.0)[0].id;
        store.remove_task(ship, 500.0);
        store.restore_tasks();
        assert_eq!(texts(0.0).len(), 2);
        store.restore_tasks();
        assert_eq!(texts(0.0).len(), 3);
        store.remove_task(ship, 600.0);
        store.prune_tasks(350.0);
        store.restore_tasks();
        assert_eq!(texts(0.0), [("call".to_string(), false)]);
    }
}
