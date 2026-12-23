//! Bookmarks and bookmark folders. Positions are contiguous within a folder.

use rusqlite::{params, params_from_iter, OptionalExtension, Transaction};
use serde::Serialize;

use super::{history::word_filter, Result, Store, StoreError};

/// Id of the "Bookmarks bar" folder.
pub const BOOKMARKS_BAR: i64 = 1;
/// Id of the "Other bookmarks" folder.
pub const OTHER_BOOKMARKS: i64 = 2;

/// Folders are kept at most this deep.
const MAX_DEPTH: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkNode {
    pub id: i64,
    pub parent: Option<i64>,
    pub title: String,
    pub url: Option<String>,
    pub folder: bool,
    pub children: Vec<BookmarkNode>,
}

struct Row {
    id: i64,
    parent: Option<i64>,
    title: String,
    url: Option<String>,
    folder: bool,
}

fn node(rows: &[Row], index: usize, depth: usize) -> BookmarkNode {
    let row = &rows[index];
    let children = if row.folder && depth < MAX_DEPTH {
        (0..rows.len()).filter(|&i| rows[i].parent == Some(row.id)).map(|i| node(rows, i, depth + 1)).collect()
    } else {
        Vec::new()
    };
    BookmarkNode {
        id: row.id,
        parent: row.parent,
        title: row.title.clone(),
        url: row.url.clone(),
        folder: row.folder,
        children,
    }
}

