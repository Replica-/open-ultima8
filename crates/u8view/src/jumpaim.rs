//! Holding Space (ours): where a jump would land, shown on the ground while the key is down, by
//! the game's own rules for a standing jump (`Avatar::landing`): the pointer's spot if he can
//! reach it and stand there (green), a red cross where he can't, yellow at his feet straight up,
//! or in front of him onto what he'd climb. Let go: he turns to the pointer and jumps. Moving
//! (walking, running), Space leaps at once, as before.
use super::*;
use u8engine::avatar::Landing;

const GOOD: [u8; 4] = [80, 220, 96, 255];
const BAD: [u8; 4] = [232, 56, 44, 255];
const UP: [u8; 4] = [240, 208, 64, 255];

/// A landing mark: where (world units), its colour, and whether it's a "no".
pub(super) type Mark = ((i32, i32, i32), [u8; 4], bool);

impl App {
    /// Space pressed: standing still, the jump waits for it to be let go (where it would land
    /// shown meanwhile); on the move, at once (a running leap).
    pub(super) fn jump_pressed(&mut self) {
        let still = self.controlling()
            && self.game.avatar.as_ref().is_some_and(|a| !a.busy())
            && self.held.dir().is_none()
            && !self.right
            && !self.game.in_combat();
        if still {
            self.jump_held = true;
            self.dirty = true;
        } else {
            self.jump = true;
        }
    }

    /// Space let go: if it was held for a jump, he turns to the pointer and jumps there.
    pub(super) fn jump_released(&mut self) {
        if !std::mem::take(&mut self.jump_held) {
            return;
        }
        self.landing = None;
        if let Some((s, _)) = self.pointer() {
            let d = mouse::facing(s);
            let g = &mut self.game;
            if let Some(a) = g.avatar.as_mut() {
                a.turn(&g.data, &mut g.world, d); // (facing elsewhere, a jump only turns him)
            }
        }
        (self.jump, self.mouse_jump, self.dirty) = (true, true, true);
    }

    /// Each frame Space is held: where the jump would land now (the pointer, his strength).
    pub(super) fn update_landing(&mut self) {
        if !self.jump_held || !self.controlling() {
            self.jump_held &= self.controlling();
            if self.landing.take().is_some() {
                self.dirty = true;
            }
            return;
        }
        let aim = self.aim_point();
        let l = self.pointer().and_then(|(s, reach)| {
            let dir = mouse::facing(s);
            let how = (reach == mouse::Reach::Short) as u8;
            let a = self.game.avatar.as_ref()?;
            Some((a.landing(&self.game.data, &self.game.world, dir, how, aim), dir))
        });
        if l != self.landing {
            (self.landing, self.dirty) = (l, true);
        }
    }

    /// Where to mark the landing on the map (world units), its colour, and whether it's a "no".
    pub(super) fn landing_mark(&self) -> Option<Mark> {
        let (l, dir) = self.landing?;
        let a = self.game.world.get(AVATAR)?;
        Some(match l {
            Landing::On(at) => (at, GOOD, false),
            Landing::TooFar(at) | Landing::NoFooting(at) => (at, BAD, true),
            Landing::Up => ((a.x, a.y, a.z), UP, false),
            Landing::Climb => {
                let (dx, dy) = u8engine::geom::DIRS[dir];
                ((a.x + dx * 48, a.y + dy * 48, a.z + 24), GOOD, false)
            }
            Landing::Ahead => return None,
        })
    }
}

/// The landing mark at `at` (world units) on the world's canvas (its top-left `cam`, `s` canvas
/// pixels to a game pixel): a ring flat on the ground, with a cross through it for a "no".
pub(super) fn draw_landing(
    canvas: &mut Canvas,
    cam: (i32, i32),
    s: i32,
    (at, c, no): ((i32, i32, i32), [u8; 4], bool),
) {
    let (sx, sy) = u8render::project(at.0, at.1, at.2);
    let (cx, cy) = ((sx - cam.0) * s, (sy - cam.1) * s);
    let (rx, ry) = (12.0 * s as f32, 6.0 * s as f32);
    let dark = [20, 16, 12, 255];
    for (w, col) in [(2.0 * s as f32, dark), (1.0 * s as f32, c)] {
        // (A dark edge under the colour, so it shows on any ground.)
        let steps = 160;
        for i in 0..steps {
            let t = i as f32 / steps as f32 * std::f32::consts::TAU;
            for d in 0..w.max(1.0) as i32 {
                let k = 1.0 - d as f32 / (rx * 2.0);
                let (x, y) = (cx as f32 + rx * k * t.cos(), cy as f32 + ry * k * t.sin());
                canvas.put(x.round() as i32, y.round() as i32, col);
            }
        }
    }
    if no {
        let r = 5 * s;
        for i in -r..=r {
            for t in 0..s.max(1) {
                canvas.put(cx + i + t, cy + i / 2, c);
                canvas.put(cx + i + t, cy - i / 2, c);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use u8engine::avatar::Aim;

    /// A standing jump's landing by the game's rules, at the docks where a new game begins:
    /// ground near him, he lands on it; ground further than his strength reaches, no; the
    /// pointer close, straight up; nothing aimed at, forward. And the mark shows on the ground.
    #[test]
    #[ignore] // needs U8 data
    fn where_a_jump_would_land() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let mut g = u8engine::Game::open(std::path::Path::new(&dir), Some(0), None).unwrap();
        g.update(1.0 / 30.0, &Default::default()); // (his strength is his STR from the first update)
        let (w, gd) = (&g.world, &g.data);
        let a = g.avatar.as_ref().expect("the Avatar");
        let me = w.get(AVATAR).unwrap();
        // A way to face with nothing in front to climb.
        let way = (0..8).find(|&d| a.landing(gd, w, d, 0, None) != Landing::Climb).expect("open ground");
        assert_eq!(a.landing(gd, w, way, 1, None), Landing::Up, "the pointer close: straight up");
        assert_eq!(a.landing(gd, w, way, 0, None), Landing::Ahead, "nothing aimed at: forward");
        // Ground to land on: near (within his strength's reach), and far.
        let ground = |near: bool| {
            w.objects().find(|&id| {
                let Some(i) = w.index(id) else { return false };
                let e = w.entry(i);
                let far = (e.it.x - me.x).abs().max((e.it.y - me.y).abs()) >> 5;
                e.traits.land && if near { far <= a.strength && far >= 1 } else { far > a.strength + 2 }
            })
        };
        let aim = |id: u16| {
            let e = w.entry(w.index(id).unwrap());
            Aim { at: (e.it.x - 8, e.it.y - 8, e.z1), on: id }
        };
        let near = ground(true).expect("ground near");
        assert!(matches!(a.landing(gd, w, way, 0, Some(aim(near))), Landing::On(_)), "within reach: lands");
        let far = ground(false).expect("ground far");
        assert!(matches!(a.landing(gd, w, way, 0, Some(aim(far))), Landing::TooFar(_)), "too far: no");
        // The mark, on a canvas: its colour round the point.
        let mut px = vec![0u8; 200 * 200 * 4];
        let mut c = Canvas::new(&mut px, 200, 200);
        let at = aim(near).at;
        let (sx, sy) = u8render::project(at.0, at.1, at.2);
        draw_landing(&mut c, (sx - 100, sy - 100), 1, (at, GOOD, false));
        assert!(px.chunks(4).any(|p| p == GOOD), "a green ring");
    }
}
