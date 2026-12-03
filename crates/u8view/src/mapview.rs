//! The map (ours): each area as a plain chart of its ground, not a picture of it. Each piece of
//! scenery (FIXED.DAT) is a patch of flat colour where it stands, seen from above at ground level
//! (the game's slant kept, its height not): water blue, grass green, rock grey, earth and wood
//! brown, by the colour its shape mostly is; walls and tall things darker. Halved again and
//! again so it shows smooth however small. People are dots over it (red: those who'd fight the
//! Avatar). Big over the game (M): zoomed with the wheel, dragged about, area to area with the
//! arrows; small in the top-right corner, round the Avatar.
use std::collections::HashMap;
use u8data::GameData;
use u8engine::world::World;
use u8render::Canvas;

/// The big map's zoom (interface pixels to a game pixel): at most, and a wheel notch's step.
pub const MOST_ZOOM: f32 = 2.0;
const ZOOM_STEP: f32 = 1.25;
/// The small map's zoom, its size and its room from the view's top-right corner (interface
/// pixels).
pub const SMALL_ZOOM: f32 = 1.0 / 10.0;
pub const SMALL_SIZE: (i32, i32) = (90, 67);
pub const SMALL_MARGIN: i32 = 4;
/// Room round the big map for its words (interface pixels).
pub const BIG_TOP: i32 = 16;
pub const BIG_EDGE: i32 = 6;
/// Where nothing's drawn, and the edge round a map.
pub const SEA: [u8; 4] = [8, 8, 12, 255];
pub const EDGE: [u8; 4] = [92, 76, 52, 255];
/// Pictures kept (each about 100 MB at its whole size): the Avatar's area and one more.
const KEEP: usize = 2;

/// Too small to chart (its footprint, world units square: a cup, a coin, a sign) unless it's
/// this tall (a tree, a pillar).
const SMALLEST: i32 = 40 * 40;
const TALL: i32 = 40;

/// The chart's colours, by what a shape mostly looks like.
const WATER: [u8; 3] = [46, 86, 158];
const GRASS: [u8; 3] = [72, 126, 58];
const ROCK: [u8; 3] = [118, 118, 124];
const EARTH: [u8; 3] = [128, 98, 62];
const SAND: [u8; 3] = [186, 166, 112];
const LAVA: [u8; 3] = [196, 72, 36];
const MAGIC: [u8; 3] = [126, 86, 150];

/// The chart's colour for `shape`'s `frame`: what kind of ground its mean colour says it is
/// (grey: rock and stone; blue: water; green: grass and leaves; yellow and brown: sand, earth and
/// wood; red: lava and fire; purple: the strange), its own darkness kept a little. None if it
/// has no pixels.
fn ground_colour(gd: &GameData, shape: u32, frame: u32) -> Option<[u8; 3]> {
    let f = gd.shapes.frame(shape, frame)?;
    let (mut sum, mut n) = ([0u32; 3], 0u32);
    for (&p, _) in f.pixels.iter().zip(&f.mask).filter(|(_, &m)| m) {
        let c = gd.palette.0[p as usize];
        (0..3).for_each(|k| sum[k] += c[k] as u32);
        n += 1;
    }
    if n == 0 {
        return None;
    }
    let [r, g, b] = sum.map(|s| s as f32 / n as f32);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let sat = if max > 0.0 { (max - min) / max } else { 0.0 };
    let hue = if max == min {
        0.0
    } else if max == r {
        60.0 * ((g - b) / (max - min)).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / (max - min) + 2.0)
    } else {
        60.0 * ((r - g) / (max - min) + 4.0)
    };
    let kind = if sat < 0.16 {
        ROCK
    } else {
        match hue {
            h if (170.0..260.0).contains(&h) => WATER,
            h if (70.0..170.0).contains(&h) => GRASS,
            h if (260.0..330.0).contains(&h) => MAGIC,
            h if !(15.0..330.0).contains(&h) && sat > 0.5 && max > 120.0 => LAVA,
            _ if max > 150.0 => SAND,
            _ => EARTH,
        }
    };
    // (Lighter or darker as the shape itself is, a little: dark rock, pale stone.)
    let k = 0.75 + 0.5 * (max / 255.0).clamp(0.0, 1.0);
    Some(kind.map(|v| (v as f32 * k).min(255.0) as u8))
}

/// One picture, at one size: RGBA, w×h.
struct Level {
    w: u32,
    h: u32,
    px: Vec<u8>,
}

/// An area drawn whole, at full size (a game pixel to a pixel) and halved down from it.
pub struct Picture {
    /// Where its top-left pixel is on the map's screen (game pixels).
    pub origin: (i32, i32),
    levels: Vec<Level>,
}

