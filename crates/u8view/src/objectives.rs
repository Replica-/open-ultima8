//! What to do next (ours): the main story as steps, each done by the game's own story flags
//! (EUSECODE.FLX's named globals: `devonMet`, `nowScion`, `hasHeart`…), each worded only as the
//! Avatar would know it by then, each with where it leads (a person, found wherever they are; a
//! thing, by its shape; or an area). The step shown is the one after the furthest done, so one
//! skipped or done out of order doesn't hold it back. Shown on the big map only (M): a line along
//! its foot, a gold star where it is, an arrow at the map's edge if that's out of view.
//!
//! The steps follow the Ultima Codex's walkthrough, checked against two others.
use super::*;
use std::collections::HashMap;

/// Where a step leads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Target {
    /// A person, by their name in the scripts (their class, 1024 on from their number).
    Person(&'static str),
    /// A thing, by its shape (found on the Avatar's area first, else on any).
    Shape(u32),
    /// Somewhere on this area.
    Area(u16),
}

pub(crate) struct Step {
    /// Done once any of these story flags is set.
    pub done: &'static [&'static str],
    pub text: &'static str,
    pub target: Target,
}

use Target::*;

/// The main story, in order.
pub(crate) const STEPS: &[Step] = &[
    Step { done: &["devonMet"], text: "Talk to the fisherman who pulled you from the sea.", target: Person("DEVON") },
    Step {
        done: &["toranDead", "secondexecution"],
        text: "Something is happening on the docks. Go and see.",
        target: Area(3),
    },
    Step {
        done: &["benticSaidMythran"],
        text: "Devon says Bentic, the scholar at the library in Tenebrae, may know how to leave Pagan.",
        target: Person("BENTIC"),
    },
    Step {
        done: &["mythranMet"],
        text: "Bentic named Mythran, a mage who lives on the Plateau. Find the way up through the caves north of Tenebrae.",
        target: Person("MYTHRAN"),
    },
    Step { done: &["mythDoneLeave"], text: "Ask Mythran how you might leave Pagan.", target: Person("MYTHRAN") },
    Step {
        done: &["toldDagger"],
        text: "Seek out Vividos, keeper of the cemetery, and offer him your help.",
        target: Person("VIVIDOS"),
    },
    Step { done: &["haveDagger"], text: "Recover the dagger stolen from Vividos.", target: Shape(571) },
    Step {
        done: &["isApprentice", "nowApprentice"],
        text: "Return the dagger to Vividos.",
        target: Person("VIVIDOS"),
    },
    Step {
        done: &["nowCaretaker", "haveReagentsDone"],
        text: "Gather the reagents Vividos asked for, a dead man's elbow and an executioner's hood, and bring them to him.",
        target: Person("VIVIDOS"),
    },
    Step {
        done: &["metNec6"],
        text: "Seek out the necromancers in the Catacombs and learn what they can teach.",
        target: Area(49),
    },
    Step {
        done: &["lithosMet"],
        text: "Find Lithos, the Titan of Earth, beyond the Hall of the Mountain King.",
        target: Shape(433),
    },
    Step {
        done: &["nowScion"],
        text: "Return to Vividos with Lithos's word, and see Lothian laid to rest.",
        target: Person("VIVIDOS"),
    },
    Step {
        done: &["gotObTip"],
        text: "Explore beyond the door marked 'Towards Fate' in the Catacombs.",
        target: Area(49),
    },
    Step { done: &["mordeaDead"], text: "Devon is to be executed. Find a way to save him.", target: Person("DEVON") },
    Step { done: &["hydrosFree"], text: "Free Hydros, the Titan of Water, at Carthax Lake.", target: Shape(80) },
    Step {
        done: &["hasOwnFoci"],
        text: "Go to Argentrock Isle and seek the Theurgists' teaching.",
        target: Person("XAVIER"),
    },
    Step { done: &["hasXavierFoci"], text: "Recover the focus stolen from Xavier.", target: Area(37) },
    Step { done: &["stratosMet"], text: "Meet Stratos, the Titan of Air, at Windy Point.", target: Shape(385) },
    Step {
        done: &["baneJoined", "vardionJoined"],
        text: "Cross to Daemon's Crag and seek a place among the Sorcerers.",
        target: Person("BANE"),
    },
    Step { done: &["gotTheSymbols"], text: "Pass the four trials of flame.", target: Area(12) },
    Step { done: &["hasTongue"], text: "Take the Tongue of Flame from Malchir.", target: Person("MALCHIR") },
    Step { done: &["pyrosFree"], text: "Free Pyros, the Titan of Fire.", target: Shape(109) },
    Step {
        done: &["mythranSaidBlackLore", "blackLoreSeen"],
        text: "Ask Mythran what he knows of blackrock.",
        target: Person("MYTHRAN"),
    },
    Step { done: &["hasTear"], text: "Get the Tear of the Seas. Devon holds the key to it.", target: Person("DEVON") },
    Step { done: &["hasHeart"], text: "Get the Heart of Earth from the Pit of the Dead, off Stone Cove.", target: Area(31) },
    Step { done: &["hasBreath"], text: "Take the Breath of Air from Stratos at Windy Point.", target: Shape(385) },
    Step {
        done: &[],
        text: "Charge the Titans' gifts on their planes (Mythran sells Ethereal Travel), set them on the pentagram, and open the way home.",
        target: Area(43),
    },
];

