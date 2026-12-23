//! The Netscape bookmark file format that every browser imports and exports.

use crate::store::{BookmarkNode, Result, Store, BOOKMARKS_BAR, OTHER_BOOKMARKS};

/// Largest file we read.
pub const MAX_IMPORT_BYTES: usize = 10 * 1024 * 1024;
const MAX_ITEMS: usize = 20_000;

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn write_node(out: &mut String, node: &BookmarkNode, depth: usize) {
    let pad = "    ".repeat(depth);
    if node.folder {
        let toolbar = if node.id == BOOKMARKS_BAR { " PERSONAL_TOOLBAR_FOLDER=\"true\"" } else { "" };
        out.push_str(&format!("{pad}<DT><H3{toolbar}>{}</H3>\n{pad}<DL><p>\n", escape(&node.title)));
        for child in &node.children {
            write_node(out, child, depth + 1);
        }
        out.push_str(&format!("{pad}</DL><p>\n"));
    } else if let Some(url) = &node.url {
        out.push_str(&format!("{pad}<DT><A HREF=\"{}\">{}</A>\n", escape(url), escape(&node.title)));
    }
}

/// `roots` as returned by [`Store::bookmarks`].
pub fn export(roots: &[BookmarkNode]) -> String {
    let mut out = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
         <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
         <TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n",
    );
    for root in roots {
        if root.id == OTHER_BOOKMARKS {
            for child in &root.children {
                write_node(&mut out, child, 1);
            }
        } else {
            write_node(&mut out, root, 1);
        }
    }
    out.push_str("</DL><p>\n");
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Link { title: String, url: String },
    Folder { title: String, toolbar: bool, children: Vec<Item> },
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The value of attribute `name` in a tag's inside (`A HREF="..."`).
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name).map(|i| i + from) {
        let before_ok = i == 0 || lower.as_bytes()[i - 1].is_ascii_whitespace();
        let rest = tag[i + name.len()..].trim_start();
        if before_ok {
            if let Some(rest) = rest.strip_prefix('=') {
                let rest = rest.trim_start();
                let value = match rest.chars().next() {
                    Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
                    _ => rest.split_ascii_whitespace().next().unwrap_or(""),
                };
                return Some(unescape(value));
            }
        }
        from = i + name.len();
    }
    None
}

/// A list being filled, with its folder heading (title, is the toolbar).
type Level = (Option<(String, bool)>, Vec<Item>);

/// Parses a bookmark file into a tree. Only http(s) links are kept.
pub fn parse(html: &str) -> Vec<Item> {
    // Each level is the list being filled; `pending` is a folder heading whose
    // <DL> has not opened yet.
    let mut stack: Vec<Level> = vec![(None, Vec::new())];
    let mut pending: Option<(String, bool)> = None;
    let mut count = 0;
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('>') else { break };
        let tag = &rest[..close];
        rest = &rest[close + 1..];
        let name = tag.split_ascii_whitespace().next().unwrap_or("").to_ascii_uppercase();
        // Text up to the next tag.
        let text = || unescape(rest.split('<').next().unwrap_or("").trim());
        match name.as_str() {
            "H3" => {
                let toolbar = attribute(tag, "personal_toolbar_folder").is_some_and(|v| v.eq_ignore_ascii_case("true"));
                pending = Some((text(), toolbar));
            }
            "DL" => {
                if let Some(folder) = pending.take() {
                    stack.push((Some(folder), Vec::new()));
                } else {
                    // The outermost list, or a list without a heading.
                    stack.push((None, Vec::new()));
                }
            }
            "/DL" => {
                if stack.len() > 1 {
                    let (folder, children) = stack.pop().expect("checked");
                    let parent = &mut stack.last_mut().expect("root stays").1;
                    match folder {
                        Some((title, toolbar)) => parent.push(Item::Folder { title, toolbar, children }),
                        None => parent.extend(children),
                    }
                }
            }
            "A" => {
                if let Some(url) = attribute(tag, "href") {
                    let lower = url.to_ascii_lowercase();
                    if (lower.starts_with("http://") || lower.starts_with("https://")) && count < MAX_ITEMS {
                        count += 1;
                        let title = Some(text()).filter(|t| !t.is_empty()).unwrap_or_else(|| url.clone());
                        stack.last_mut().expect("root stays").1.push(Item::Link { title, url });
                    }
                }
            }
            _ => {}
        }
    }
    // Close lists left open by truncated files.
    while stack.len() > 1 {
        let (folder, children) = stack.pop().expect("checked");
        let parent = &mut stack.last_mut().expect("root stays").1;
        match folder {
            Some((title, toolbar)) => parent.push(Item::Folder { title, toolbar, children }),
            None => parent.extend(children),
        }
    }
    stack.pop().map(|(_, items)| items).unwrap_or_default()
}