impl Picture {
    /// Chart area `map` (None if it has nothing in it).
    pub fn draw(gd: &GameData, map: u16) -> Option<Self> {
        let world = World::build(gd, map);
        // What's charted: everything shown that isn't someone or something small (a cup, a
        // coin), low first so what's higher (a floor upstairs, a roof) lies over it.
        let mut parts: Vec<_> = world
            .entries()
            .iter()
            .filter(|e| e.shown() && !e.traits.actor)
            .map(|e| (e.bounds(), e.it.shape, e.it.frame))
            .filter(|(b, ..)| (b.x1 - b.x0) * (b.y1 - b.y0) >= SMALLEST || b.z1 - b.z0 >= TALL)
            .collect();
        if parts.is_empty() {
            return None;
        }
        parts.sort_by_key(|(b, ..)| (b.z1, b.x1 + b.y1));
        // Where it all lies on the map's screen (at ground level).
        let corners = |b: &u8engine::geom::Bounds| {
            [(b.x0, b.y0), (b.x1, b.y0), (b.x0, b.y1), (b.x1, b.y1)].map(|(x, y)| u8render::project(x, y, 0))
        };
        let mut bb = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for (b, ..) in &parts {
            for (sx, sy) in corners(b) {
                bb = [bb[0].min(sx), bb[1].min(sy), bb[2].max(sx), bb[3].max(sy)];
            }
        }
        let (w, h) = ((bb[2] - bb[0] + 1).max(1) as u32, (bb[3] - bb[1] + 1).max(1) as u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        px.chunks_exact_mut(4).for_each(|p| p.copy_from_slice(&SEA));
        let mut colours = HashMap::new();
        for (b, shape, frame) in &parts {
            let c = *colours.entry((*shape, *frame)).or_insert_with(|| ground_colour(gd, *shape, *frame));
            let Some(c) = c else { continue };
            // Darker for a wall or anything tall (it stands up out of the ground), lighter the
            // higher its top (a little).
            let k = if b.z1 - b.z0 >= TALL { 0.7 } else { 1.0 } * (1.0 + (b.z1.clamp(0, 160) as f32 / 800.0));
            let c = c.map(|v| (v as f32 * k).min(255.0) as u8);
            // Its footprint: the screen points whose ground spot is inside it.
            let cs = corners(b);
            let (x0, x1) = (cs.iter().map(|c| c.0).min().unwrap(), cs.iter().map(|c| c.0).max().unwrap());
            let (y0, y1) = (cs.iter().map(|c| c.1).min().unwrap(), cs.iter().map(|c| c.1).max().unwrap());
            for sy in y0..=y1 {
                for sx in x0..=x1 {
                    // (Back from the screen to the ground: sx = x/4 - y/4, sy = x/8 + y/8.)
                    let (gx, gy) = (4 * sy + 2 * sx, 4 * sy - 2 * sx);
                    // (A little past its edge either way: no specks of the sea where tiles meet.)
                    if gx < b.x0 - 4 || gx >= b.x1 + 8 || gy < b.y0 - 4 || gy >= b.y1 + 8 {
                        continue;
                    }
                    let d = (((sy - bb[1]) as u32 * w + (sx - bb[0]) as u32) * 4) as usize;
                    px[d..d + 3].copy_from_slice(&c);
                }
            }
        }
        let b = bb;
        let mut levels = vec![Level { w, h, px }];
        while levels.last().is_some_and(|l| l.w > 64 && l.h > 64) {
            let half = halve(levels.last().unwrap());
            levels.push(half);
        }
        Some(Self { origin: (b[0], b[1]), levels })
    }

    /// Its size (game pixels).
    pub fn size(&self) -> (u32, u32) {
        (self.levels[0].w, self.levels[0].h)
    }

    /// Where a spot on the map's screen (game pixels) is in the picture.
    pub fn spot(&self, (sx, sy): (i32, i32)) -> (f32, f32) {
        ((sx - self.origin.0) as f32, (sy - self.origin.1) as f32)
    }

    /// Draw it into `r` ([x, y, w, h], canvas pixels) with picture point `centre` in the middle,
    /// `k` canvas pixels to a game pixel, from the halving that's nearest that size; only what's
    /// been `seen` (squares of [`FOG_CELL`] on the map's screen), the rest fog.
    pub fn show(&self, canvas: &mut Canvas, r: [i32; 4], centre: (f32, f32), k: f32, seen: &Seen) {
        let level = ((1.0 / k).log2().floor().max(0.0) as usize).min(self.levels.len() - 1);
        let l = &self.levels[level];
        let lk = (1u32 << level) as f32; // (game pixels to one of its pixels)
                                         // The seen squares over the picture, looked up by place rather than hashed per pixel.
        let (w, h) = self.size();
        let (c0, r0) = (self.origin.0.div_euclid(FOG_CELL), self.origin.1.div_euclid(FOG_CELL));
        let cols = (self.origin.0 + w as i32 - 1).div_euclid(FOG_CELL) - c0 + 1;
        let rows = (self.origin.1 + h as i32 - 1).div_euclid(FOG_CELL) - r0 + 1;
        let mut mask = vec![false; (cols * rows).max(0) as usize];
        for &(cx, cy) in seen {
            let (i, j) = (cx - c0, cy - r0);
            if (0..cols).contains(&i) && (0..rows).contains(&j) {
                mask[(j * cols + i) as usize] = true;
            }
        }
        let shown = |gx: i64, gy: i64| {
            let (i, j) = (
                (gx as i32 + self.origin.0).div_euclid(FOG_CELL) - c0,
                (gy as i32 + self.origin.1).div_euclid(FOG_CELL) - r0,
            );
            (0..cols).contains(&i) && (0..rows).contains(&j) && mask[(j * cols + i) as usize]
        };
        let (cw, ch) = (canvas.w as i32, canvas.h as i32);
        let (mx, my) = (r[0] as f32 + r[2] as f32 / 2.0, r[1] as f32 + r[3] as f32 / 2.0);
        for y in r[1].max(0)..(r[1] + r[3]).min(ch) {
            let gy = (centre.1 + (y as f32 + 0.5 - my) / k).floor() as i64;
            let py = (gy as f32 / lk).floor() as i64;
            let row = (y * cw) as usize;
            for x in r[0].max(0)..(r[0] + r[2]).min(cw) {
                let gx = (centre.0 + (x as f32 + 0.5 - mx) / k).floor() as i64;
                let px = (gx as f32 / lk).floor() as i64;
                let d = (row + x as usize) * 4;
                let c = if px >= 0 && py >= 0 && (px as u32) < l.w && (py as u32) < l.h {
                    if shown(gx, gy) {
                        let s = ((py as u32 * l.w + px as u32) * 4) as usize;
                        [l.px[s], l.px[s + 1], l.px[s + 2], 255]
                    } else {
                        FOG
                    }
                } else {
                    SEA
                };
                canvas.px[d..d + 4].copy_from_slice(&c);
            }
        }
    }
}

/// What's been seen of an area: squares of [`FOG_CELL`] game pixels on its screen.
pub type Seen = std::collections::HashSet<(i32, i32)>;
/// The squares the map remembers being seen in (game pixels on the map's screen).
pub const FOG_CELL: i32 = 16;
/// The map where nothing's been seen yet.
pub const FOG: [u8; 4] = [20, 18, 24, 255];

/// Half the size, each pixel the mean of four.
fn halve(l: &Level) -> Level {
    let (w, h) = (l.w.div_ceil(2), l.h.div_ceil(2));
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = ((2 * x + dx).min(l.w - 1), (2 * y + dy).min(l.h - 1));
                let s = ((sy * l.w + sx) * 4) as usize;
                for k in 0..4 {
                    sum[k] += l.px[s + k] as u32;
                }
            }
            let d = ((y * w + x) * 4) as usize;
            for k in 0..4 {
                px[d + k] = (sum[k] / 4) as u8;
            }
        }
    }
    Level { w, h, px }
}

/// The big map's state and the pictures drawn so far.
#[derive(Default)]
pub struct Maps {
    /// The big map is up, showing this area.
    pub big: Option<u16>,
    /// What's in the big map's middle (picture pixels) and its zoom (interface pixels to a game
    /// pixel).
    pub centre: (f32, f32),
    pub zoom: f32,
    /// Dragging the big map from this mouse position (window pixels).
    pub drag: Option<(f64, f64)>,
    pictures: HashMap<u16, Picture>,
    /// Areas with nothing to draw.
    empty: Vec<u16>,
    /// Areas drawn, most recently used last.
    used: Vec<u16>,
    /// What's been seen of each area (kept with each save: see `fog_path`).
    pub seen: HashMap<u16, Seen>,
}

impl Maps {
    /// What shows of area `map` now (`r`: [x, y, w, h] on its screen, game pixels) has been seen.
    pub fn reveal(&mut self, map: u16, r: [f32; 4]) {
        let set = self.seen.entry(map).or_default();
        let cell = |v: f32| (v.floor() as i32).div_euclid(FOG_CELL);
        for cy in cell(r[1])..=cell(r[1] + r[3]) {
            for cx in cell(r[0])..=cell(r[0] + r[2]) {
                set.insert((cx, cy));
            }
        }
    }

    /// What's been seen, as bytes: for each area, its number, how many squares, and each square
    /// (x, y), all little-endian (u16, u32, then i32 pairs).
    pub fn fog_bytes(&self) -> Vec<u8> {
        let mut out = vec![];
        let mut maps: Vec<_> = self.seen.iter().filter(|(_, s)| !s.is_empty()).collect();
        maps.sort_by_key(|(m, _)| **m);
        for (map, set) in maps {
            out.extend(map.to_le_bytes());
            out.extend((set.len() as u32).to_le_bytes());
            let mut cells: Vec<_> = set.iter().collect();
            cells.sort();
            for &(x, y) in cells {
                out.extend(x.to_le_bytes());
                out.extend(y.to_le_bytes());
            }
        }
        out
    }