/// The step shown now: where it's done flags say, and where it leads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Now {
    pub step: usize,
    /// Its area, and the place there (none for a whole area).
    pub area: Option<u16>,
    pub at: Option<(i32, i32, i32)>,
    /// When it's on another area: the way out of the Avatar's towards it (the nearest
    /// teleporter on the shortest way there), if there's a known way.
    pub via: Option<(i32, i32, i32)>,
}

impl Now {
    /// Where to mark it on area `map`, the Avatar being on `here`: on its own area, where it is;
    /// on his, when it's elsewhere, the way out towards it.
    pub fn mark_on(&self, map: u16, here: u16) -> Option<(i32, i32, i32)> {
        if self.area == Some(map) {
            self.at
        } else if map == here {
            self.via
        } else {
            None
        }
    }
}

/// The way between areas: teleporters (teleport eggs), each from an area, at a place, to an area.
type Exit = (u16, (i32, i32, i32), u16);

/// Every area's teleporters (from FIXED.DAT's teleport eggs).
fn exits(gd: &u8data::GameData, maps: &[u16]) -> Vec<Exit> {
    let mut out = vec![];
    for &m in maps {
        let w = u8engine::world::World::build(gd, m);
        for &idx in w.eggs() {
            let e = w.entry(idx);
            let it = e.it;
            if e.traits.family == u8data::typeflag::family::TELEPORTEGG
                && u8engine::eggs::is_teleporter(&it)
                && it.mapnum as u16 != m
            {
                out.push((m, (it.x, it.y, it.z), it.mapnum as u16));
            }
        }
    }
    out
}

/// The first area on the shortest way from `from` to `to` through `exits` (None: no way known,
/// or already there).
fn next_area(exits: &[Exit], from: u16, to: u16) -> Option<u16> {
    let mut came: HashMap<u16, u16> = HashMap::new();
    let mut queue = std::collections::VecDeque::from([from]);
    while let Some(m) = queue.pop_front() {
        if m == to {
            let mut step = to;
            while came.get(&step) != Some(&from) {
                step = *came.get(&step)?;
            }
            return Some(step);
        }
        for &(a, _, b) in exits {
            if a == m && b != from && !came.contains_key(&b) {
                came.insert(b, m);
                queue.push_back(b);
            }
        }
    }
    None
}

/// An area and a place on it (world units).
type Spot = (u16, (i32, i32, i32));

/// What's been found out about the story's people and things.
#[derive(Default)]
pub(crate) struct Objectives {
    /// People's numbers by name (from the scripts' class names).
    people: HashMap<String, u16>,
    /// Where each shape asked for was found; None: nowhere.
    shapes: HashMap<u32, Option<Spot>>,
    /// The ways between areas (found once, when first needed).
    exits: Option<Vec<Exit>>,
    pub now: Option<Now>,
}

/// The step after the furthest whose story flags are set (`flag` tells if one is).
pub(crate) fn current(flag: impl Fn(&str) -> bool) -> usize {
    STEPS.iter().rposition(|s| s.done.iter().any(|f| flag(f))).map_or(0, |i| i + 1)
}

impl App {
    /// Is story flag `name` set?
    fn story_flag(&self, name: &str) -> bool {
        let Some(s) = &self.game.scripts else { return false };
        s.usecode
            .globals
            .iter()
            .find(|g| g.name == name)
            .is_some_and(|g| s.vm.global_bits(g.offset as usize, g.size.max(1) as usize) != 0)
    }

