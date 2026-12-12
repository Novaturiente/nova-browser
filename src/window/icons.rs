//! Site icons from Chromium's own favicon store (`<profile>/Default/Favicons`), which CEF
//! fills for every page it ever loaded: tabs that haven't loaded yet and palette rows
//! (history, bookmarks, quickmarks) get an icon without visiting the site again.
use gtk::{gdk, glib};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::cell::RefCell;
use std::collections::HashMap;

thread_local! {
    static DB: RefCell<Option<Connection>> = const { RefCell::new(None) };
    // shortcut: misses are remembered until restart; a site first visited later gets its
    // icon from the tab's own download, not from here
    static SEEN: RefCell<HashMap<String, Option<gdk::Texture>>> = RefCell::new(HashMap::new());
}

/// The icon Chromium stored for `url`, else one stored for another page of its origin.
pub fn lookup(url: &str) -> Option<gdk::Texture> {
    let origin = origin(url)?;
    if let Some(t) = SEEN.with_borrow(|m| m.get(url).cloned()) {
        return t;
    }
    let png = DB.with_borrow_mut(|db| {
        if db.is_none() {
            let path = crate::xdg_dir("XDG_DATA_HOME", ".local/share").join("Default/Favicons");
            *db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok();
        }
        query(db.as_ref()?, url, &origin)
    });
    let tex = png.and_then(|b| gdk::Texture::from_bytes(&glib::Bytes::from_owned(b)).ok());
    SEEN.with_borrow_mut(|m| m.insert(url.to_string(), tex.clone()));
    tex
}

/// Exact page first, else the icon most pages of the origin use (a login page can carry
/// another site's icon); the bitmap nearest 32 px.
fn query(db: &Connection, url: &str, origin: &str) -> Option<Vec<u8>> {
    const SQL: &str = "SELECT b.image_data FROM
           (SELECT icon_id, max(page_url = ?3) AS exact, count(*) AS n FROM icon_mapping
            WHERE page_url >= ?1 AND page_url < ?2 GROUP BY icon_id) m
         JOIN favicon_bitmaps b ON b.icon_id = m.icon_id
         WHERE length(b.image_data) > 0
         ORDER BY m.exact DESC, m.n DESC, abs(b.width - 32), b.last_updated DESC LIMIT 1";
    // [origin/, origin0): every page under the origin, using the page_url index
    let lo = format!("{origin}/");
    let hi = format!("{origin}0");
    db.query_row(SQL, [&lo, &hi, &url.to_string()], |r| r.get(0)).optional().ok().flatten()
}

/// "scheme://host[:port]" of an http(s) URL.
fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    (matches!(scheme, "http" | "https") && !host.is_empty()).then(|| format!("{scheme}://{host}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_and_query() {
        assert_eq!(origin("https://a.org/x?y").as_deref(), Some("https://a.org"));
        assert_eq!(origin("http://h:8080").as_deref(), Some("http://h:8080"));
        assert_eq!(origin("data:text/html,x"), None);
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE icon_mapping(id INTEGER PRIMARY KEY, page_url TEXT, icon_id INTEGER);
             CREATE TABLE favicon_bitmaps(id INTEGER PRIMARY KEY, icon_id INTEGER, last_updated INTEGER,
               image_data BLOB, width INTEGER);
             INSERT INTO icon_mapping VALUES (1, 'https://a.org/', 1), (2, 'https://a.org/p', 2),
               (3, 'https://a.org.evil/', 3), (4, 'https://a.org/r', 2);
             INSERT INTO favicon_bitmaps VALUES (1, 1, 0, x'01', 16), (2, 1, 0, x'02', 32),
               (3, 2, 0, x'03', 16), (4, 3, 0, x'04', 32);",
        )
        .unwrap();
        // exact page wins over a better size elsewhere on the origin
        assert_eq!(query(&db, "https://a.org/p", "https://a.org"), Some(vec![3]));
        // other page of the origin: the icon most of its pages use; never another host
        assert_eq!(query(&db, "https://a.org/q", "https://a.org"), Some(vec![3]));
        // the exact page's own icon: its bitmap nearest 32 px
        assert_eq!(query(&db, "https://a.org/", "https://a.org"), Some(vec![2]));
        assert_eq!(query(&db, "https://b.org/", "https://b.org"), None);
    }
}
