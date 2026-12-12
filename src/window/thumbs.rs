//! Hover previews that outlive the page: each window writes a small copy of its tabs'
//! last frames to the cache on close, so restored tabs that haven't loaded yet have one.
use gtk::{gdk, graphene, prelude::*};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Logical size of the hover card's preview (chrome/popup.rs): 320 wide, top 200 kept.
const W: f32 = 320.0;
const H: f32 = 200.0;
/// Files not rewritten for this long belong to tabs that are gone.
const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 3600);

fn dir() -> PathBuf {
    crate::xdg_dir("XDG_CACHE_HOME", ".cache").join("thumbs")
}

fn file(url: &str) -> PathBuf {
    use std::hash::{Hash, Hasher};
    // shortcut: DefaultHasher isn't promised stable across Rust releases; a toolchain bump only orphans old files
    let mut h = std::collections::hash_map::DefaultHasher::new();
    url.hash(&mut h);
    dir().join(format!("{:016x}.png", h.finish()))
}

pub fn load(url: &str) -> Option<gdk::Paintable> {
    gdk::Texture::from_filename(file(url)).ok().map(|t| t.upcast())
}

/// Scale each frame to the preview width (at the window's scale), crop to its height, save.
pub fn save(win: &gtk::Window, shots: &[(String, gdk::Paintable)]) {
    let Some(r) = win.renderer() else { return };
    let k = win.scale_factor() as f32;
    if std::fs::create_dir_all(dir()).is_err() {
        return;
    }
    for (url, p) in shots {
        let (pw, ph) = (p.intrinsic_width() as f32, p.intrinsic_height() as f32);
        if pw <= 0.0 || ph <= 0.0 {
            continue;
        }
        let (w, h) = (W * k, W * k * ph / pw);
        let snap = gtk::Snapshot::new();
        p.snapshot(&snap, w as f64, h as f64);
        let Some(node) = snap.to_node() else { continue };
        let tex = r.render_texture(&node, Some(&graphene::Rect::new(0.0, 0.0, w, h.min(H * k))));
        let _ = tex.save_to_png(file(url));
    }
    let old = |e: &std::fs::DirEntry| {
        e.metadata().and_then(|m| m.modified()).is_ok_and(|t| {
            SystemTime::now().duration_since(t).is_ok_and(|age| age > MAX_AGE)
        })
    };
    for e in std::fs::read_dir(dir()).into_iter().flatten().flatten() {
        if old(&e) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn same_url_same_file() {
        assert_eq!(super::file("https://a.org/"), super::file("https://a.org/"));
        assert_ne!(super::file("https://a.org/"), super::file("https://b.org/"));
    }
}