    /// Person `name`'s number.
    fn person(&mut self, name: &str) -> Option<u16> {
        if self.objectives.people.is_empty() {
            if let Some(s) = &self.game.scripts {
                self.objectives.people =
                    (1024..1280u32).filter_map(|c| Some((s.usecode.class_name(c)?, (c - 1024) as u16))).collect();
            }
        }
        self.objectives.people.get(name).copied()
    }

    /// Where shape `shape` is: on the Avatar's area, else the first area that has one.
    fn find_shape(&mut self, shape: u32) -> Option<(u16, (i32, i32, i32))> {
        let w = &self.game.world;
        if let Some(it) = w.objects().filter_map(|id| w.get(id)).find(|it| it.shape == shape) {
            return Some((w.map(), (it.x, it.y, it.z)));
        }
        if let Some(found) = self.objectives.shapes.get(&shape) {
            return *found;
        }
        let gd = &self.game.data;
        let found = self.game.maps().iter().find_map(|&m| {
            let w = u8engine::world::World::build(gd, m);
            let it = w.objects().filter_map(|id| w.get(id)).find(|it| it.shape == shape)?;
            Some((m, (it.x, it.y, it.z)))
        });
        self.objectives.shapes.insert(shape, found);
        found
    }

    /// What to do next, and where (now and then: a person moves about).
    pub(super) fn update_objective(&mut self) {
        if !self.settings.objectives || self.game.scripts.is_none() {
            self.objectives.now = None;
            return;
        }
        let step = current(|f| self.story_flag(f));
        let now = STEPS.get(step).map(|s| {
            let (area, at) = match s.target {
                Person(name) => match self.person(name).and_then(|id| self.game.whereabouts(id)) {
                    Some((m, p)) => (Some(m), Some(p)),
                    None => (None, None),
                },
                Shape(shape) => match self.find_shape(shape) {
                    Some((m, p)) => (Some(m), Some(p)),
                    None => (None, None),
                },
                Area(m) => (Some(m), None),
            };
            Now { step, area, at, via: None }
        });
        // Elsewhere: the way out of this area towards it.
        let now = now.map(|mut n| {
            let here = self.game.world.map();
            if let Some(to) = n.area.filter(|&m| m != here) {
                n.via = self.way_towards(to);
            }
            n
        });
        if now != self.objectives.now {
            (self.objectives.now, self.dirty) = (now, true);
        }
    }

    /// The teleporter on the Avatar's area that starts the shortest way to area `to`: of those
    /// leading on that way, the nearest him.
    fn way_towards(&mut self, to: u16) -> Option<(i32, i32, i32)> {
        if self.objectives.exits.is_none() {
            self.objectives.exits = Some(exits(&self.game.data, self.game.maps()));
        }
        let all = self.objectives.exits.as_ref()?;
        let here = self.game.world.map();
        let step = next_area(all, here, to)?;
        let me = self.game.world.get(AVATAR)?;
        all.iter()
            .filter(|&&(a, _, b)| a == here && b == step)
            .map(|&(_, p, _)| p)
            .min_by_key(|p| (p.0 - me.x).abs() + (p.1 - me.y).abs())
    }

    /// Where the objective is on the Avatar's area, if it's there (world units).
    #[cfg(test)]
    pub(super) fn objective_here(&self) -> Option<(i32, i32, i32)> {
        let n = self.objectives.now.as_ref()?;
        (n.area == Some(self.game.world.map())).then_some(n.at).flatten()
    }
}

/// The objective's colour.
pub(crate) const GOLD: [u8; 4] = [250, 204, 60, 255];

/// A gold star (a diamond with a dark edge) at `(x, y)` (canvas pixels, `s` to an interface pixel).
pub(crate) fn star(canvas: &mut Canvas, (x, y): (i32, i32), s: i32) {
    let r = 5 * s.max(1);
    for dy in -r..=r {
        for dx in -r..=r {
            let d = dx.abs() + dy.abs();
            if d <= r {
                canvas.put(x + dx, y + dy, if d > r - s.max(1) { [30, 22, 8, 255] } else { GOLD });
            }
        }
    }
}

