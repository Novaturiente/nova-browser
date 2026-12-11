//! Split view: two tabs shown as one, side by side or stacked, with a divider to drag.
//! window.rs owns the list of splits and decides what shows; this holds a split's
//! widgets and the pure bookkeeping (a pair stays next to each other in the tab list).
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

pub const CSS: &str = "
window.nova .nova-split > separator { background: var(--colors-tabs-bar-bg, #555); min-width: 4px; min-height: 4px; }
window.nova .nova-pane-ring { border: 2px solid color-mix(in srgb, var(--colors-tabs-indicator-start, #48f) 75%, transparent); }
window.nova .nova-pane-grip { padding: 5px 10px; }
window.nova .nova-pane-grip > box { min-width: 40px; min-height: 5px; border-radius: 3px;
  background: rgba(128,128,128,.55); box-shadow: 0 0 0 1px rgba(0,0,0,.25); }
window.nova .nova-pane-grip:hover > box { background: rgba(160,160,160,.9); }
window.nova .nova-dropzone { border-radius: 10px;
  background: color-mix(in srgb, var(--colors-tabs-indicator-start, #48f) 25%, transparent);
  box-shadow: inset 0 0 0 2px color-mix(in srgb, var(--colors-tabs-indicator-start, #48f) 80%, transparent); }
";

/// One split: tabs `a` (left or top pane, first half of the tab pill) and `b`.
/// Cheap to clone (widget refs).
#[derive(Clone)]
pub struct Split {
    pub a: u64,
    pub b: u64,
    pub stacked: bool,
    /// divider position as a share of the width (height); GTK keeps it on resize
    pub frac: Rc<Cell<f64>>,
    pub paned: gtk::Paned,
    /// per pane: the overlay holding the page's frame, its focus ring and its grip
    pub panes: [gtk::Overlay; 2],
    rings: [gtk::Box; 2],
    pub grips: [gtk::Box; 2],
}

impl Split {
    pub fn new(a: u64, b: u64, stacked: bool, frac: f64) -> Split {
        let o = if stacked { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal };
        let paned = gtk::Paned::new(o);
        paned.add_css_class("nova-split");
        paned.set_wide_handle(true);
        paned.set_shrink_start_child(false);
        paned.set_shrink_end_child(false);
        paned.set_hexpand(true);
        paned.set_vexpand(true);
        let mk = || {
            let pane = gtk::Overlay::new();
            pane.set_size_request(120, 120);
            let ring = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            ring.add_css_class("nova-pane-ring");
            ring.set_can_target(false);
            ring.set_visible(false);
            pane.add_overlay(&ring);
            let grip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            grip.add_css_class("nova-pane-grip");
            grip.append(&gtk::Box::new(gtk::Orientation::Horizontal, 0));
            grip.set_halign(gtk::Align::Center);
            grip.set_valign(gtk::Align::Start);
            grip.set_cursor_from_name(Some("grab"));
            grip.set_tooltip_text(Some("Drag onto the tab bar to unsplit, or onto the other side to swap"));
            pane.add_overlay(&grip);
            (pane, ring, grip)
        };
        let (p0, r0, g0) = mk();
        let (p1, r1, g1) = mk();
        paned.set_start_child(Some(&p0));
        paned.set_end_child(Some(&p1));
        let frac = Rc::new(Cell::new(frac.clamp(0.1, 0.9)));
        // first allocation: put the divider at `frac`; after that the user's drags set it
        let placed = Rc::new(Cell::new(false));
        let (f, pl) = (frac.clone(), placed.clone());
        paned.add_tick_callback(move |p, _| {
            let size = if p.orientation() == gtk::Orientation::Vertical { p.height() } else { p.width() };
            if size <= 0 {
                return gtk::glib::ControlFlow::Continue;
            }
            p.set_position((f.get() * size as f64).round() as i32);
            pl.set(true);
            gtk::glib::ControlFlow::Break
        });
        let f = frac.clone();
        paned.connect_position_notify(move |p| {
            let size = if p.orientation() == gtk::Orientation::Vertical { p.height() } else { p.width() };
            if placed.get() && size > 0 {
                f.set((p.position() as f64 / size as f64).clamp(0.1, 0.9));
                crate::session::dirty();
            }
        });
        Split { a, b, stacked, frac, paned, panes: [p0, p1], rings: [r0, r1], grips: [g0, g1] }
    }

    /// Other tab of the pair, if `key` is in it.
    pub fn mate(&self, key: u64) -> Option<u64> {
        match key {
            k if k == self.a => Some(self.b),
            k if k == self.b => Some(self.a),
            _ => None,
        }
    }

    /// Put the two pages' frames in their panes (moving them from wherever they are)
    /// and ring the focused one.
    pub fn place(&self, frames: [gtk::Widget; 2], focused: u64) {
        for (pane, f) in self.panes.iter().zip(frames) {
            if f.parent().as_ref() != Some(pane.upcast_ref()) {
                detach(&f);
                pane.set_child(Some(&f));
            }
        }
        for (ring, k) in self.rings.iter().zip([self.a, self.b]) {
            ring.set_visible(k == focused);
        }
    }

    /// Let go of both frames (they get a new parent when shown again).
    pub fn take_apart(&self) {
        for p in &self.panes {
            p.set_child(None::<&gtk::Widget>);
        }
        if let Some(st) = self.paned.parent().and_downcast::<gtk::Stack>() {
            st.remove(&self.paned);
        }
    }

    /// Which pane (0, 1) `w` sits in, if any.
    pub fn pane_of(&self, w: &gtk::Widget) -> Option<usize> {
        self.panes.iter().position(|p| w == p.upcast_ref::<gtk::Widget>() || w.is_ancestor(p))
    }
}

/// Take a page frame out of its parent: the pages stack or a split pane.
pub fn detach(w: &gtk::Widget) {
    let Some(parent) = w.parent() else { return };
    if let Some(st) = parent.downcast_ref::<gtk::Stack>() {
        st.remove(w);
    } else if let Some(o) = parent.downcast_ref::<gtk::Overlay>().filter(|o| o.child().as_ref() == Some(w)) {
        o.set_child(None::<&gtk::Widget>);
    }
}

/// Keep each pair next to each other: `b` moves right after `a` (pairs whose tabs are
/// gone are skipped). `key` gives an item's tab key.
pub fn adjacent<T>(items: &mut Vec<T>, key: impl Fn(&T) -> u64, pairs: &[(u64, u64)]) {
    for &(a, b) in pairs {
        let (Some(ia), Some(ib)) = (items.iter().position(|t| key(t) == a), items.iter().position(|t| key(t) == b)) else {
            continue;
        };
        if ib == ia + 1 {
            continue;
        }
        let t = items.remove(ib);
        let ia = if ib < ia { ia - 1 } else { ia };
        items.insert(ia + 1, t);
    }
}

/// Which edge of a `w`×`h` page the point (x, y) is nearest: 0 left, 1 right, 2 top, 3 bottom.
pub fn nearest_edge(x: f64, y: f64, w: f64, h: f64) -> usize {
    let d = [x / w, 1.0 - x / w, y / h, 1.0 - y / h];
    (0..4).min_by(|i, j| d[*i].total_cmp(&d[*j])).unwrap_or(1)
}

/// Move a block of tabs (a split pair, in order) so its first one lands at `to`
/// (clamped to fit). `keys` must all be in `items`.
pub fn move_block<T>(items: &mut Vec<T>, key: impl Fn(&T) -> u64, keys: &[u64], to: usize) {
    let mut block = Vec::new();
    for k in keys {
        if let Some(i) = items.iter().position(|t| key(t) == *k) {
            block.push(items.remove(i));
        }
    }
    let at = to.min(items.len());
    for (n, t) in block.into_iter().enumerate() {
        items.insert(at + n, t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_stay_together() {
        let mut v = vec![1, 2, 3, 4, 5];
        adjacent(&mut v, |t| *t, &[(2, 5)]);
        assert_eq!(v, [1, 2, 5, 3, 4]);
        let mut v = vec![1, 2, 3, 4, 5];
        adjacent(&mut v, |t| *t, &[(4, 1)]);
        assert_eq!(v, [2, 3, 4, 1, 5]);
        let mut v = vec![1, 2, 3];
        adjacent(&mut v, |t| *t, &[(1, 2), (3, 9)]);
        assert_eq!(v, [1, 2, 3]);
    }

    #[test]
    fn blocks_move_whole() {
        let mut v = vec![1, 2, 3, 4, 5];
        move_block(&mut v, |t| *t, &[2, 3], 3);
        assert_eq!(v, [1, 4, 5, 2, 3]);
        let mut v = vec![1, 2, 3, 4, 5];
        move_block(&mut v, |t| *t, &[4, 5], 0);
        assert_eq!(v, [4, 5, 1, 2, 3]);
    }

    #[test]
    fn edges() {
        assert_eq!(nearest_edge(10.0, 50.0, 100.0, 100.0), 0);
        assert_eq!(nearest_edge(90.0, 50.0, 100.0, 100.0), 1);
        assert_eq!(nearest_edge(50.0, 5.0, 100.0, 100.0), 2);
        assert_eq!(nearest_edge(50.0, 97.0, 100.0, 100.0), 3);
    }
}
