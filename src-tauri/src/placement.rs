//! Where the panel stands: the usual place, or where the person dragged it on each display.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Palette/PalettePlacement.swift and PaletteWindowController.swift.
//! Everything is in physical pixels, measured from the top. Tinycast's guide lines while dragging are left out.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path, time::Instant};

/// How far down the work area the panel's top edge sits.
const TOP_MARGIN: f64 = 0.18;
/// How close the panel must come to a resting place to jump to it, in logical pixels.
const SNAP: f64 = 8.0;
/// Faster than this it passes by without jumping, in logical pixels a second.
const SNAP_SPEED: f64 = 600.0;
/// This much of the bar must show, or it could not be dragged back.
const GRASP: f64 = 44.0;

pub type Point = (f64, f64);

/// The part of a display that the taskbar leaves free.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub scale: f64,
}

/// Centred, with the top edge a fraction of the way down. Kept inside the work area.
pub fn home(area: Area, size: Point) -> Point {
    let left = area.x + ((area.w - size.0) / 2.0).trunc();
    let top = area.y + (area.h * TOP_MARGIN).round();
    (left.max(area.x), top.min(area.y + area.h - size.1).max(area.y))
}

/// The top edge that puts the full panel in the middle.
fn middle(area: Area, height: f64) -> f64 {
    (area.y + (area.h - height) / 2.0).round()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Height {
    Home,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Snap {
    at: Point,
    centred: bool,
    height: Option<Height>,
}

/// Heights to rest at exist only on the centre line. `size` is the full panel's.
fn snapped(at: Point, area: Area, size: Point, before: Option<Snap>, slow: bool) -> Snap {
    let (home, within) = (home(area, size), SNAP * area.scale);
    let was_centred = before.is_some_and(|b| b.centred);
    if (at.0 - home.0).abs() > within * if was_centred { 2.0 } else { 1.0 } || !(was_centred || slow) {
        return Snap { at, centred: false, height: None };
    }
    let middle = middle(area, size.1);
    let (to_home, to_middle) = ((at.1 - home.1).abs(), (at.1 - middle).abs());
    let near = if to_home <= within && to_home <= to_middle {
        Some(Height::Home)
    } else {
        (to_middle <= within).then_some(Height::Middle)
    };
    let height = near.filter(|_| slow || near == before.and_then(|b| b.height));
    let y = match height {
        Some(Height::Home) => home.1,
        Some(Height::Middle) => middle,
        None => at.1,
    };
    Snap { at: (home.0, y), centred: true, height }
}

/// One drag, from the moment the panel starts to move.
pub struct Drag {
    /// From the panel's corner to the pointer.
    grip: Point,
    display: String,
    area: Area,
    size: Point,
    snap: Option<Snap>,
    last: (Point, Instant),
    moved: bool,
}

impl Drag {
    /// `size` is the full panel's, in logical pixels.
    pub fn new(pointer: Point, corner: Point, display: String, area: Area, size: Point) -> Self {
        let grip = (pointer.0 - corner.0, pointer.1 - corner.1);
        let size = (size.0 * area.scale, size.1 * area.scale);
        // Where it stands already holds it, so a small move doesn't make it jump away and back.
        let resting = snapped(corner, area, size, None, true);
        let same = |a: f64, b: f64| (a - b).abs() <= 1.0;
        let snap = Snap {
            at: corner,
            centred: resting.centred && same(resting.at.0, corner.0),
            height: resting.height.filter(|_| same(resting.at.1, corner.1)),
        };
        Self { grip, display, area, size, snap: Some(snap), last: (corner, Instant::now()), moved: false }
    }

    /// Where the panel goes now.
    pub fn to(&mut self, pointer: Point, display: &str, area: Area, now: Instant) -> Point {
        if self.display != display || self.area != area {
            let change = area.scale / self.area.scale;
            for v in [&mut self.grip.0, &mut self.grip.1, &mut self.size.0, &mut self.size.1] {
                *v *= change;
            }
            (self.display, self.area, self.snap) = (display.into(), area, None);
        }
        let at = (pointer.0 - self.grip.0, pointer.1 - self.grip.1);
        let way = (at.0 - self.last.0 .0).hypot(at.1 - self.last.0 .1) / area.scale;
        let time = now.saturating_duration_since(self.last.1).as_secs_f64().max(0.001);
        self.last = (at, now);
        let snap = snapped(at, area, self.size, self.snap, way / time <= SNAP_SPEED);
        (self.snap, self.moved) = (Some(snap), true);
        snap.at
    }

    /// Remembers the place for this display. Back at the usual place, it forgets it.
    pub fn end(self, places: &mut Places) {
        let Some(snap) = self.snap.filter(|_| self.moved) else { return };
        if snap.centred && snap.height == Some(Height::Home) {
            places.0.remove(&self.display);
            return;
        }
        let place = Place {
            x: (snap.at.0 - self.area.x) / self.area.scale,
            y: (snap.at.1 - self.area.y) / self.area.scale,
            middle: snap.centred && snap.height == Some(Height::Middle),
        };
        places.0.insert(self.display, place);
    }
}

/// From the work area's corner, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    x: f64,
    y: f64,
    /// Dropped in the middle, and stays there when the panel or the display changes its size.
    #[serde(default)]
    middle: bool,
}

/// By the display's name. Kept in a file of its own, because displays differ from PC to PC.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Places(BTreeMap<String, Place>);

impl Places {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        crate::settings::save(path, &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?)
    }

    /// The panel's corner on this display. `size` is the full panel's and `bar` the slim bar's height, both logical.
    pub fn corner(&self, display: &str, area: Area, size: Point, bar: f64) -> Point {
        let size = (size.0 * area.scale, size.1 * area.scale);
        let usual = home(area, size);
        let Some(place) = self.0.get(display) else { return usual };
        if place.middle {
            return (usual.0, middle(area, size.1));
        }
        let at = (area.x + place.x * area.scale, area.y + place.y * area.scale);
        let shown = |from: f64, length: f64, low: f64, high: f64| (from + length).min(high) - from.max(low);
        let (wide, tall) = (shown(at.0, size.0, area.x, area.x + area.w), shown(at.1, bar * area.scale, area.y, area.y + area.h));
        if wide >= GRASP * area.scale && tall >= GRASP * area.scale { at } else { usual }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const SIZE: Point = (750.0, 475.0);
    const AREA: Area = Area { x: 0.0, y: 0.0, w: 1920.0, h: 1040.0, scale: 1.0 };

    /// Moves the panel's corner there, slowly unless `ms` is short.
    fn drag(steps: &[(f64, f64, u64)]) -> (Point, Places) {
        let mut now = Instant::now();
        let start = home(AREA, SIZE);
        let mut drag = Drag::new((start.0 + 100.0, start.1 + 20.0), start, "one".into(), AREA, SIZE);
        let (mut at, mut places) = (start, Places::default());
        for (x, y, ms) in steps {
            now += Duration::from_millis(*ms);
            at = drag.to((x + 100.0, y + 20.0), "one", AREA, now);
        }
        drag.end(&mut places);
        (at, places)
    }

    #[test]
    fn the_usual_place() {
        assert_eq!(home(AREA, SIZE), (585.0, 187.0));
        // A second screen to the left, and one too small for the panel.
        assert_eq!(home(Area { x: -1280.0, w: 1280.0, h: 720.0, ..AREA }, SIZE), (-1015.0, 130.0));
        assert_eq!(home(Area { w: 640.0, h: 400.0, ..AREA }, SIZE), (0.0, 0.0));
    }

    #[test]
    fn a_drag_is_remembered_and_going_home_forgets_it() {
        let (at, places) = drag(&[(300.0, 400.0, 2000)]);
        assert_eq!(at, (300.0, 400.0));
        assert_eq!(places.corner("one", AREA, SIZE, 64.0), at);
        assert_eq!(places.corner("two", AREA, SIZE, 64.0), home(AREA, SIZE));
        let (at, places) = drag(&[(300.0, 400.0, 2000), (590.0, 183.0, 2000)]);
        assert_eq!((at, places), (home(AREA, SIZE), Places::default()));
        // Taken but never moved.
        assert_eq!(drag(&[]).1, Places::default());
    }

    #[test]
    fn it_jumps_to_the_centre_line_only_when_slow() {
        assert_eq!(drag(&[(300.0, 400.0, 2000), (590.0, 600.0, 2000)]).0, (585.0, 600.0));
        assert_eq!(drag(&[(300.0, 400.0, 2000), (590.0, 600.0, 10)]).0, (590.0, 600.0));
        // Once on the line, it lets go later than it took hold.
        assert_eq!(drag(&[(585.0, 600.0, 2000), (597.0, 601.0, 2000)]).0, (585.0, 601.0));
        assert_eq!(drag(&[(585.0, 600.0, 2000), (603.0, 601.0, 2000)]).0, (603.0, 601.0));
    }

    #[test]
    fn the_middle_stays_the_middle() {
        let (at, places) = drag(&[(588.0, 285.0, 2000)]);
        assert_eq!(at, (585.0, 283.0));
        let larger = Area { w: 2560.0, h: 1400.0, ..AREA };
        assert_eq!(places.corner("one", larger, SIZE, 64.0), (905.0, 463.0));
    }

    #[test]
    fn a_place_out_of_reach_is_not_used() {
        let (_, places) = drag(&[(1890.0, 400.0, 2000)]);
        assert_eq!(places.corner("one", AREA, SIZE, 64.0), home(AREA, SIZE));
        let (_, places) = drag(&[(1800.0, 990.0, 2000)]);
        assert_eq!(places.corner("one", AREA, SIZE, 64.0), (1800.0, 990.0));
        assert_eq!(places.corner("one", Area { h: 1000.0, ..AREA }, SIZE, 64.0), home(Area { h: 1000.0, ..AREA }, SIZE));
    }

    #[test]
    fn another_display_with_another_scale() {
        let mut drag = Drag::new((685.0, 207.0), (585.0, 187.0), "one".into(), AREA, SIZE);
        let second = Area { x: 1920.0, w: 3840.0, h: 2080.0, scale: 2.0, ..AREA };
        let at = drag.to((2520.0, 940.0), "two", second, Instant::now() + Duration::from_secs(2));
        assert_eq!(at, (2320.0, 900.0));
        let mut places = Places::default();
        drag.end(&mut places);
        assert_eq!(places.corner("two", second, SIZE, 64.0), at);
        assert_eq!(serde_json::from_str::<Places>(&serde_json::to_string(&places).unwrap()).unwrap(), places);
    }
}