    /// What's been seen, from [`Maps::fog_bytes`] (anything unreadable: nothing seen).
    pub fn set_fog(&mut self, d: &[u8]) {
        self.seen.clear();
        let mut p = 0;
        let mut take = |n: usize| -> Option<&[u8]> {
            let s = d.get(p..p + n)?;
            p += n;
            Some(s)
        };
        while let Some(m) = take(2) {
            let map = u16::from_le_bytes([m[0], m[1]]);
            let Some(n) = take(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())) else { break };
            let set = self.seen.entry(map).or_default();
            for _ in 0..n {
                let Some(c) = take(8) else { return };
                let x = i32::from_le_bytes(c[..4].try_into().unwrap());
                let y = i32::from_le_bytes(c[4..].try_into().unwrap());
                set.insert((x, y));
            }
        }
    }
    /// Area `map`'s picture, drawn if it isn't yet (None: nothing there). `keep` is the area not
    /// to let go of (the Avatar's).
    pub fn picture(&mut self, gd: &GameData, map: u16, keep: u16) -> Option<&Picture> {
        if self.empty.contains(&map) {
            return None;
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.pictures.entry(map) {
            match Picture::draw(gd, map) {
                Some(p) => _ = e.insert(p),
                None => {
                    self.empty.push(map);
                    return None;
                }
            }
        }
        self.used.retain(|&m| m != map);
        self.used.push(map);
        while self.pictures.len() > KEEP {
            let Some(i) = self.used.iter().position(|&m| m != keep && m != map) else { break };
            let old = self.used.remove(i);
            self.pictures.remove(&old);
        }
        self.pictures.get(&map)
    }

    /// The least zoom for a picture of `size` in a `view` (interface pixels): all of it shows.
    pub fn least_zoom(size: (u32, u32), view: (i32, i32)) -> f32 {
        let (w, h) = ((view.0 - 2 * BIG_EDGE).max(1) as f32, (view.1 - BIG_TOP - BIG_EDGE).max(1) as f32);
        (w / size.0 as f32).min(h / size.1 as f32).min(MOST_ZOOM)
    }

    /// Zoom the big map by `notches` (out if negative) about `at` (interface pixels from the
    /// map's middle), kept between all of it and [`MOST_ZOOM`].
    pub fn zoom_by(&mut self, notches: f32, at: (f32, f32), least: f32) {
        let to = (self.zoom * ZOOM_STEP.powf(notches)).clamp(least, MOST_ZOOM);
        // (The spot under the pointer stays under it.)
        let (ax, ay) = (self.centre.0 + at.0 / self.zoom, self.centre.1 + at.1 / self.zoom);
        self.centre = (ax - at.0 / to, ay - at.1 / to);
        self.zoom = to;
    }
}

/// The next area along from `now` (`d` 1 on, -1 back, round the list).
pub fn next_area(maps: &[u16], now: u16, d: i32) -> Option<u16> {
    let i = maps.iter().position(|&m| m == now).unwrap_or(0) as i32;
    let n = maps.len() as i32;
    (n > 0).then(|| maps[(i + d).rem_euclid(n) as usize])
}

/// A person on the chart: a small dot of `c` with a dark edge (canvas pixels, `s` to an
/// interface pixel).
pub fn dot(canvas: &mut Canvas, (x, y): (i32, i32), s: i32, c: [u8; 4]) {
    let r = 2 * s.max(1);
    for dy in -r..=r {
        for dx in -r..=r {
            let d2 = dx * dx + dy * dy;
            if d2 <= r * r {
                let edge = d2 > (r - s.max(1)) * (r - s.max(1));
                canvas.put(x + dx, y + dy, if edge { [20, 16, 12, 255] } else { c });
            }
        }
    }
}

/// A mark where the Avatar is: a ring, white round red (canvas pixels, `s` to an interface pixel).
pub fn mark(canvas: &mut Canvas, (x, y): (i32, i32), s: i32) {
    let r = 3 * s;
    for dy in -r - s..=r + s {
        for dx in -r - s..=r + s {
            let d2 = dx * dx + dy * dy;
            let c = if d2 <= r * r {
                [220, 30, 30, 255]
            } else if d2 <= (r + s) * (r + s) {
                [255, 255, 255, 255]
            } else {
                continue;
            };
            canvas.put(x + dx, y + dy, c);
        }
    }
}

/// Where the big map goes in a `vw`×`vh` view ([x, y, w, h], interface pixels).
fn big_rect((vw, vh): (u32, u32)) -> [i32; 4] {
    [BIG_EDGE, BIG_TOP, vw as i32 - 2 * BIG_EDGE, vh as i32 - BIG_TOP - BIG_EDGE]
}

/// Where the small map goes: the view's top-right corner.
fn small_rect((vw, _): (u32, u32)) -> [i32; 4] {
    [vw as i32 - SMALL_SIZE.0 - SMALL_MARGIN, SMALL_MARGIN, SMALL_SIZE.0, SMALL_SIZE.1]
}

/// The buttons beside the small map (ours): what each opens, and its picture (a shape and frame:
/// the backpack as it lies about; the Avatar standing, facing out, his head and shoulders).
pub const BUTTONS: [(crate::Command, u32, u32); 2] =
    [(crate::Command::Backpack, u8engine::equip::BACKPACK, 0), (crate::Command::Paperdoll, 1, 3)];
/// A button's size, and the room between them and the map (interface pixels).
const BUTTON: i32 = 22;
const BUTTON_GAP: i32 = 3;

/// Where the buttons go: a column down the small map's left side.
pub fn button_rects(view: (u32, u32)) -> [[i32; 4]; 2] {
    let r = small_rect(view);
    let x = r[0] - BUTTON_GAP - BUTTON;
    std::array::from_fn(|k| [x, r[1] + k as i32 * (BUTTON + BUTTON_GAP), BUTTON, BUTTON])
}