impl Store {
    /// The two root folders with everything inside them.
    pub fn bookmarks(&self) -> Result<Vec<BookmarkNode>> {
        let mut statement = self
            .conn
            .prepare("SELECT id, parent, title, url, folder FROM bookmarks ORDER BY parent, position, id")?;
        let rows = statement
            .query_map([], |r| {
                Ok(Row { id: r.get(0)?, parent: r.get(1)?, title: r.get(2)?, url: r.get(3)?, folder: r.get(4)? })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((0..rows.len()).filter(|&i| rows[i].parent.is_none()).map(|i| node(&rows, i, 0)).collect())
    }

    pub fn bookmark(&self, id: i64) -> Result<Option<BookmarkNode>> {
        Ok(self
            .conn
            .query_row("SELECT id, parent, title, url, folder FROM bookmarks WHERE id = ?1", [id], |r| {
                Ok(BookmarkNode {
                    id: r.get(0)?,
                    parent: r.get(1)?,
                    title: r.get(2)?,
                    url: r.get(3)?,
                    folder: r.get(4)?,
                    children: Vec::new(),
                })
            })
            .optional()?)
    }

    fn require_folder(&self, id: i64) -> Result<()> {
        match self.bookmark(id)? {
            Some(n) if n.folder => Ok(()),
            _ => Err(StoreError("no such bookmark folder".into())),
        }
    }

    fn insert(
        &self,
        parent: i64,
        index: Option<usize>,
        folder: bool,
        title: &str,
        url: Option<&str>,
        now: i64,
    ) -> Result<i64> {
        self.require_folder(parent)?;
        let tx = self.conn.unchecked_transaction()?;
        let position = place(&tx, parent, index)?;
        tx.execute(
            "INSERT INTO bookmarks(parent, position, folder, title, url, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![parent, position, folder, title, url, now],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(id)
    }

    pub fn add_bookmark(&self, parent: i64, index: Option<usize>, title: &str, url: &str, now: i64) -> Result<i64> {
        if url.is_empty() {
            return Err(StoreError("a bookmark needs an address".into()));
        }
        self.insert(parent, index, false, title, Some(url), now)
    }

    pub fn add_folder(&self, parent: i64, index: Option<usize>, title: &str, now: i64) -> Result<i64> {
        self.insert(parent, index, true, title, None, now)
    }

    /// Changes the title, and the address of a bookmark.
    pub fn update_bookmark(&self, id: i64, title: &str, url: Option<&str>) -> Result<()> {
        if is_root(id) {
            return Err(StoreError("this folder cannot be renamed".into()));
        }
        let node = self.bookmark(id)?.ok_or_else(|| StoreError("no such bookmark".into()))?;
        let url = if node.folder { None } else { url.filter(|u| !u.is_empty()).map(str::to_string).or(node.url) };
        self.conn.execute("UPDATE bookmarks SET title = ?2, url = ?3 WHERE id = ?1", params![id, title, url])?;
        Ok(())
    }

    /// Moves a bookmark or folder to position `index` of folder `parent`.
    pub fn move_bookmark(&self, id: i64, parent: i64, index: Option<usize>) -> Result<()> {
        if is_root(id) {
            return Err(StoreError("this folder cannot be moved".into()));
        }
        self.require_folder(parent)?;
        // A folder cannot go into itself or one of its own folders.
        let mut at = Some(parent);
        for _ in 0..=MAX_DEPTH {
            match at {
                Some(a) if a == id => return Err(StoreError("a folder cannot contain itself".into())),
                Some(a) => at = self.bookmark(a)?.and_then(|n| n.parent),
                None => break,
            }
        }
        let (old_parent, old_position): (i64, i64) = self
            .conn
            .query_row("SELECT parent, position FROM bookmarks WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?
            .ok_or_else(|| StoreError("no such bookmark".into()))?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("UPDATE bookmarks SET parent = NULL, position = -1 WHERE id = ?1", [id])?;
        tx.execute(
            "UPDATE bookmarks SET position = position - 1 WHERE parent = ?1 AND position > ?2",
            params![old_parent, old_position],
        )?;
        let position = place(&tx, parent, index)?;
        tx.execute("UPDATE bookmarks SET parent = ?2, position = ?3 WHERE id = ?1", params![id, parent, position])?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes a bookmark, or a folder with its contents.
    pub fn delete_bookmark(&self, id: i64) -> Result<()> {
        if is_root(id) {
            return Err(StoreError("this folder cannot be deleted".into()));
        }
        let Some((parent, position)) = self
            .conn
            .query_row("SELECT parent, position FROM bookmarks WHERE id = ?1", [id], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .optional()?
        else {
            return Ok(());
        };
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM bookmarks WHERE id = ?1", [id])?;
        tx.execute(
            "UPDATE bookmarks SET position = position - 1 WHERE parent = ?1 AND position > ?2",
            params![parent, position],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The bookmark for exactly this address, if any.
    pub fn bookmark_for(&self, url: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .prepare_cached("SELECT id FROM bookmarks WHERE url = ?1 ORDER BY id LIMIT 1")?
            .query_row([url], |r| r.get(0))
            .optional()?)
    }

    /// Bookmarks (not folders) matching all words.
    pub fn search_bookmarks(&self, search: &str, limit: usize) -> Result<Vec<BookmarkNode>> {
        let words: Vec<&str> = search.split_whitespace().collect();
        let mut values = Vec::new();
        let filter = word_filter("url", "title", &words, &mut values);
        let sql = format!(
            "SELECT id, parent, title, url FROM bookmarks WHERE folder = 0{filter} ORDER BY id DESC LIMIT {limit}"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(params_from_iter(values), |r| {
            Ok(BookmarkNode {
                id: r.get(0)?,
                parent: r.get(1)?,
                title: r.get(2)?,
                url: r.get(3)?,
                folder: false,
                children: Vec::new(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn is_root(id: i64) -> bool {
    id == BOOKMARKS_BAR || id == OTHER_BOOKMARKS
}

/// Makes room in `parent` and returns the position to insert at.
fn place(tx: &Transaction<'_>, parent: i64, index: Option<usize>) -> Result<i64> {
    let count: i64 = tx.query_row("SELECT COUNT(*) FROM bookmarks WHERE parent = ?1", [parent], |r| r.get(0))?;
    let position = index.map_or(count, |i| (i as i64).min(count));
    tx.execute(
        "UPDATE bookmarks SET position = position + 1 WHERE parent = ?1 AND position >= ?2",
        params![parent, position],
    )?;
    Ok(position)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(nodes: &[BookmarkNode]) -> Vec<&str> {
        nodes.iter().map(|n| n.title.as_str()).collect()
    }

    #[test]
    fn folders_order_move_delete() {
        let s = Store::open_in_memory().unwrap();
        let a = s.add_bookmark(BOOKMARKS_BAR, None, "a", "https://a.example/", 0).unwrap();
        let folder = s.add_folder(BOOKMARKS_BAR, None, "f", 0).unwrap();
        s.add_bookmark(BOOKMARKS_BAR, Some(0), "first", "https://first.example/", 0).unwrap();
        let tree = s.bookmarks().unwrap();
        assert_eq!(titles(&tree), ["Bookmarks bar", "Other bookmarks"]);
        assert_eq!(titles(&tree[0].children), ["first", "a", "f"]);

        s.move_bookmark(a, folder, None).unwrap();
        s.move_bookmark(folder, BOOKMARKS_BAR, Some(0)).unwrap();
        let tree = s.bookmarks().unwrap();
        assert_eq!(titles(&tree[0].children), ["f", "first"]);
        assert_eq!(titles(&tree[0].children[0].children), ["a"]);

        let inner = s.add_folder(folder, None, "inner", 0).unwrap();
        assert!(s.move_bookmark(folder, inner, None).is_err(), "no cycles");
        assert!(s.move_bookmark(folder, folder, None).is_err());
        assert!(s.delete_bookmark(BOOKMARKS_BAR).is_err());
        assert!(s.add_bookmark(a, None, "x", "https://x.example/", 0).is_err(), "not a folder");

        assert_eq!(s.bookmark_for("https://a.example/").unwrap(), Some(a));
        s.delete_bookmark(folder).unwrap();
        assert_eq!(s.bookmark_for("https://a.example/").unwrap(), None, "contents go with the folder");
        assert_eq!(titles(&s.bookmarks().unwrap()[0].children), ["first"]);
        assert!(s.bookmark(inner).unwrap().is_none());
    }

    #[test]
    fn update_and_search() {
        let s = Store::open_in_memory().unwrap();
        let a = s.add_bookmark(OTHER_BOOKMARKS, None, "Rust", "https://rust-lang.org/", 0).unwrap();
        s.update_bookmark(a, "Rust home", Some("")).unwrap();
        let n = s.bookmark(a).unwrap().unwrap();
        assert_eq!((n.title.as_str(), n.url.as_deref()), ("Rust home", Some("https://rust-lang.org/")));
        assert_eq!(s.search_bookmarks("home rust", 10).unwrap().len(), 1);
        assert!(s.search_bookmarks("python", 10).unwrap().is_empty());
        // Positions stay contiguous after moving within one folder.
        let b = s.add_bookmark(OTHER_BOOKMARKS, None, "B", "https://b.example/", 0).unwrap();
        s.move_bookmark(b, OTHER_BOOKMARKS, Some(0)).unwrap();
        assert_eq!(titles(&s.bookmarks().unwrap()[1].children), ["B", "Rust home"]);
        s.move_bookmark(b, OTHER_BOOKMARKS, Some(99)).unwrap();
        assert_eq!(titles(&s.bookmarks().unwrap()[1].children), ["Rust home", "B"]);
    }
}
