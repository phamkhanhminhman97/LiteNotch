//! Clipboard history, shelf and tasks in SQLite. Image bytes live in files next to the database.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::types::Value;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Result, params, params_from_iter};

use crate::classify::{Kind, Query};

const FILE: &str = "history.sqlite";
/// Holds the copies of images that were dragged into other apps, each in a folder named after the
/// time of the drag in milliseconds.
const DRAGGED: &str = "dragged";
/// How long such a copy is kept while nobody changes it.
const DRAGGED_SECONDS: f64 = 7.0 * 86_400.0;
/// Characters of text loaded for a card. The full text is read again when pasting.
const PREVIEW_CHARS: usize = 600;
/// Files the shelf holds. Adding more takes the oldest ones off.
const MAX_SHELF: i64 = 60;
const MAX_TASK_CHARS: usize = 2000;
/// How long a write waits for a program that has the database locked. The app stands still
/// meanwhile.
const LOCK_WAIT: Duration = Duration::from_millis(250);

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
    /// Opens the database. One that SQLite cannot read is renamed and kept along with the files it
    /// lists, and a new one starts.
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
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let (log, index) = (format!("{FILE}-wal"), format!("{FILE}-shm"));
        // The new database does not know the old pictures, so sweep_files would delete any that
        // stayed behind. The folders therefore go first, and nothing starts over without them.
        for name in ["images", "thumbs", "shelf", FILE, &log, &index] {
            let from = dir.join(name);
            let aside = dir.join(format!("damaged-{stamp}-{name}"));
            if from.exists() && std::fs::rename(from, aside).is_err() {
                return opened;
            }
        }
        Store::open_file(dir)
    }

    fn open_file(dir: &Path) -> Result<Store> {
        for sub in ["images", "thumbs"] {
            let _ = std::fs::create_dir_all(dir.join(sub));
        }
        let conn = Connection::open(dir.join(FILE))?;
        conn.busy_timeout(LOCK_WAIT)?;
        // Without secure_delete, deleted text stays readable in the file.
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA secure_delete = ON;",
        )?;
        let store = Store::with_connection(conn, dir.to_path_buf())?;
        // Up to 0.2.0 deleted text stayed in unused pages, so an older file is written anew once.
        // Without enough room on the disk that waits until the next launch.
        let version = store
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0));
        if version == Ok(0) {
            let _ = store.conn.execute_batch("VACUUM; PRAGMA user_version = 1;");
            store.empty_log();
        }
        Ok(store)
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
            // The same words may have been copied with other formatting this time.
            self.conn.execute(
                "UPDATE items SET ts = ?1, app_id = ?2, app_name = ?3, rtf = ?4, html = ?5
                 WHERE id = ?6",
                params![new.ts, new.app_id, new.app_name, new.rtf, new.html, id],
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

    /// Newest first. Text is cut to a preview length, except for the paths of copied files.
    pub fn list(&self, query: &Query, limit: usize) -> Vec<Item> {
        let mut sql = format!(
            "SELECT id, kind, ts, app_id,
             CASE kind WHEN {} THEN text ELSE substr(text, 1, {PREVIEW_CHARS}) END,
             bytes, pinned FROM items WHERE 1 = 1",
            Kind::Files as i64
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
        self.empty_log();
    }

    /// Moves everything out of SQLite's write-ahead log, which still holds what was just deleted.
    fn empty_log(&self) {
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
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
        let cleared = self
            .conn
            .execute("DELETE FROM items WHERE pinned = 0", [])
            .unwrap_or(0);
        self.empty_log();
        cleared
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
        self.shelf_make_room();
    }

    /// Takes the oldest files off a shelf that holds too many. Undo does not offer them again,
    /// which the time zero tells.
    fn shelf_make_room(&self) {
        let _ = self.conn.execute(
            "UPDATE shelf SET removed = 0 WHERE removed IS NULL AND id NOT IN
             (SELECT id FROM shelf WHERE removed IS NULL ORDER BY ts DESC, id DESC LIMIT ?1)",
            params![MAX_SHELF],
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

    pub fn shelf_set_bookmark(&self, id: i64, bookmark: &[u8]) {
        let _ = self.conn.execute(
            "UPDATE shelf SET bookmark = ?1 WHERE id = ?2",
            params![bookmark, id],
        );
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
        let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
        let _ = self.conn.execute(
            &format!(
                "UPDATE shelf SET removed = ?1 WHERE id IN ({})",
                ids.join(",")
            ),
            params![ts],
        );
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

    /// Puts back what was removed, as far as there is room.
    pub fn shelf_restore_removed(&self) {
        let _ = self
            .conn
            .execute("UPDATE shelf SET removed = NULL WHERE removed > 0", []);
        self.shelf_make_room();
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

    /// Makes a copy of an image for another app. Programs save their changes to the file they were
    /// given, and those must not reach the history.
    pub fn image_to_drag(&self, id: i64, now: f64) -> Option<PathBuf> {
        let stamp = (now * 1000.0) as u64;
        let folder = self.dir.join(DRAGGED).join(stamp.to_string());
        std::fs::create_dir_all(&folder).ok()?;
        let copy = folder.join("Image.png");
        std::fs::copy(self.image_path(id), &copy).ok()?;
        // As long as the file keeps this time, nobody has changed it.
        let file = std::fs::File::options().write(true).open(&copy).ok()?;
        file.set_modified(UNIX_EPOCH + Duration::from_millis(stamp))
            .ok()?;
        Some(copy)
    }

    /// Removes image and thumbnail files whose item no longer exists, and old copies of dragged
    /// images.
    pub fn sweep_files(&self, now: f64) {
        self.sweep_dragged(now);
        let ids: Result<HashSet<i64>> = self
            .conn
            .prepare("SELECT id FROM items WHERE kind = ?1")
            .and_then(|mut stmt| {
                stmt.query_map(params![Kind::Image as i64], |row| row.get(0))?
                    .collect()
            });
        // A list that broke off would cost the pictures of all items after that point.
        let Ok(ids) = ids else { return };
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

    /// Removes the copies nobody changed. A folder where something was edited or added belongs to
    /// the person.
    fn sweep_dragged(&self, now: f64) {
        let folders = std::fs::read_dir(self.dir.join(DRAGGED));
        for folder in folders.into_iter().flatten().flatten() {
            let stamp = folder.file_name().to_str().and_then(|s| s.parse().ok());
            let Some(stamp) = stamp.map(Duration::from_millis) else {
                continue;
            };
            if now - stamp.as_secs_f64() < DRAGGED_SECONDS {
                continue;
            }
            let untouched = |file: std::fs::DirEntry| {
                let modified = file.metadata().and_then(|meta| meta.modified());
                modified.is_ok_and(|time| time == UNIX_EPOCH + stamp)
            };
            let files = std::fs::read_dir(folder.path());
            if files.is_ok_and(|mut files| files.all(|file| file.is_ok_and(untouched))) {
                let _ = std::fs::remove_dir_all(folder.path());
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

    fn scratch(name: &str) -> PathBuf {
        let name = format!("lite-notch-store-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn add_image(store: &Store, ts: f64) -> i64 {
        let id = add(store, Kind::Image, ts, "Photos", &format!("image {ts}"));
        std::fs::write(store.image_path(id), "png").unwrap();
        std::fs::write(store.thumb_path(id), "jpg").unwrap();
        id
    }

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
        let dir = scratch("damaged");
        let store = Store::open(&dir).unwrap();
        let id = add_image(&store, 1.0);
        drop(store);
        std::fs::create_dir_all(dir.join("shelf/1-0")).unwrap();
        std::fs::write(dir.join("shelf/1-0/photo.heic"), "kept").unwrap();
        std::fs::write(dir.join(FILE), "not a database, just some text".repeat(40)).unwrap();

        let store = Store::open(&dir).unwrap();
        assert!(store.add_task("works again", 0.0));
        // The app tidies up right after it opened the database.
        store.sweep_files(0.0);
        let kept = |name: &str| {
            let entries = std::fs::read_dir(&dir).unwrap().flatten();
            let mut aside = entries.filter(|entry| {
                let entry = entry.file_name().to_string_lossy().into_owned();
                entry.starts_with("damaged-") && entry.ends_with(&format!("-{name}"))
            });
            aside.next().map(|entry| entry.path())
        };
        assert!(kept(FILE).is_some());
        let picture = kept("images").unwrap().join(format!("{id}.png"));
        assert_eq!(std::fs::read(picture).unwrap(), b"png");
        assert!(kept("shelf").unwrap().join("1-0/photo.heic").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_list_read_in_part_costs_no_pictures() {
        let dir = scratch("bad-page");
        let store = Store::open(&dir).unwrap();
        let mut pictures = Vec::new();
        for n in 0..400 {
            if n % 20 == 0 {
                pictures.push(add_image(&store, f64::from(n)));
            } else {
                let text = format!("{n} {}", "word ".repeat(60));
                add(&store, Kind::Text, f64::from(n), "Notes", &text);
            }
        }
        drop(store);
        // Overwrites the header of one leaf page in the middle of the table.
        let mut bytes = std::fs::read(dir.join(FILE)).unwrap();
        let page = usize::from(u16::from_be_bytes([bytes[16], bytes[17]]));
        let middle = b"205 word ";
        let hit = bytes
            .windows(middle.len())
            .enumerate()
            .filter(|(_, part)| part == middle)
            .map(|(at, _)| at / page * page)
            .find(|start| bytes[*start] == 0x0D)
            .unwrap();
        bytes[hit..hit + 64].fill(0xAB);
        std::fs::write(dir.join(FILE), bytes).unwrap();

        let store = Store::open(&dir).unwrap();
        store.sweep_files(0.0);
        let left = pictures.iter().filter(|id| store.image_path(**id).exists());
        assert_eq!(left.count(), pictures.len());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_dragged_image_is_a_copy_that_stays_once_changed() {
        const DAY: f64 = 86_400.0;
        let dir = scratch("dragged");
        let store = Store::open(&dir).unwrap();
        let id = add_image(&store, 1.0);
        let start = 1_798_190_333.125;
        let drag = |at: f64| store.image_to_drag(id, at).unwrap();
        let (untouched, edited, joined) = (drag(start), drag(start + 1.0), drag(start + 2.0));
        std::fs::write(&edited, "drawn on").unwrap();
        std::fs::write(joined.with_file_name("export.jpg"), "another").unwrap();
        assert_eq!(std::fs::read(store.image_path(id)).unwrap(), b"png");

        store.sweep_files(start + DAY);
        assert!(untouched.exists());
        store.delete(id);
        store.sweep_files(start + 8.0 * DAY);
        assert!(!store.image_path(id).exists());
        assert!(!untouched.parent().unwrap().exists());
        assert_eq!(std::fs::read(&edited).unwrap(), b"drawn on");
        assert!(joined.exists() && joined.with_file_name("export.jpg").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn deleted_text_is_gone_from_the_disk() {
        let dir = scratch("deleted");
        let store = Store::open(&dir).unwrap();
        let secret = b"not-a-real-key-4242";
        let on_disk = || {
            let files = std::fs::read_dir(&dir).unwrap().flatten();
            files
                .filter_map(|entry| std::fs::read(entry.path()).ok())
                .any(|bytes| bytes.windows(secret.len()).any(|part| part == secret))
        };
        let secret = std::str::from_utf8(secret).unwrap();
        for (n, text) in [secret.to_string(), format!("{secret} ").repeat(3000)]
            .iter()
            .enumerate()
        {
            let id = add(&store, Kind::Text, n as f64, "Safari", text);
            assert!(on_disk());
            store.delete(id);
            assert!(!on_disk(), "delete, {} bytes", text.len());
            add(&store, Kind::Text, n as f64, "Safari", text);
            store.clear_unpinned();
            assert!(!on_disk(), "clear, {} bytes", text.len());
        }
        // What an older version deleted goes when the file is opened for the first time.
        store
            .conn
            .execute_batch("PRAGMA secure_delete = OFF; PRAGMA user_version = 0;")
            .unwrap();
        add(
            &store,
            Kind::Text,
            9.0,
            "Safari",
            &format!("{secret} ").repeat(3000),
        );
        store.clear_unpinned();
        drop(store);
        assert!(on_disk());
        drop(Store::open(&dir).unwrap());
        assert!(!on_disk());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn copying_again_takes_the_formatting_of_the_last_copy() {
        let store = Store::in_memory();
        let copy = |ts: f64, rtf: Option<&[u8]>| {
            let new = NewItem {
                kind: Kind::Text,
                ts,
                app_id: "a",
                app_name: "A",
                text: "bold",
                search: "bold",
                hash: 1,
                bytes: 4,
                rtf,
                html: None,
            };
            store.insert(&new).unwrap().0
        };
        let id = copy(1.0, None);
        assert_eq!(copy(2.0, Some(b"{\\rtf1 bold}")), id);
        assert!(store.rich(id).0.is_some());
        copy(3.0, None);
        assert_eq!(store.rich(id), (None, None));
    }

    #[test]
    fn a_list_of_files_is_not_cut() {
        let store = Store::in_memory();
        let paths: Vec<String> = (0..80).map(|n| format!("/Users/a/photo {n}.jpg")).collect();
        add(&store, Kind::Files, 1.0, "Finder", &paths.join("\n"));
        let text = store.list(&Query::default(), 1).remove(0).text;
        assert_eq!(text.lines().count(), paths.len());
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
        // Making room is not a removal that Undo would take back.
        assert!(!store.shelf_has_removed(1.0));
        store.shelf_restore_removed();
        assert_eq!(store.shelf().len() as i64, MAX_SHELF);

        // Files that came after a removal count too when it is undone.
        let all: Vec<i64> = items.iter().map(|item| item.id).collect();
        store.shelf_remove(&all, 100.0);
        store.shelf_add("/new", None, 101.0);
        store.shelf_restore_removed();
        let items = store.shelf();
        assert_eq!(
            (items.len() as i64, items[0].path.as_str()),
            (MAX_SHELF, "/new")
        );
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
        let link = format!("https://example.com/?key={}", "x".repeat(400));
        assert!(store.add_task(&link, 0.0));
        assert_eq!(store.tasks(0.0)[0].text, link);
        store.remove_task(store.tasks(0.0)[0].id, 1.0);
        store.prune_tasks(0.0);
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