/// `sp` drawn with its top-left at (x, y) (canvas pixels), only within `clip` (canvas pixels),
/// blended over what's there.
fn blit_within(canvas: &mut Canvas, sp: &u8render::Sprite, (x, y): (i32, i32), clip: [i32; 4]) {
    let (w, h) = (clip[2].max(0) as u32, clip[3].max(0) as u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    Canvas::new(&mut px, w, h).blit(sp, x - clip[0], y - clip[1]);
    for (n, p) in px.as_chunks::<4>().0.iter().enumerate() {
        let (cx, cy) = (clip[0] + (n as u32 % w) as i32, clip[1] + (n as u32 / w) as i32);
        if p[3] == 0 || cx < 0 || cy < 0 || cx >= canvas.w as i32 || cy >= canvas.h as i32 {
            continue;
        }
        let d = ((cy as u32 * canvas.w + cx as u32) * 4) as usize;
        let a = p[3] as u16;
        for k in 0..3 {
            canvas.px[d + k] = ((p[k] as u16 * a + canvas.px[d + k] as u16 * (255 - a)) / 255) as u8;
        }
        canvas.px[d + 3] = canvas.px[d + 3].max(p[3]);
    }
}

/// An area's name: the place it's part of, and its number.
fn area_name(map: u16) -> String {
    format!("{} (area {map})", crate::presence::place(map))
}

impl crate::App {
    /// What's on the screen now has been seen (each frame of play).
    pub(super) fn reveal_map(&mut self) {
        if self.game.avatar.is_none() {
            return; // (looking about other maps, or a film: not the Avatar seeing it)
        }
        let ((x, y), (w, h)) = self.world_view();
        self.maps.reveal(self.game.world.map(), [x, y, w, h]);
    }

    /// Where what's been seen is kept with saved game `slot` (SAVEGAME/U8SAVE.nnn.fog), or with
    /// the game being played (GAMEDAT/OPENU8.FOG, for the next start), `None`.
    fn fog_path(&self, slot: Option<u32>) -> Option<std::path::PathBuf> {
        match slot {
            Some(n) => Some(u8data::find_file(&self.root, "SAVEGAME").ok()?.join(format!("U8SAVE.{n:03}.fog"))),
            None => Some(u8data::find_file(&self.root, "GAMEDAT").ok()?.join("OPENU8.FOG")),
        }
    }

    /// The game was saved in `slot`: what's been seen goes with it (and with the game played).
    pub(super) fn keep_fog(&self, slot: u32) {
        let bytes = self.maps.fog_bytes();
        for p in [self.fog_path(Some(slot)), self.fog_path(None)].into_iter().flatten() {
            if let Err(e) = std::fs::write(&p, &bytes) {
                eprintln!("couldn't keep the map's fog in {}: {e}", p.display());
            }
        }
    }

    /// A game was loaded from `slot` (None: the one played last, at the start): what had been
    /// seen in it (nothing, for a new game or a save made before).
    pub(super) fn load_fog(&mut self, slot: Option<u32>) {
        let d = match slot {
            Some(0) => None,
            s => self.fog_path(s).and_then(|p| std::fs::read(p).ok()),
        };
        self.maps.set_fog(&d.unwrap_or_default());
        if slot.is_some() {
            let bytes = self.maps.fog_bytes();
            if let Some(p) = self.fog_path(None) {
                _ = std::fs::write(p, bytes); // (the game played now)
            }
        }
    }

    /// Where the Avatar is on the chart (his area's screen at ground level, game pixels).
    fn avatar_spot(&self) -> Option<(i32, i32)> {
        self.game.world.get(crate::AVATAR).map(|a| u8render::project(a.x, a.y, 0))
    }

    /// The people about on the Avatar's area, where they are on the chart, and whether they'd
    /// fight him (not the Avatar, not the dead, not who's out of sight in the void).
    fn people(&self) -> Vec<((i32, i32), bool)> {
        let (w, stats) = (&self.game.world, &self.game.stats);
        let me = stats.get(crate::AVATAR);
        (2..256u16)
            .filter_map(|id| {
                let st = stats.get(id).filter(|s| !s.dead)?;
                let e = w.entry(w.index(id)?);
                if !e.traits.actor || !e.shown() {
                    return None;
                }
                let foe = me.is_some_and(|m| st.is_enemy(&m) || m.is_enemy(&st) && st.in_combat);
                Some((u8render::project(e.it.x, e.it.y, 0), foe))
            })
            .collect()
    }
}

/// What to do next on a map drawn at `r` (canvas pixels) round `centre` (picture pixels) at `k`:
/// a star at `goal` (picture pixels) if it's in view, else an arrow at the map's edge pointing
/// its way from the middle (gold for the main story, silver for a side quest: `colour`).
#[allow(clippy::too_many_arguments)]
fn goal_mark(canvas: &mut Canvas, r: [i32; 4], centre: (f32, f32), k: f32, goal: (f32, f32), s: i32, colour: [u8; 4]) {
    let x = r[0] + r[2] / 2 + ((goal.0 - centre.0) * k).round() as i32;
    let y = r[1] + r[3] / 2 + ((goal.1 - centre.1) * k).round() as i32;
    let inset = 8 * s.max(1);
    if (r[0] + inset..r[0] + r[2] - inset).contains(&x) && (r[1] + inset..r[1] + r[3] - inset).contains(&y) {
        crate::objectives::star(canvas, (x, y), s, colour);
        return;
    }
    let (mx, my) = ((r[0] + r[2] / 2) as f32, (r[1] + r[3] / 2) as f32);
    let (dx, dy) = (x as f32 - mx, y as f32 - my);
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let (ux, uy) = (dx / len, dy / len);
    let edge = 9.0 * s.max(1) as f32;
    let (hw, hh) = (r[2] as f32 / 2.0 - edge, r[3] as f32 / 2.0 - edge);
    let t = (hw / ux.abs().max(1e-3)).min(hh / uy.abs().max(1e-3));
    crate::objectives::arrow(canvas, (mx + ux * t, my + uy * t), (ux, uy), s, colour);
}

/// `people` on the chart drawn at `r` (canvas pixels) round `centre` (picture pixels) at `k`, as
/// dots: red for those who'd fight, yellow the rest; only where it's been seen.
#[allow(clippy::too_many_arguments)]
fn draw_people(
    canvas: &mut Canvas,
    people: &[((i32, i32), bool)],
    p: &Picture,
    seen: &Seen,
    r: [i32; 4],
    centre: (f32, f32),
    k: f32,
    s: i32,
) {
    for &(spot, foe) in people {
        if !seen.contains(&(spot.0.div_euclid(FOG_CELL), spot.1.div_euclid(FOG_CELL))) {
            continue;
        }
        let (px, py) = p.spot(spot);
        let x = r[0] + r[2] / 2 + ((px - centre.0) * k).round() as i32;
        let y = r[1] + r[3] / 2 + ((py - centre.1) * k).round() as i32;
        if (r[0]..r[0] + r[2]).contains(&x) && (r[1]..r[1] + r[3]).contains(&y) {
            dot(canvas, (x, y), s, if foe { [214, 40, 40, 255] } else { [236, 206, 64, 255] });
        }
    }
}

impl crate::App {
    /// M: the big map of the Avatar's area, round him; M again (or Esc) puts it away. The game
    /// waits meanwhile.
    pub(super) fn open_map(&mut self) {
        if self.maps.big.is_some() {
            return self.close_map();
        }
        self.let_go_of_everything();
        self.show_area(self.game.world.map());
    }

    pub(super) fn close_map(&mut self) {
        (self.maps.big, self.maps.drag) = (None, None);
        self.dirty = true;
    }

    /// Show area `map` big: round the Avatar if he's there (else its middle), as near as a
    /// quarter-size, or all of it if that's bigger.
    fn show_area(&mut self, map: u16) {
        let here = self.game.world.map();
        let (view, spot) = (self.view_size(), self.avatar_spot());
        let Some(p) = self.maps.picture(&self.game.data, map, here) else {
            return self.notice("There's no map of that.");
        };
        let size = p.size();
        let centre = match spot.filter(|_| map == here) {
            Some(s) => p.spot(s),
            None => (size.0 as f32 / 2.0, size.1 as f32 / 2.0),
        };
        let least = Maps::least_zoom(size, (view.0 as i32, view.1 as i32));
        (self.maps.big, self.maps.centre, self.maps.zoom) = (Some(map), centre, least.max(0.25));
        self.dirty = true;
    }

    /// The least zoom for the big map's area now (all of it shows).
    fn least_map_zoom(&mut self) -> f32 {
        let (Some(map), here, view) = (self.maps.big, self.game.world.map(), self.view_size()) else { return 0.1 };
        let size = self.maps.picture(&self.game.data, map, here).map_or((1, 1), |p| p.size());
        Maps::least_zoom(size, (view.0 as i32, view.1 as i32))
    }

    /// A key while the big map is up: Esc or M put it away; the arrows (or A/D, Page Up/Down)
    /// go area to area; Home back to the Avatar's; + and - zoom. Full screen, the settings and
    /// quitting still work.
    pub(super) fn map_key(&mut self, k: winit::keyboard::KeyCode) {
        use winit::keyboard::KeyCode as K;
        let Some(now) = self.maps.big else { return };
        match k {
            K::Escape | K::KeyM => self.close_map(),
            K::ArrowLeft
            | K::ArrowUp
            | K::KeyA
            | K::KeyW
            | K::PageUp
            | K::ArrowRight
            | K::ArrowDown
            | K::KeyD
            | K::KeyS
            | K::PageDown => {
                let back = matches!(k, K::ArrowLeft | K::ArrowUp | K::KeyA | K::KeyW | K::PageUp);
                // (Only areas been to: the rest are unknown.)
                let here = self.game.world.map();
                let known: Vec<u16> = self
                    .game
                    .maps()
                    .iter()
                    .copied()
                    .filter(|&m| m == here || self.maps.seen.get(&m).is_some_and(|s| !s.is_empty()))
                    .collect();
                if let Some(m) = next_area(&known, now, if back { -1 } else { 1 }) {
                    self.show_area(m);
                }
            }
            K::Home => self.show_area(self.game.world.map()),
            K::Equal | K::NumpadAdd | K::Minus | K::NumpadSubtract => {
                let least = self.least_map_zoom();
                let n = if matches!(k, K::Equal | K::NumpadAdd) { 1.0 } else { -1.0 };
                self.maps.zoom_by(n, (0.0, 0.0), least);
            }
            _ => {
                if let Some(c @ (crate::Command::Quit | crate::Command::Fullscreen | crate::Command::Settings)) =
                    crate::input::bind(k, self.mods)
                {
                    self.command(c);
                }
            }
        }
        self.dirty = true;
    }

    /// The mouse on the big map: the left (or middle) button drags it about; the right puts it
    /// away.
    pub(super) fn map_button(&mut self, left: bool, middle: bool, down: bool) {
        match (left || middle, down) {
            (true, true) => self.maps.drag = Some(self.mouse),
            (true, false) => self.maps.drag = None,
            (false, true) => self.close_map(),
            _ => {}
        }
        if !down {
            (self.left, self.right) = (false, false);
        }
    }

    /// The wheel on the big map: zoom about the pointer.
    pub(super) fn map_wheel(&mut self, notches: f32) {
        let r = big_rect(self.view_size());
        let (gx, gy) = self.mouse_game();
        let at = ((gx - r[0]) as f32 - r[2] as f32 / 2.0, (gy - r[1]) as f32 - r[3] as f32 / 2.0);
        let least = self.least_map_zoom();
        self.maps.zoom_by(notches, at, least);
        self.dirty = true;
    }

    /// The pointer moved over the big map: a drag moves it with the pointer.
    pub(super) fn map_moved(&mut self, p: (f64, f64)) {
        if let Some(from) = self.maps.drag {
            let k = self.view.scale as f32 * self.maps.zoom; // (window pixels to a game pixel)
            let (dx, dy) = ((p.0 - from.0) as f32 / k, (p.1 - from.1) as f32 / k);
            self.maps.centre = (self.maps.centre.0 - dx, self.maps.centre.1 - dy);
            self.maps.drag = Some(p);
            self.dirty = true;
        }
        self.mouse = p;
    }

    /// The big map over everything (but the settings): the area, the Avatar's mark if he's in
    /// it, its name and the keys over it.
    pub(super) fn draw_big_map(&mut self, canvas: &mut Canvas, ui_ss: u32, (vw, vh): (u32, u32)) {
        let Some(map) = self.maps.big else { return };
        let (here, spot, s) = (self.game.world.map(), self.avatar_spot(), ui_ss as i32);
        u8render::text::block(canvas, ui_ss, [0, 0, vw as i32, vh as i32], [0, 0, 0, 255]);
        let r = big_rect((vw, vh));
        u8render::text::block(canvas, ui_ss, [r[0] - 1, r[1] - 1, r[2] + 2, r[3] + 2], EDGE);
        let (centre, zoom) = (self.maps.centre, self.maps.zoom);
        let people = if map == here { self.people() } else { vec![] };
        let goals: Vec<_> = self.objectives.all().cloned().collect();
        let seen = self.maps.seen.remove(&map).unwrap_or_default(); // (put back below)
        let Some(p) = self.maps.picture(&self.game.data, map, here) else {
            self.maps.seen.insert(map, seen);
            return;
        };
        let rc = [r[0] * s, r[1] * s, r[2] * s, r[3] * s];
        p.show(canvas, rc, centre, zoom * s as f32, &seen);
        draw_people(canvas, &people, p, &seen, rc, centre, zoom * s as f32, s);
        // What to do next, if it's here: a star (seen or not: it's where to go), or out of view
        // an arrow at the map's edge its way. The main story's last, over the side quests'.
        for g in goals.iter().rev() {
            if let Some(at) = g.mark_on(map, here) {
                let goal = p.spot(u8render::project(at.0, at.1, 0));
                goal_mark(canvas, rc, centre, zoom * s as f32, goal, s, g.colour());
            }
        }
        if let Some(a) = spot.filter(|_| map == here) {
            let (ax, ay) = p.spot(a);
            let x = rc[0] + rc[2] / 2 + ((ax - centre.0) * zoom * s as f32).round() as i32;
            let y = rc[1] + rc[3] / 2 + ((ay - centre.1) * zoom * s as f32).round() as i32;
            if (rc[0]..rc[0] + rc[2]).contains(&x) && (rc[1]..rc[1] + rc[3]).contains(&y) {
                mark(canvas, (x, y), s);
            }
        }
        if !seen.is_empty() {
            self.maps.seen.insert(map, seen);
        }
        let Some(ui) = &self.ui else { return };
        let pal = &self.game.data.palette;
        let name = crate::draw::small_text(ui, &area_name(map), pal);
        u8render::text::draw_plain(canvas, ui_ss, &name, BIG_EDGE, (BIG_TOP - name.h as i32) / 2);
        let help = "Arrows: other areas   Wheel: zoom   Drag: move   Home: here   M: close";
        let help = crate::draw::small_text(ui, help, pal);
        let x = (vw as i32 - BIG_EDGE - help.w as i32).max(BIG_EDGE + name.w as i32 + 12);
        u8render::text::draw_plain(canvas, ui_ss, &help, x, (BIG_TOP - help.h as i32) / 2);
        // What to do next, along the bottom (and where, if it's another area): the main story,
        // then each side quest begun, a gap between them.
        if !goals.is_empty() {
            // Each wrapped at word breaks to at most a third of the view across, the lines
            // centred, the box under them as wide as the widest.
            let most = (vw as i32 / 3).max(110);
            let text = |s: &str| crate::draw::small_text(ui, s, pal);
            let mut lines: Vec<Option<String>> = vec![]; // (None: the gap between two)
            for g in &goals {
                if !lines.is_empty() {
                    lines.push(None);
                }
                let mut line = g.line();
                // (An area with no name of its own goes unnamed: "Pagan" says nothing.)
                let place = g.area.filter(|&m| m != map).map(crate::presence::place);
                if let Some(p) = place.filter(|&p| p != "Pagan") {
                    line.push_str(&format!(" ({p})"));
                }
                let first = lines.len();
                for word in line.split_whitespace() {
                    let started = lines.len() > first; // (this one's begun: add to its last line)
                    match lines.last_mut() {
                        Some(Some(l)) if started && text(&format!("{l} {word}")).w as i32 <= most => {
                            l.push(' ');
                            l.push_str(word);
                        }
                        _ => lines.push(Some(word.to_string())),
                    }
                }
            }
            let imgs: Vec<_> = lines.iter().map(|l| l.as_deref().map(text)).collect();
            let row = imgs.iter().flatten().map(|i| i.h as i32).max().unwrap_or(9) + 2;
            let gap = row / 2;
            let tall: i32 = imgs.iter().map(|i| if i.is_some() { row } else { gap }).sum();
            let wide = imgs.iter().flatten().map(|i| i.w as i32).max().unwrap_or(0);
            let top = vh as i32 - BIG_EDGE - 4 - tall;
            let x0 = (vw as i32 - wide) / 2;
            u8render::text::shade(canvas, ui_ss, [x0 - 5, top - 3, wide + 10, tall + 4]);
            let mut y = top;
            for img in &imgs {
                match img {
                    Some(img) => {
                        let x = (vw as i32 - img.w as i32) / 2;
                        u8render::text::draw_plain(canvas, ui_ss, img, x, y);
                        y += row;
                    }
                    None => y += gap,
                }
            }
        }
    }

    /// The buttons beside the small map: the backpack and the Avatar (his paperdoll), each on a
    /// dark square in the map's edge colour, lit under the pointer.
    pub(super) fn draw_map_buttons(&mut self, canvas: &mut Canvas, ui_ss: u32, view: (u32, u32)) {
        let (s, mouse) = (ui_ss as i32, self.mouse_game());
        for (r, &(_, shape, frame)) in button_rects(view).iter().zip(&BUTTONS) {
            let over = (r[0]..r[0] + r[2]).contains(&mouse.0) && (r[1]..r[1] + r[3]).contains(&mouse.1);
            let edge = if over { [200, 170, 110, 255] } else { EDGE };
            u8render::text::block(canvas, ui_ss, [r[0] - 1, r[1] - 1, r[2] + 2, r[3] + 2], edge);
            u8render::text::block(canvas, ui_ss, *r, [22, 20, 18, 255]);
            let Some(sp) = self.ui_cache.get(&self.game.data, shape, frame, false) else { continue };
            let rc = [r[0] * s, r[1] * s, r[2] * s, r[3] * s];
            // Centred across; down, centred if it fits, else from its top (his head and
            // shoulders), a little in.
            let x = rc[0] + (rc[2] - sp.w as i32) / 2;
            let y = if (sp.h as i32) <= rc[3] { rc[1] + (rc[3] - sp.h as i32) / 2 } else { rc[1] + 2 * s };
            blit_within(canvas, &sp, (x, y), rc);
        }
    }

    /// A press on a button beside the small map (when it's shown): what it opens, opened.
    pub(super) fn map_button_press(&mut self) -> bool {
        let Some(c) = self.map_button_at(self.view_size(), self.mouse_game()) else { return false };
        self.command(c);
        self.dirty = true;
        true
    }

    /// Which button beside the small map is at `(x, y)` (interface pixels) on a `view` overlay,
    /// if they're shown: what it opens.
    fn map_button_at(&self, view: (u32, u32), (x, y): (i32, i32)) -> Option<crate::Command> {
        if !self.settings.minimap || self.maps.big.is_some() {
            return None;
        }
        let k = button_rects(view)
            .iter()
            .position(|r| (r[0]..r[0] + r[2]).contains(&x) && (r[1]..r[1] + r[3]).contains(&y))?;
        Some(BUTTONS[k].0)
    }

    /// The small map in the top-right corner: the Avatar's area round him, his mark in the
    /// middle, the place's name under it.
    pub(super) fn draw_small_map(&mut self, canvas: &mut Canvas, ui_ss: u32, view: (u32, u32)) {
        let (here, s) = (self.game.world.map(), ui_ss as i32);
        let Some(spot) = self.avatar_spot() else { return };
        let r = small_rect(view);
        let people = self.people();
        let goals: Vec<_> = self.objectives.all().filter_map(|g| Some((g.mark_on(here, here)?, g.colour()))).collect();
        let seen = self.maps.seen.remove(&here).unwrap_or_default(); // (put back below)
        let Some(p) = self.maps.picture(&self.game.data, here, here) else {
            self.maps.seen.insert(here, seen);
            return;
        };
        u8render::text::block(canvas, ui_ss, [r[0] - 1, r[1] - 1, r[2] + 2, r[3] + 2], EDGE);
        let rc = [r[0] * s, r[1] * s, r[2] * s, r[3] * s];
        p.show(canvas, rc, p.spot(spot), SMALL_ZOOM * s as f32, &seen);
        draw_people(canvas, &people, p, &seen, rc, p.spot(spot), SMALL_ZOOM * s as f32, s.max(1));
        // What to do next, if it's on this area: a star, or an arrow at the edge its way (the
        // main story's over the side quests').
        for &(at, colour) in goals.iter().rev() {
            let goal = p.spot(u8render::project(at.0, at.1, 0));
            goal_mark(canvas, rc, p.spot(spot), SMALL_ZOOM * s as f32, goal, s, colour);
        }
        self.maps.seen.insert(here, seen);
        mark(canvas, (rc[0] + rc[2] / 2, rc[1] + rc[3] / 2), s.max(1));
        let Some(ui) = &self.ui else { return };
        let name = crate::draw::small_text(ui, crate::presence::place(here), &self.game.data.palette);
        let (x, y) = (r[0] + (r[2] - name.w as i32) / 2, r[1] + r[3] + 2);
        u8render::text::shade(canvas, ui_ss, [x - 2, y - 1, name.w as i32 + 4, name.h as i32 + 2]);
        u8render::text::draw_plain(canvas, ui_ss, &name, x, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An area is drawn whole and halved down; shown, its middle is where it's put, and outside
    /// it is the sea. With `U8_SHOTS` set, the big and small maps are written there as PPM.
    #[test]
    #[ignore] // needs U8 data
    fn an_area_draws_whole_and_shows_at_any_zoom() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let gd = GameData::load_fixed(std::path::Path::new(&dir)).unwrap();
        let t = std::time::Instant::now();
        let p = Picture::draw(&gd, 40).expect("Tenebrae");
        eprintln!("map 40 drawn in {:?}, {:?}, {} levels", t.elapsed(), p.size(), p.levels.len());
        assert!(p.levels.len() > 4 && p.levels.last().unwrap().w <= 128);
        let (w, h) = p.size();
        let (vw, vh) = (320u32, 200u32);
        let mut px = vec![0u8; (vw * vh * 4) as usize];
        let mut canvas = Canvas::new(&mut px, vw, vh);
        let all = Maps::least_zoom(p.size(), (vw as i32, vh as i32));
        assert!(all * w as f32 <= vw as f32 && all * h as f32 <= vh as f32, "all of it fits");
        // Nothing seen yet: fog over it all. Then the left half seen.
        let mid = |px: &[u8]| {
            let i = ((vh / 2 * vw + vw / 2 - 2) * 4) as usize;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        p.show(&mut canvas, [0, 0, vw as i32, vh as i32], (w as f32 / 2.0, h as f32 / 2.0), all, &Seen::default());
        assert_eq!(mid(canvas.px), FOG, "nothing seen: fog");
        let mut m = Maps::default();
        m.reveal(40, [p.origin.0 as f32, p.origin.1 as f32, w as f32 / 2.0, h as f32]);
        let seen = m.seen.get(&40).unwrap().clone();
        p.show(&mut canvas, [0, 0, vw as i32, vh as i32], (w as f32 / 2.0, h as f32 / 2.0), all, &seen);
        assert_eq!(&canvas.px[0..4], &SEA, "the corner's off the map");
        if let Ok(out) = std::env::var("U8_SHOTS") {
            let mut ppm = format!("P6 {vw} {vh} 255\n").into_bytes();
            px.chunks(4).for_each(|p| ppm.extend(&p[..3]));
            std::fs::write(format!("{out}/map_half_seen.ppm"), ppm).unwrap();
        }
        let mut canvas = Canvas::new(&mut px, vw, vh);
        let right = |px: &[u8]| {
            let i = ((vh / 2 * vw + vw / 2 + (all * w as f32 / 4.0) as u32) * 4) as usize;
            [px[i], px[i + 1], px[i + 2], px[i + 3]]
        };
        p.show(&mut canvas, [0, 0, vw as i32, vh as i32], (w as f32 / 2.0, h as f32 / 2.0), all, &seen);
        assert_eq!(right(canvas.px), FOG, "the right half unseen");
        // What's seen keeps (with the save) as bytes and comes back the same.
        let mut back = Maps::default();
        back.set_fog(&m.fog_bytes());
        assert_eq!(back.seen, m.seen);
        let all_seen: Seen = (p.origin.0 / FOG_CELL - 1..(p.origin.0 + w as i32) / FOG_CELL + 1)
            .flat_map(|x| (p.origin.1 / FOG_CELL - 1..(p.origin.1 + h as i32) / FOG_CELL + 1).map(move |y| (x, y)))
            .collect();
        p.show(&mut canvas, [0, 0, vw as i32, vh as i32], (w as f32 / 2.0, h as f32 / 2.0), all, &all_seen);
        // (All of it seen, and a closer look at its middle.)
        if let Ok(out) = std::env::var("U8_SHOTS") {
            let (bw, bh) = (960u32, 600u32);
            for (name, k) in
                [("map_chart", Maps::least_zoom(p.size(), (bw as i32, bh as i32))), ("map_chart_close", 0.5)]
            {
                let mut big = vec![0u8; (bw * bh * 4) as usize];
                let mut c = Canvas::new(&mut big, bw, bh);
                p.show(&mut c, [0, 0, bw as i32, bh as i32], (w as f32 / 2.0, h as f32 / 2.0), k, &all_seen);
                let mut ppm = format!("P6 {bw} {bh} 255\n").into_bytes();
                big.chunks(4).for_each(|p| ppm.extend(&p[..3]));
                std::fs::write(format!("{out}/{name}.ppm"), ppm).unwrap();
            }
        }
        if let Ok(out) = std::env::var("U8_SHOTS") {
            let mut ppm = format!("P6 {vw} {vh} 255\n").into_bytes();
            px.chunks(4).for_each(|p| ppm.extend(&p[..3]));
            std::fs::write(format!("{out}/map_big.ppm"), ppm).unwrap();
        }
        // Zoomed in about a spot: that spot stays put.
        let mut m = Maps { centre: (w as f32 / 2.0, h as f32 / 2.0), zoom: all, ..Default::default() };
        let at = (40.0, -20.0);
        let before = (m.centre.0 + at.0 / m.zoom, m.centre.1 + at.1 / m.zoom);
        m.zoom_by(3.0, at, all);
        let after = (m.centre.0 + at.0 / m.zoom, m.centre.1 + at.1 / m.zoom);
        assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01);
        assert!(m.zoom > all);
        m.zoom_by(-100.0, at, all);
        assert_eq!(m.zoom, all, "never smaller than all of it");
        assert_eq!(next_area(&[3, 40, 41], 41, 1), Some(3));
        assert_eq!(next_area(&[3, 40, 41], 3, -1), Some(41));
    }

    fn ppm(px: &[u8], (w, h): (u32, u32), name: &str) {
        if let Ok(out) = std::env::var("U8_SHOTS") {
            let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
            px.chunks(4).for_each(|p| ppm.extend(&p[..3]));
            std::fs::write(format!("{out}/{name}.ppm"), ppm).unwrap();
        }
    }

    /// In the game (no window): M opens the big map on the Avatar's area with his mark; the
    /// arrows go to other areas and Home back; the wheel zooms; Esc puts it away; the game waits
    /// while it's up. The small map shows his area round him in the top-right corner.
    #[test]
    #[ignore] // needs U8 data
    fn the_map_opens_switches_areas_and_closes() {
        use winit::keyboard::KeyCode as K;
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let root = std::path::PathBuf::from(&dir);
        let game = u8engine::Game::open(&root, Some(0), None).unwrap();
        let mut app = crate::App::new(game, &root);
        let here = app.game.world.map();
        let waiting = app.menu_open(); // (as it was before)
                                       // (As if he'd looked about: no window to see with here.)
        let (ax, ay) = app.avatar_spot().unwrap();
        app.maps.reveal(here, [ax as f32 - 500.0, ay as f32 - 300.0, 1000.0, 600.0]);
        let people = app.people();
        assert!(!people.is_empty(), "people about at the docks");
        app.update_objective(); // (what to do next: on the map too)
        app.command(crate::Command::Map);
        assert_eq!(app.maps.big, Some(here), "the Avatar's area");
        assert!(app.menu_open(), "the game waits");
        let view = (640u32, 400u32);
        let mut px = vec![0u8; (view.0 * view.1 * 4) as usize];
        app.draw_big_map(&mut Canvas::new(&mut px, view.0, view.1), 1, view);
        // His mark in the middle (the map opens round him): red.
        let r = big_rect(view);
        let (mx, my) = (r[0] + r[2] / 2, r[1] + r[3] / 2);
        let at = ((my as u32 * view.0 + mx as u32) * 4) as usize;
        assert_eq!(&px[at..at + 3], &[220, 30, 30], "his mark");
        // People as dots (Devon, beside him, under the gold star: he's what to do next).
        let gold = crate::objectives::GOLD;
        assert!(
            px.chunks(4).any(|p| p[..3] == [236, 206, 64] || p[..3] == [214, 40, 40])
                || px.chunks(4).any(|p| p == gold)
        );
        assert!(px.chunks(4).any(|p| p == gold), "what to do next: a star");
        // Moved well away from it: an arrow at the edge pointing back.
        let (keep, zoom) = (app.maps.centre, app.maps.zoom);
        (app.maps.centre, app.maps.zoom) = ((keep.0 + 3000.0, keep.1 + 2000.0), 1.0);
        let mut far = vec![0u8; (view.0 * view.1 * 4) as usize];
        app.draw_big_map(&mut Canvas::new(&mut far, view.0, view.1), 1, view);
        let gold_at: Vec<usize> =
            far.chunks(4).enumerate().filter(|(_, p)| *p == gold).map(|(i, _)| i % view.0 as usize).collect();
        assert!(!gold_at.is_empty(), "an arrow its way");
        assert!(gold_at.iter().all(|&x| x < view.0 as usize / 3), "at the edge towards it (up and left)");
        (app.maps.centre, app.maps.zoom) = (keep, zoom);
        ppm(&px, view, "map_big_ingame");
        // A long one wraps, in a narrower box (rows of the box's colour well above the bottom).
        let now = app.objectives.now.clone();
        app.objectives.now = Some(crate::objectives::Now { quest: None, step: 3, area: Some(8), at: None, via: None });
        let mut long = vec![0u8; (view.0 * view.1 * 4) as usize];
        app.draw_big_map(&mut Canvas::new(&mut long, view.0, view.1), 1, view);
        ppm(&long, view, "map_big_wrapped");
        let text_rows = (0..view.1)
            .filter(|&y| (view.0 / 3..view.0 * 2 / 3).any(|x| long[((y * view.0 + x) * 4) as usize] > 200))
            .filter(|&y| y > view.1 - 60)
            .count();
        assert!(text_rows > 12, "two lines or more: {text_rows} rows of text");
        // A side quest besides: a silver star of its own, and its line under the main story's.
        app.objectives.now = now.clone();
        let me = app.game.world.get(crate::AVATAR).map(|a| (a.x - 200, a.y + 100, a.z)).unwrap();
        app.objectives.side =
            vec![crate::objectives::Now { quest: Some(0), step: 2, area: Some(here), at: Some(me), via: None }];
        let mut both = vec![0u8; (view.0 * view.1 * 4) as usize];
        app.draw_big_map(&mut Canvas::new(&mut both, view.0, view.1), 1, view);
        ppm(&both, view, "map_big_side");
        let silver = crate::objectives::SILVER;
        assert!(both.chunks(4).any(|p| p == silver), "a side quest's silver star");
        assert!(both.chunks(4).any(|p| p == gold), "and the main story's gold one");
        app.objectives.side.clear();
        let z = app.maps.zoom;
        app.map_wheel(2.0);
        assert!(app.maps.zoom > z, "the wheel zooms in");
        app.map_key(K::ArrowRight);
        assert_eq!(app.maps.big, Some(here), "no other area been to: nowhere else to go");
        // Been to another: the arrows go there.
        let been = *app.game.maps().iter().find(|&&m| m != here).unwrap();
        app.maps.reveal(been, [0.0, 0.0, 640.0, 400.0]);
        app.map_key(K::ArrowRight);
        let other = app.maps.big.unwrap();
        assert_eq!(other, been, "another area");
        app.draw_big_map(&mut Canvas::new(&mut px, view.0, view.1), 1, view);
        ppm(&px, view, "map_big_other");
        app.map_key(K::Home);
        assert_eq!(app.maps.big, Some(here), "back to his");
        app.map_key(K::Escape);
        assert_eq!(app.maps.big, None);
        assert_eq!(app.menu_open(), waiting, "as it was");
        // The small map, over the corner of a view.
        let mut px = vec![0u8; (view.0 * view.1 * 4) as usize];
        app.draw_small_map(&mut Canvas::new(&mut px, view.0, view.1), 1, view);
        let s = small_rect(view);
        let (mx, my) = (s[0] + s[2] / 2, s[1] + s[3] / 2);
        let at = ((my as u32 * view.0 + mx as u32) * 4) as usize;
        assert_eq!(&px[at..at + 3], &[220, 30, 30], "his mark in the middle");
        let gold = crate::objectives::GOLD;
        assert!(px.chunks(4).any(|p| p == gold), "what to do next on it (Devon, beside him)");
        ppm(&px, view, "map_small");
    }

    /// The backpack and the Avatar beside the small map: drawn there (not just their squares),
    /// and a press on one is taken (the rest of the screen isn't).
    #[test]
    #[ignore] // needs U8 data
    fn the_buttons_by_the_small_map() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let root = std::path::PathBuf::from(&dir);
        let game = u8engine::Game::open(&root, Some(0), None).unwrap();
        let mut app = crate::App::new(game, &root);
        let view = (640u32, 400u32);
        let mut px = vec![0u8; (view.0 * view.1 * 4) as usize];
        app.draw_small_map(&mut Canvas::new(&mut px, view.0, view.1), 1, view);
        app.draw_map_buttons(&mut Canvas::new(&mut px, view.0, view.1), 1, view);
        ppm(&px, view, "map_buttons");
        let rects = button_rects(view);
        let map = small_rect(view);
        for r in rects {
            assert!(r[0] + r[2] < map[0], "left of the map");
            let colours: std::collections::HashSet<[u8; 3]> = (r[1]..r[1] + r[3])
                .flat_map(|y| (r[0]..r[0] + r[2]).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let d = ((y as u32 * view.0 + x as u32) * 4) as usize;
                    [px[d], px[d + 1], px[d + 2]]
                })
                .collect();
            assert!(colours.len() > 8, "a picture on it, not a plain square: {} colours", colours.len());
        }
        let at = |r: [i32; 4]| (r[0] + r[2] / 2, r[1] + r[3] / 2);
        use crate::Command as C;
        assert!(matches!(app.map_button_at(view, at(rects[0])), Some(C::Backpack)), "the backpack");
        assert!(matches!(app.map_button_at(view, at(rects[1])), Some(C::Paperdoll)), "the Avatar");
        assert!(app.map_button_at(view, at(map)).is_none(), "the map itself isn't a button");
        app.maps.big = Some(app.game.world.map());
        assert!(app.map_button_at(view, at(rects[0])).is_none(), "not under the big map");
        (app.maps.big, app.settings.minimap) = (None, false);
        assert!(app.map_button_at(view, at(rects[1])).is_none(), "no small map, no buttons");
    }
}
