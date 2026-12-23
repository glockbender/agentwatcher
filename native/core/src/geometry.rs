//! Points, sizes and rectangles, as the rules over windows and screens take them.
//!
//! The same values Swift's `NSPoint`, `NSSize` and `NSRect` carry, read the same way: a
//! rectangle with a negative size is read standardized — its minimum is the smaller end — and
//! it holds a point on its minimum edges but not on its maximum ones.
//!
//! Which way `y` grows is the caller's: each rule says what it assumes. The rules about screens
//! and windows take `y` growing upward, with a rectangle named by its lower-left corner; a
//! caller whose system counts downward converts at its boundary.

/// A point.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// A width and a height.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

/// A rectangle: where it starts and how large it is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub origin: Point,
    pub size: Size,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            origin: Point::new(x, y),
            size: Size::new(width, height),
        }
    }

    pub fn min_x(&self) -> f64 {
        self.origin.x.min(self.origin.x + self.size.width)
    }

    pub fn max_x(&self) -> f64 {
        self.origin.x.max(self.origin.x + self.size.width)
    }

    pub fn mid_x(&self) -> f64 {
        self.min_x() + self.width() / 2.0
    }

    pub fn min_y(&self) -> f64 {
        self.origin.y.min(self.origin.y + self.size.height)
    }

    pub fn max_y(&self) -> f64 {
        self.origin.y.max(self.origin.y + self.size.height)
    }

    pub fn mid_y(&self) -> f64 {
        self.min_y() + self.height() / 2.0
    }

    pub const fn width(&self) -> f64 {
        self.size.width.abs()
    }

    pub const fn height(&self) -> f64 {
        self.size.height.abs()
    }

    /// Whether the point lies inside: on the minimum edges counts, on the maximum ones does not,
    /// so two rectangles that touch never both hold one point.
    pub fn contains(&self, point: Point) -> bool {
        self.min_x() <= point.x
            && point.x < self.max_x()
            && self.min_y() <= point.y
            && point.y < self.max_y()
    }

    /// Whether `other` lies wholly inside, edges included.
    pub fn contains_rect(&self, other: &Self) -> bool {
        self.min_x() <= other.min_x()
            && other.max_x() <= self.max_x()
            && self.min_y() <= other.min_y()
            && other.max_y() <= self.max_y()
    }

    /// How much of `other` lies inside: the area the two share, 0 when they only touch.
    pub fn shared_area(&self, other: &Self) -> f64 {
        let width = self.max_x().min(other.max_x()) - self.min_x().max(other.min_x());
        let height = self.max_y().min(other.max_y()) - self.min_y().max(other.min_y());
        width.max(0.0) * height.max(0.0)
    }

    /// Smaller by `dx` on the left and the right and by `dy` at the bottom and the top. Only for
    /// a rectangle larger than twice the inset: Swift answers a null rectangle for any other,
    /// which nothing here asks for.
    #[must_use]
    pub fn inset_by(&self, dx: f64, dy: f64) -> Self {
        Self::new(
            self.min_x() + dx,
            self.min_y() + dy,
            self.width() - 2.0 * dx,
            self.height() - 2.0 * dy,
        )
    }
}
