//! Window placement maths on physical-pixel rects (pure: no UI, no Win32).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// Minimum visible part of the title row (top strip) for a saved position to be kept.
pub const MIN_VISIBLE: i32 = 40;

/// Top-right of `work`, `margin` px in from the edges.
pub fn top_right(work: Rect, w: i32, h: i32, margin: i32) -> Rect {
    let left = work.right - margin - w;
    let top = work.top + margin;
    Rect::new(left, top, left + w, top + h)
}

/// Moves `r` (keeping its size) so it lies inside `work`. If it is larger than `work`,
/// the top-left corner wins.
pub fn clamp_into(r: Rect, work: Rect) -> Rect {
    let (w, h) = (r.width(), r.height());
    let left = r.left.min(work.right - w).max(work.left);
    let top = r.top.min(work.bottom - h).max(work.top);
    Rect::new(left, top, left + w, top + h)
}

/// After a resize from `old` to `new` (same top-left), pulls back only the overflow that the
/// growth caused: an edge that was already outside `work` before the resize stays where it was.
pub fn clamp_after_resize(old: Rect, new: Rect, work: Rect) -> Rect {
    let (w, h) = (new.width(), new.height());
    let left = new
        .left
        .min(work.right.max(old.right) - w)
        .max(work.left.min(old.left));
    let top = new
        .top
        .min(work.bottom.max(old.bottom) - h)
        .max(work.top.min(old.top));
    Rect::new(left, top, left + w, top + h)
}

/// True if enough of the title row (top `MIN_VISIBLE` px) is inside `work`.
pub fn usable(r: Rect, work: Rect) -> bool {
    let strip_bottom = r.bottom.min(r.top + MIN_VISIBLE);
    let w = r.right.min(work.right) - r.left.max(work.left);
    let h = strip_bottom.min(work.bottom) - r.top.max(work.top);
    w >= MIN_VISIBLE && h >= (strip_bottom - r.top).min(MIN_VISIBLE)
}

/// Keeps a saved rect that is usable on `work` (the nearest monitor's work area), else
/// moves it fully onto `work`.
pub fn restore(saved: Rect, work: Rect) -> Rect {
    if usable(saved, work) {
        saved
    } else {
        clamp_into(saved, work)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };

    fn at(x: i32, y: i32) -> Rect {
        Rect::new(x, y, x + 300, y + 120)
    }

    #[test]
    fn first_run_is_top_right() {
        let r = top_right(WORK, 300, 120, 16);
        assert_eq!(r, Rect::new(1604, 16, 1904, 136));
    }

    #[test]
    fn off_screen_moves_onto_work_area() {
        for r in [at(-5000, 200), at(4000, 200), at(100, 5000), at(100, -900)] {
            let n = restore(r, WORK);
            assert!(n.left >= 0 && n.top >= 0 && n.right <= 1920 && n.bottom <= 1040);
            assert_eq!((n.width(), n.height()), (300, 120));
        }
        assert_eq!(restore(at(-5000, 200), WORK), at(0, 200));
    }

    #[test]
    fn partially_visible_is_kept() {
        // 100 px of the title row still on screen at the left and right edges.
        assert_eq!(restore(at(-200, 300), WORK), at(-200, 300));
        assert_eq!(restore(at(1820, 300), WORK), at(1820, 300));
        // Only 20 px visible: moved.
        assert_ne!(restore(at(-280, 300), WORK), at(-280, 300));
        // Title row below the work area: moved.
        assert_ne!(restore(at(100, 1030), WORK), at(100, 1030));
    }

    #[test]
    fn clamp_after_growth_grows_upward() {
        let grown = Rect::new(100, 900, 400, 1100);
        assert_eq!(clamp_into(grown, WORK), Rect::new(100, 840, 400, 1040));
        let inside = at(10, 10);
        assert_eq!(clamp_into(inside, WORK), inside);
    }

    #[test]
    fn resize_clamps_only_growth_overflow() {
        // Partly off the left edge and shrinking: x is kept.
        let old = Rect::new(-200, 300, 100, 500);
        let new = Rect::new(-200, 300, 100, 420);
        assert_eq!(clamp_after_resize(old, new, WORK), new);
        // Near the bottom and growing: moves up.
        let old = Rect::new(100, 900, 400, 1000);
        let new = Rect::new(100, 900, 400, 1100);
        assert_eq!(
            clamp_after_resize(old, new, WORK),
            Rect::new(100, 840, 400, 1040)
        );
        // Already partly below the work area: bottom edge not pulled in, but not pushed out.
        let old = Rect::new(100, 1000, 400, 1100);
        let new = Rect::new(100, 1000, 400, 1150);
        assert_eq!(
            clamp_after_resize(old, new, WORK),
            Rect::new(100, 950, 400, 1100)
        );
    }

    #[test]
    fn clamp_oversized_keeps_top_left() {
        let big = Rect::new(50, 50, 400, 2000);
        let c = clamp_into(big, WORK);
        assert_eq!((c.left, c.top), (50, 0));
    }

    #[test]
    fn work_area_with_negative_origin() {
        let left_monitor = Rect::new(-1920, 0, 0, 1040);
        assert_eq!(restore(at(-1000, 100), left_monitor), at(-1000, 100));
        assert_eq!(restore(at(100, 100), left_monitor), at(-300, 100));
    }
}