/// A gold arrow at `at` (canvas pixels) pointing along `dir` (a unit vector).
pub(crate) fn arrow(canvas: &mut Canvas, at: (f32, f32), dir: (f32, f32), s: i32) {
    let s = s.max(1) as f32;
    let (len, half) = (12.0 * s, 6.0 * s);
    let (px, py) = (-dir.1, dir.0); // (across it)
    let tip = (at.0 + dir.0 * len / 2.0, at.1 + dir.1 * len / 2.0);
    let base = (at.0 - dir.0 * len / 2.0, at.1 - dir.1 * len / 2.0);
    // Fill the triangle tip, base ± across, by its bounding box.
    let corners = [tip, (base.0 + px * half, base.1 + py * half), (base.0 - px * half, base.1 - py * half)];
    let (x0, x1) =
        (corners.iter().map(|c| c.0).fold(f32::MAX, f32::min), corners.iter().map(|c| c.0).fold(f32::MIN, f32::max));
    let (y0, y1) =
        (corners.iter().map(|c| c.1).fold(f32::MAX, f32::min), corners.iter().map(|c| c.1).fold(f32::MIN, f32::max));
    let side = |a: (f32, f32), b: (f32, f32), p: (f32, f32)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    for y in y0.floor() as i32..=y1.ceil() as i32 {
        for x in x0.floor() as i32..=x1.ceil() as i32 {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let (a, b, c) =
                (side(corners[0], corners[1], p), side(corners[1], corners[2], p), side(corners[2], corners[0], p));
            let inside = (a >= 0.0 && b >= 0.0 && c >= 0.0) || (a <= 0.0 && b <= 0.0 && c <= 0.0);
            if inside {
                // (A dark edge: near any side.)
                let m = [a, b, c].iter().map(|v| v.abs()).fold(f32::MAX, f32::min);
                canvas.put(x, y, if m < 1.4 * s * len / 2.0 { [30, 22, 8, 255] } else { GOLD });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every step's flags are the game's own (named in EUSECODE.FLX), every person is someone in
    /// its scripts; and the step shown is the one after the furthest done.
    #[test]
    #[ignore] // needs U8 data
    fn the_steps_name_the_games_own_flags_and_people() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let root = std::path::PathBuf::from(&dir);
        let game = u8engine::Game::open(&root, Some(0), None).unwrap();
        let mut app = App::new(game, &root);
        let names: Vec<String> =
            app.game.scripts.as_ref().unwrap().usecode.globals.iter().map(|g| g.name.clone()).collect();
        for s in STEPS {
            for f in s.done {
                assert!(names.iter().any(|n| n == f), "no story flag {f}");
            }
            if let Person(p) = s.target {
                assert!(app.person(p).is_some(), "nobody called {p}");
            }
        }
        assert_eq!(current(|_| false), 0);
        assert_eq!(current(|f| f == "mythranMet"), 4, "after the furthest done");
        assert_eq!(current(|f| f == "devonMet" || f == "nowScion"), 12, "skipped ones don't hold it back");
        // A new game: talk to Devon, who's there at the docks.
        app.settings.objectives = true;
        app.update_objective();
        let now = app.objectives.now.clone().unwrap();
        assert_eq!(now.step, 0);
        assert_eq!(now.area, Some(app.game.world.map()), "on this area");
        assert!(app.objective_here().is_some(), "and where he is");
        // The Titans and the dagger are found somewhere.
        for shape in [571, 433, 80, 385, 109] {
            assert!(app.find_shape(shape).is_some(), "shape {shape} somewhere");
        }
        // To another area: the way out of the docks towards it (Tenebrae, 40).
        let here = app.game.world.map();
        let to_tenebrae = app.way_towards(40).expect("a way from the docks to Tenebrae");
        let all = app.objectives.exits.clone().unwrap();
        assert!(all.iter().any(|&(a, p, _)| a == here && p == to_tenebrae), "one of the docks' teleporters");
        let now = Now { step: 2, area: Some(40), at: Some((1, 2, 3)), via: Some(to_tenebrae) };
        assert_eq!(now.mark_on(here, here), Some(to_tenebrae), "on the docks: the way there");
        assert_eq!(now.mark_on(40, here), Some((1, 2, 3)), "on Tenebrae's map: where it is");
        assert_eq!(now.mark_on(8, here), None);
        assert!(next_area(&all, here, here).is_none(), "already there");
        // (Which of the story's areas there's a known way to, from the docks: the rest go by
        // the scripts' own teleporters, and show no way.)
        let areas: Vec<u16> = [3u16, 40, 6, 8, 49, 31, 16, 37, 12, 43].to_vec();
        let reach: Vec<(u16, bool)> =
            areas.iter().map(|&m| (m, m == here || next_area(&all, here, m).is_some())).collect();
        eprintln!("ways from the docks: {reach:?}");
    }
}