fn insert(store: &Store, parent: i64, items: &[Item], now: i64, added: &mut usize) -> Result<()> {
    for item in items {
        match item {
            Item::Link { title, url } => {
                store.add_bookmark(parent, None, title, url, now)?;
                *added += 1;
            }
            Item::Folder { title, children, .. } => {
                let folder = store.add_folder(parent, None, title, now)?;
                insert(store, folder, children, now, added)?;
            }
        }
    }
    Ok(())
}

/// Adds a bookmark file: its toolbar folder goes into the bookmarks bar, the
/// rest into "Other bookmarks". Returns the number of bookmarks added.
pub fn import(store: &Store, html: &str, now: i64) -> Result<usize> {
    let mut added = 0;
    for item in parse(html) {
        match &item {
            Item::Folder { toolbar: true, children, .. } => insert(store, BOOKMARKS_BAR, children, now, &mut added)?,
            _ => insert(store, OTHER_BOOKMARKS, std::slice::from_ref(&item), now, &mut added)?,
        }
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_then_import_round_trips() {
        let a = Store::open_in_memory().unwrap();
        a.add_bookmark(BOOKMARKS_BAR, None, "A & <B>", "https://a.example/?x=1&y=\"2\"", 0).unwrap();
        let f = a.add_folder(BOOKMARKS_BAR, None, "Folder", 0).unwrap();
        a.add_bookmark(f, None, "Deep", "https://deep.example/", 0).unwrap();
        a.add_bookmark(OTHER_BOOKMARKS, None, "Other", "https://o.example/", 0).unwrap();
        let html = export(&a.bookmarks().unwrap());

        let b = Store::open_in_memory().unwrap();
        assert_eq!(import(&b, &html, 0).unwrap(), 3);
        let strip = |mut nodes: Vec<BookmarkNode>| {
            fn clear(n: &mut BookmarkNode) {
                n.id = 0;
                n.parent = None;
                n.children.iter_mut().for_each(clear);
            }
            nodes.iter_mut().for_each(clear);
            nodes
        };
        assert_eq!(strip(a.bookmarks().unwrap()), strip(b.bookmarks().unwrap()));
    }

    #[test]
    fn tolerates_other_browsers_and_junk() {
        let html = "<DL><p><DT><A HREF='https://x.example/'>X</a><DT><A href=javascript:alert(1)>bad</A>\
                    <DT><H3 ADD_DATE=\"1\">Open</H3><DL><p><DT><A HREF=\"http://y.example/\"></A>";
        let items = parse(html);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0], Item::Link { title: "X".into(), url: "https://x.example/".into() });
        match &items[1] {
            Item::Folder { title, children, .. } => {
                assert_eq!(title, "Open");
                assert_eq!(children, &[Item::Link { title: "http://y.example/".into(), url: "http://y.example/".into() }]);
            }
            other => panic!("{other:?}"),
        }
        assert!(parse("<p>not bookmarks &bogus; <<<").is_empty());
        assert_eq!(unescape("a &amp; b &#65; &#x42; &nope; &"), "a & b A B &nope; &");
    }
}
