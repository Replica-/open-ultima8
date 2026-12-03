//! The mouse, as the original uses it: where the pointer aims, clicks that look and use, both
//! buttons to jump, dragging things between windows and the map, and the target cursor.
use super::*;
use crate::slider::{Answer, Dest, Slider};
use u8engine::{DropKind, Place};

/// Where the carried thing would go, shown as its outline (the original moves a see-through
/// copy of it there as the mouse moves: WORLD.C preDragItem, dragItem): on the map, or in a
/// window (under the pointer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ghost {
    Map((i32, i32, i32)),
    Window,
}

impl App {
    /// Where the pointer aims from the Avatar, while the player controls it.
    pub(super) fn pointer(&self) -> Option<(usize, mouse::Reach)> {
        if !self.controlling() || self.menu_open() {
            return None;
        }
        // From the Avatar's feet, as the original measures it (ScummVM: 14 below the view's
        // centre, which is the camera's point 20 up); from mid-body the aim was off.
        let a = self.game.world.get(AVATAR)?;
        let (fx, fy) = u8render::project(a.x, a.y, a.z + mouse::FEET_UP);
        let ((mx, my), (_, (w, h))) = (self.mouse_world(), self.world_view());
        Some(mouse::aim(mx - fx, my - fy, (w as u32, h as u32)))
    }

    /// The point on the thing under the pointer (where a jump would leap to).
    pub(super) fn aim_point(&mut self) -> Option<u8engine::avatar::Aim> {
        let ((wx, wy), opts) = (self.mouse_world(), self.view.opts);
        let on = self.painter.pick(&self.game.data, &mut self.game.world, wx, wy, opts)?;
        Some(u8engine::avatar::Aim { at: self.game.world.point_on(on, wx, wy)?, on })
    }

    /// Movement: (facing, run, careful) from the pad's sticks or D-pad, else from the pointer's
    /// arrow while the right button (or the pad's RT) walks.
    pub(super) fn steering(&mut self) -> Option<pad::Walk> {
        let now = Instant::now();
        let tap = self.step_until.is_some_and(|t| now < t);
        if !tap {
            self.step_until = None;
        }
        // (In combat a right press waits out a double click's time first: it may be a kick.)
        let waiting = self.right_wait.is_some_and(|t| now < t);
        let aim = self.pointer().map(|(s, r)| (mouse::facing(s), r == mouse::Reach::Long, r == mouse::Reach::Short));
        pad::steer(self.pad.walk(), aim, !waiting && (self.right || tap) || self.touch.walking())
    }

    /// A click uses the item under the mouse at once (doors, talking…; ours: the original looked
    /// on a click and used on a double click; looking is now the pointer resting on it, see
    /// `hover`). Speech over things is put away first. A click on nothing moves speech on.
    /// With the Avatar held still by a script, things in the world aren't used (WORLD.C): a
    /// click only moves speech on (Beren's sentence can't be talked out of).
    pub(super) fn click(&mut self) {
        let ((gx, gy), (wx, wy), opts) = (self.mouse_game(), self.mouse_world(), self.view.opts);
        let stasis = self.game.in_stasis();
        let (Some(ui), Some(scripts)) = (&mut self.ui, &mut self.game.scripts) else { return };
        if ui.click(gx, gy, &mut scripts.vm) {
            self.dirty = true;
            return;
        }
        let in_window = self.art.as_ref().and_then(|a| self.windows.hit(&self.game.data, a, &self.game.world, gx, gy));
        let picked = match in_window {
            Some(gumps::Hit::Item(id)) => Some(id),
            Some(gumps::Hit::Window(_) | gumps::Hit::Gauge | gumps::Hit::TakeAll(_)) => return,
            None if stasis => None,
            None => self.painter.pick(&self.game.data, &mut self.game.world, wx, wy, opts),
        };
        let Some(id) = picked else {
            let skipped = ui.skip_barks(&mut scripts.vm);
            self.dirty |= skipped;
            #[cfg(feature = "audio")]
            if let (true, Some(a)) = (skipped, &mut self.audio) {
                a.stop_speech();
            }
            return;
        };
        if ui.skip_barks(&mut scripts.vm) {
            #[cfg(feature = "audio")]
            if let Some(a) = &mut self.audio {
                a.stop_speech();
            }
        }
        if self.windows.items().contains(&AVATAR) && self.wearable(id) {
            // With the paperdoll open, a click puts it on (ours: as dropping it on the paperdoll).
            if let Err(why) = self.game.equip(id) {
                self.notice(why);
            }
        } else {
            self.use_thing(id);
        }
        self.hover = Some((id, Instant::now(), true)); // (no description over what was just used)
        self.dirty = true;
    }

    /// The pointer resting on a thing (a moment, `HOVER`) shows what it is: its look, as a
    /// click did in the original (ours). Once per thing till the pointer leaves it; not the
    /// Avatar, not in a scene, a conversation, a menu or while carrying something.
    pub(super) fn hover(&mut self, now: Instant) {
        let quiet = self.menu_open()
            || self.ui_blocking()
            || self.game.in_stasis()
            || self.item_drag.is_some()
            || self.press.is_some()
            || self.targeting.is_some()
            || !self.focused;
        let under = if quiet { None } else { self.thing_under_mouse().filter(|&id| id != AVATAR) };
        match (under, self.hover) {
            (None, _) => self.hover = None,
            (Some(id), Some((h, _, _))) if h != id => self.hover = Some((id, now, false)),
            (Some(id), None) => self.hover = Some((id, now, false)),
            (Some(id), Some((_, since, false))) if now - since >= HOVER => {
                self.hover = Some((id, since, true));
                if self.game.world.get(id).is_some() {
                    self.game.look(id);
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    /// Is `id` something to wear or wield not worn yet (a weapon, armour, a ring…; not a bag,
    /// which opens, nor someone)?
    fn wearable(&self, id: ObjId) -> bool {
        let (gd, w) = (&self.game.data, &self.game.world);
        let Some(it) = w.get(id) else { return false };
        it.npc == 0
            && it.flags & u8engine::world::item_flag::EQUIPPED == 0
            && !u8engine::equip::holds(gd, w, id)
            && u8engine::equip::Slot::of(gd, it.shape).is_some()
    }

    /// Is `id` out in the world while a script holds the Avatar still (no using or taking it;
    /// what's in an open window still can be)?
    fn held_still(&self, id: ObjId) -> bool {
        self.game.in_stasis() && self.game.world.container(id).is_none()
    }

    /// Use `id` (a double click, the pad's X): open, talk, search a body; out of reach, the red
    /// cross for a moment.
    pub(super) fn use_thing(&mut self, id: ObjId) {
        if self.held_still(id) {
            return;
        }
        if self.game.can_use(id) {
            self.game.use_item(id);
        } else {
            self.cross_until = Some(Instant::now() + CROSS_FLASH);
        }
        self.dirty = true;
    }

    pub(super) fn left_button(&mut self, down: bool) {
        self.left = down;
        if !down {
            (self.win_drag, self.guard) = (None, false);
            self.dirty |= std::mem::take(&mut self.stats_pressed);
        }
        if down && self.targeting.is_some() {
            let id = self.thing_under_mouse();
            self.end_targeting(id.unwrap_or(0));
            self.left_jumped = true; // (the release isn't a click)
            return;
        }
        if down && self.window_press() {
            return;
        }
        // The backpack or the Avatar beside the small map (under any window: that came first).
        if down && self.map_button_press() {
            self.left_jumped = true; // (the release isn't a click)
            return;
        }
        if down {
            if self.right && self.controlling() {
                self.both_buttons();
            } else if self.controlling() && self.game.in_combat() && !self.over_window() {
                // In combat stance (WORLD.C): a press blocks while held, a double click swings.
                // Ours: a press on someone alive swings at them at once (one click, as anywhere
                // else), turning to them first.
                let now = Instant::now();
                let double = self.last_left.is_some_and(|t| now - t < DOUBLE_CLICK);
                let foe = self.someone_under_mouse();
                let swing = double || foe.is_some();
                (self.attack, self.attack_at, self.guard) = (swing, foe, !swing);
                self.last_left = (!swing).then_some(now);
                self.left_jumped = true; // (and isn't a click)
            } else {
                self.press = Some(self.mouse);
                self.press_item = self.item_under_mouse().filter(|&id| !self.held_still(id));
                self.dragging = false;
            }
            return;
        }
        if let Some(id) = self.item_drag.take() {
            self.drop_item(id);
            self.update_drag();
        } else if !std::mem::take(&mut self.left_jumped) && self.press.is_some() && !self.dragging {
            self.click();
        }
        self.left_jumped = false;
        (self.press, self.press_item, self.dragging) = (None, None, false);
    }

    /// What's under the pointer: in a window, else on the map.
    pub(super) fn thing_under_mouse(&mut self) -> Option<ObjId> {
        let ((gx, gy), (wx, wy), opts) = (self.mouse_game(), self.mouse_world(), self.view.opts);
        let art = self.art.as_ref()?;
        match self.windows.hit(&self.game.data, art, &self.game.world, gx, gy) {
            Some(gumps::Hit::Item(id)) => Some(id),
            Some(gumps::Hit::Window(_) | gumps::Hit::Gauge | gumps::Hit::TakeAll(_)) => None,
            None => self.painter.pick(&self.game.data, &mut self.game.world, wx, wy, opts),
        }
    }

    /// Someone alive under the pointer on the map (not the Avatar, not in a window): who a click
    /// in combat swings at.
    pub(super) fn someone_under_mouse(&mut self) -> Option<ObjId> {
        if self.over_window() {
            return None;
        }
        let ((wx, wy), opts) = (self.mouse_world(), self.view.opts);
        let id = self.painter.pick(&self.game.data, &mut self.game.world, wx, wy, opts)?;
        (id != AVATAR && self.game.stats.get(id).is_some_and(|s| !s.dead)).then_some(id)
    }

    /// The player picked `id` with the targeting cursor (0: declined).
    pub(super) fn end_targeting(&mut self, id: ObjId) {
        if let (Some(pid), Some(s)) = (self.targeting.take(), &mut self.game.scripts) {
            s.vm.finish(pid, id as u32);
        }
        self.dirty = true;
    }

    /// Is the pointer over an open window (so a click there is about the window, not the map)?
    pub(super) fn over_window(&self) -> bool {
        let (gx, gy) = self.mouse_game();
        self.art.as_ref().is_some_and(|art| self.windows.hit(&self.game.data, art, &self.game.world, gx, gy).is_some())
    }

    /// The item a left press would pick up: one in an open window, or on the map while the
    /// player controls the Avatar.
    pub(super) fn item_under_mouse(&mut self) -> Option<ObjId> {
        let (gx, gy) = self.mouse_game();
        let art = self.art.as_ref()?;
        if let Some(gumps::Hit::Item(id)) = self.windows.hit(&self.game.data, art, &self.game.world, gx, gy) {
            return Some(id);
        }
        if !self.controlling() {
            return None;
        }
        let ((wx, wy), opts) = (self.mouse_world(), self.view.opts);
        let id = self.painter.pick(&self.game.data, &mut self.game.world, wx, wy, opts)?;
        let e = self.game.world.entry(self.game.world.index(id)?);
        (!e.traits.actor).then_some(id)
    }

    /// Put down the item carried by the mouse: into the window (or the bag in a window) under it,
    /// else on whatever's under it on the map.
    pub(super) fn drop_item(&mut self, id: ObjId) {
        self.dirty = true;
        let dest = match self.pile_under_mouse(id) {
            // Onto a pile it goes with (coins on coins): one pile.
            Some(pile) => Dest::Pile(pile),
            None => {
                let (gx, gy) = self.mouse_game();
                let Some(art) = &self.art else { return };
                let (gd, world) = (&self.game.data, &self.game.world);
                let wearable = world.get(id).is_some_and(|it| u8engine::equip::Slot::of(gd, it.shape).is_some());
                match self.windows.drop_target(gd, art, world, gx, gy, id) {
                    Some(gumps::Drop::Into(container, at)) => Dest::To(u8engine::Place::Into { container, at }),
                    Some(gumps::Drop::Wear) if wearable => {
                        if let Err(why) = self.game.equip(id) {
                            self.notice(why);
                        }
                        return;
                    }
                    Some(gumps::Drop::Wear) => Dest::Stow,
                    Some(gumps::Drop::Nowhere) => return self.notice("It won't go there."),
                    None => match self.map_drop(id, self.mouse_world()) {
                        Some(to) => Dest::To(to),
                        None => return self.notice("It won't go there."),
                    },
                }
            }
        };
        // Part of a pile? The original asks how many, once who saw has been told.
        match self.game.world.get(id).filter(|_| self.game.is_pile(id)) {
            Some(it) => {
                self.game.let_go(id);
                self.slider = Some(Slider::new(id, it.quality, dest));
            }
            None => self.put(id, None, dest),
        }
    }

    /// While dragging: where it would go, and the pointer (WORLD.C dragItem): its outline where
    /// it'd be put, the target pointer where it'd be thrown, the red cross where it won't go.
    pub(super) fn update_drag(&mut self) {
        let (ghost, cursor) = match self.item_drag {
            Some(id) => self.drag_preview(id),
            None => (None, None),
        };
        if (ghost, cursor) != (self.drag_ghost, self.drag_cursor) {
            (self.drag_ghost, self.drag_cursor, self.dirty) = (ghost, cursor, true);
        }
    }

    fn drag_preview(&mut self, id: ObjId) -> (Option<Ghost>, Option<usize>) {
        if self.pile_under_mouse(id).is_some() {
            return (None, None); // (onto a pile it goes with)
        }
        let (gx, gy) = self.mouse_game();
        let Some(art) = &self.art else { return (None, None) };
        let target = self.windows.drop_target(&self.game.data, art, &self.game.world, gx, gy, id);
        let to = match target {
            Some(gumps::Drop::Into(container, at)) => Some(Place::Into { container, at }),
            Some(gumps::Drop::Wear) => return (None, None),
            Some(gumps::Drop::Nowhere) => None,
            None => self.map_drop(id, self.mouse_world()),
        };
        match to.map(|to| (self.game.drop_kind(id, to), to)) {
            None | Some((DropKind::Refused, _)) => (None, Some(mouse::CROSS)),
            Some((DropKind::Throw, _)) => (None, Some(mouse::TARGET)),
            Some((DropKind::Put, Place::Map(p))) => (Some(Ghost::Map(p)), None),
            Some((DropKind::Put, Place::Into { .. })) if target.is_some() => (Some(Ghost::Window), None),
            Some((DropKind::Put, Place::Into { .. })) => (None, None), // (into a bag on the map)
        }
    }

    /// Move `id` (or `n` of the pile) to `dest`, saying why not if it can't.
    pub(super) fn put(&mut self, id: ObjId, n: Option<u16>, dest: Dest) {
        let g = &mut self.game;
        let result = match (dest, n) {
            (Dest::Pile(p), None) => g.merge(id, p),
            (Dest::Pile(p), Some(n)) => g.split_onto(id, n, p),
            (Dest::To(to), None) => g.move_item(id, to),
            (Dest::To(to), Some(n)) => g.split_to(id, n, to),
            (Dest::Stow, None) => g.stow(id),
            (Dest::Stow, Some(n)) => match g.backpack() {
                Some(pack) => g.split_to(id, n, u8engine::Place::Into { container: pack, at: gumps::STOW_AT }),
                None => Err("You have no backpack."),
            },
            (Dest::Script(_), _) => Ok(()),
        };
        if let Err(why) = result {
            self.notice(why);
        }
        self.dirty = true;
    }

    /// The player answered the slider.
    pub(super) fn answer_slider(&mut self, a: Answer) {
        let Some(s) = self.slider.take() else { return };
        match (s.dest, a) {
            // (A script gets what's shown either way.)
            (Dest::Script(pid), _) => _ = self.game.vm().map(|vm| vm.finish(pid, s.amount() as i16 as u32)),
            (_, Answer::Take(n)) => self.put(s.item, Some(n), s.dest),
            _ => {}
        }
        self.dirty = true;
    }

    /// The pile `id` would be dropped on (in a window, or on the map), if it merges with it.
    fn pile_under_mouse(&mut self, id: ObjId) -> Option<ObjId> {
        let ((gx, gy), (wx, wy), opts) = (self.mouse_game(), self.mouse_world(), self.view.opts);
        let art = self.art.as_ref()?;
        let under = match self.windows.hit(&self.game.data, art, &self.game.world, gx, gy) {
            Some(gumps::Hit::Item(t)) => Some(t),
            Some(gumps::Hit::Window(_) | gumps::Hit::Gauge | gumps::Hit::TakeAll(_)) => None,
            None => {
                let all = self.painter.pick_all(&self.game.data, &mut self.game.world, wx, wy, true, opts);
                all.into_iter().find(|&o| o != id)
            }
        };
        // (A pile out of reach: what's dropped there is thrown instead.)
        under.filter(|&t| self.game.can_merge(id, t) && self.game.within_reach(t))
    }

    /// Where an item dropped on the map at screen point (sx, sy) goes: into the bag or chest
    /// drawn there, else onto the topmost surface drawn there, centred under the pointer.
    pub(super) fn map_drop(&mut self, id: ObjId, (sx, sy): (i32, i32)) -> Option<u8engine::Place> {
        let opts = self.view.opts;
        let under = self.painter.pick_all(&self.game.data, &mut self.game.world, sx, sy, true, opts);
        let w = &self.game.world;
        // It lands on what's drawn under the pointer, if that's a floor, a table or the like
        // ("land"): not a wall, door or person, nor anything hidden behind one.
        let top = under.into_iter().find(|&o| o != id)?;
        if w.index(top).is_some_and(|i| !w.entry(i).traits.actor) && u8engine::equip::holds(&self.game.data, w, top) {
            return Some(u8engine::Place::Into { container: top, at: gumps::STOW_AT });
        }
        let below = Some(top).filter(|&o| w.index(o).is_some_and(|i| w.entry(i).traits.land))?;
        let z = w.entry(w.index(below)?).z1;
        // Screen to world at height z (sx = x/4 - y/4, sy = x/8 + y/8 - z; to within a unit or two).
        let (sum, diff) = (8 * (sy + z), 4 * sx);
        let it = w.get(id)?;
        let flipped = it.flags & u8engine::world::item_flag::FLIPPED != 0;
        let (dx, dy, _) = self.game.data.typeflags.get(it.shape).footpad(flipped);
        Some(u8engine::Place::Map(((sum + diff) / 2 + dx / 2, (sum - diff) / 2 + dy / 2, z)))
    }

    /// A left press on a window's frame: bring it forward and drag it, or (double-click) use what
    /// it belongs to (which closes it).
    /// The paperdoll's stats button shows the health and mana gauge; the gauge drags, and a
    /// double click on it opens the paperdoll in its place.
    pub(super) fn window_press(&mut self) -> bool {
        let (gx, gy) = self.mouse_game();
        let Some(art) = &self.art else { return false };
        let item = match self.windows.hit(&self.game.data, art, &self.game.world, gx, gy) {
            Some(gumps::Hit::Window(i)) if self.windows.on_stats_button(i, gx, gy) => {
                self.windows.show_gauge(art, self.view_size());
                (self.stats_pressed, self.dirty) = (true, true);
                return true;
            }
            Some(gumps::Hit::Window(i)) => {
                let i = self.windows.raise(i);
                self.windows.item_of(i).unwrap_or(0)
            }
            Some(gumps::Hit::Gauge) => gumps::GAUGE_ID,
            Some(gumps::Hit::TakeAll(bag)) => {
                self.take_all(bag);
                return true;
            }
            _ => return false,
        };
        let now = Instant::now();
        if self.last_win_click.is_some_and(|(w, t)| w == item && now - t < DOUBLE_CLICK) {
            if item == gumps::GAUGE_ID {
                self.windows.gauge = None;
                if !self.windows.items().contains(&AVATAR) {
                    self.game.trigger(AVATAR, event::USE); // the Avatar's script opens its paperdoll
                }
            } else {
                // Its owner is used (ScummVM's ContainerGump: a double click on the window uses
                // the container), so its script closes it as it opened it: a chest's lid shuts.
                self.game.use_item(item);
            }
            self.last_win_click = None;
        } else {
            self.last_win_click = Some((item, now));
            self.win_drag = Some((item, self.mouse));
        }
        self.dirty = true;
        true
    }

    /// "Take all" on a bag's grid: everything in it into the Avatar's backpack, till something
    /// won't go (too heavy, no room: said once).
    pub(super) fn take_all(&mut self, bag: ObjId) {
        let gd = &self.game.data;
        let marker = |w: &u8engine::world::World, id| {
            w.get(id).is_some_and(|it| gd.typeflags.get(it.shape).has(u8data::typeflag::flag::EDITOR))
        };
        let things: Vec<ObjId> =
            self.game.world.contents(bag).into_iter().filter(|&id| !marker(&self.game.world, id)).collect();
        if things.is_empty() {
            return self.notice("There's nothing in it.");
        }
        for id in things {
            if let Err(why) = self.game.can_pick_up(id).and_then(|()| self.game.stow(id)) {
                self.notice(why);
                break;
            }
        }
        self.dirty = true;
    }

    /// A right press on a thing in a bag that isn't the backpack (its window or its grid): take
    /// it, into the backpack. True if it was one (the press is used up).
    fn take_from_window(&mut self) -> bool {
        let (gx, gy) = self.mouse_game();
        let Some(art) = &self.art else { return false };
        let Some(gumps::Hit::Item(id)) = self.windows.hit(&self.game.data, art, &self.game.world, gx, gy) else {
            return false;
        };
        // (Not what's in the backpack or worn already, nor someone; from a bag he carries, out
        // into the backpack.)
        let (w, pack) = (&self.game.world, self.game.backpack());
        let parent = w.container(id);
        if parent == Some(AVATAR) || parent == pack || w.get(id).is_some_and(|it| it.npc != 0) {
            return false;
        }
        if let Err(why) = self.game.can_pick_up(id).and_then(|()| self.game.stow(id)) {
            self.notice(why);
        }
        self.dirty = true;
        true
    }

    /// Close an item's window (the game is told, so its scripts see it closed).
    pub(super) fn close_window(&mut self, item: ObjId) {
        self.windows.close(item);
        self.game.window_closed(item);
    }

    pub(super) fn close_windows(&mut self) -> bool {
        let items = self.windows.close_all();
        for &item in &items {
            self.game.window_closed(item);
        }
        !items.is_empty()
    }

    /// I: the Avatar's backpack (its own script opens the window).
    pub(super) fn open_backpack(&mut self) {
        match self.game.backpack() {
            Some(id) => {
                self.game.trigger(id, event::USE);
            }
            None => self.notice("No backpack."),
        }
    }

    pub(super) fn right_button(&mut self, down: bool) {
        self.right = down;
        if down && self.targeting.is_some() {
            self.end_targeting(0); // never mind
            return;
        }
        // On a thing in an open bag or chest: taken (ours).
        if down && !self.left && !self.ui_blocking() && self.take_from_window() {
            return;
        }
        if down && self.controlling() && !self.ui_blocking() {
            let now = Instant::now();
            // (By its feet, or anywhere on its figure: the arrow's measured from the feet.)
            let (mx, my) = self.mouse_world();
            let on_figure = self
                .painter
                .rect(&self.game.world, AVATAR)
                .is_some_and(|r| (r[0]..r[0] + r[2]).contains(&mx) && (r[1]..r[1] + r[3]).contains(&my));
            let on_avatar = on_figure || self.pointer().is_some_and(|p| p.1 == mouse::Reach::Short);
            if self.left {
                self.both_buttons();
            } else if self.last_right.is_some_and(|t| now - t < DOUBLE_CLICK) {
                // Double right click: on the Avatar, weapon out or away; elsewhere in combat, a kick.
                if on_avatar {
                    self.combat = true;
                } else {
                    self.kick = true;
                }
                (self.last_right, self.step_until, self.right_wait) = (None, None, None);
            } else {
                let combat = self.game.in_combat();
                self.right_wait = combat.then_some(now + DOUBLE_CLICK);
                // (In combat the press turns him to the pointer at once, WORLD.C: a kick follows.)
                let aim = self.pointer().filter(|p| combat && p.1 != mouse::Reach::Short).map(|p| mouse::facing(p.0));
                if let (Some(d), Some(a)) = (aim, self.game.avatar.as_mut()) {
                    if !a.busy() && !a.blocking() {
                        a.dir = d;
                    }
                }
                self.step_until = Some(now + TAP_STEP + if combat { DOUBLE_CLICK } else { Duration::ZERO });
                self.last_right = (on_avatar || combat).then_some(now);
            }
        }
    }

    /// The pointer moved to `p` (window pixels), by the mouse or the pad's stick: a window being
    /// dragged follows, a press becomes a drag, highlights follow.
    pub(super) fn moved_to(&mut self, p: (f64, f64)) {
        if self.maps.big.is_some() {
            return self.map_moved(p);
        }
        if let Some((item, from)) = self.win_drag {
            let s = self.view.scale as f64;
            let (dx, dy) = (((p.0 - from.0) / s) as i32, ((p.1 - from.1) / s) as i32);
            if (dx, dy) != (0, 0) {
                self.windows.move_by(item, dx, dy);
                self.win_drag = Some((item, (from.0 + dx as f64 * s, from.1 + dy as f64 * s)));
                self.dirty = true;
            }
            self.mouse = p;
            return;
        }
        if let Some(d) = self.press {
            // A drag is never a click; dragging an item picks it up.
            self.dragging |= (p.0 - d.0).abs() + (p.1 - d.1).abs() > 6.0;
            if self.dragging && self.item_drag.is_none() {
                // Pick it up only if the Avatar can (else say why, once).
                if let Some(id) = self.press_item.take() {
                    match self.game.can_pick_up(id) {
                        Ok(()) => self.item_drag = Some(id),
                        Err(why) => self.notice(why),
                    }
                }
            }
        }
        if self.item_drag.is_some() {
            self.update_drag();
        }
        // Middle drag pans; with a free camera, so does left drag.
        let left_pan = self.press.filter(|_| self.dragging && !self.controlling() && self.item_drag.is_none());
        if let Some(d) = self.pan.or(left_pan) {
            self.view.follow = false; // panning detaches the camera
            self.view.cam.0 -= ((p.0 - d.0) / self.view.zoom as f64) as f32;
            self.view.cam.1 -= ((p.1 - d.1) / self.view.zoom as f64) as f32;
            if self.pan.is_some() {
                self.pan = Some(p);
            } else {
                self.press = Some(p);
            }
            self.dirty = true;
        }
        self.mouse = p;
        let (gx, gy) = self.mouse_game();
        if let Some(s) = &mut self.slider {
            self.dirty |= s.drag(gx);
        }
        if let Some(ui) = &mut self.ui {
            self.dirty |= ui.hover(gx, gy);
        }
        if let Some(m) = self.menu.as_mut().filter(|m| m.is_open()) {
            self.dirty |= m.hover(gx, gy);
        }
        if let Some(p) = &mut self.panel {
            self.dirty |= p.hover(gx, gy);
        }
    }

    /// A mouse button (or a finger, or the pad, as one), wherever it goes: the slider, a film, the
    /// book, or the game.
    pub(super) fn mouse_button(&mut self, button: MouseButton, down: bool, el: &ActiveEventLoop) {
        if self.slider.is_some() {
            let left = matches!((button, self.swapped), (MouseButton::Left, false) | (MouseButton::Right, true));
            let at = self.mouse_game();
            let (Some(s), Some(art)) = (&mut self.slider, &self.art) else { return };
            let answer = match (left, down) {
                (true, true) => s.press(art, at),
                (false, true) => Some(crate::slider::Answer::Cancel),
                _ => {
                    s.release();
                    None
                }
            };
            if let Some(a) = answer {
                self.answer_slider(a);
            }
            if !down {
                (self.left, self.right) = (false, false);
            }
            self.dirty = true;
            return;
        }
        if self.film.is_some() {
            if down {
                self.end_film(); // skipped
            }
            return;
        }
        if self.panel.is_some() {
            // The settings: a click works them, the other button puts them away.
            if !down {
                (self.left, self.right) = (false, false);
                return;
            }
            let left = matches!((button, self.swapped), (MouseButton::Left, false) | (MouseButton::Right, true));
            let (gx, gy) = self.mouse_game();
            let out = match (left, &mut self.panel) {
                (true, Some(p)) => p.click(gx, gy),
                _ => Some(crate::panel::Out::Close),
            };
            return self.panel_out(out);
        }
        if self.maps.big.is_some() {
            let left = matches!((button, self.swapped), (MouseButton::Left, false) | (MouseButton::Right, true));
            return self.map_button(left, button == MouseButton::Middle, down);
        }
        if self.menu_open() {
            if !down {
                (self.left, self.right) = (false, false); // pressed before the menu opened
            }
            let (gx, gy) = self.mouse_game();
            let Some(m) = self.menu.as_mut() else { return };
            let action = match (button, self.swapped, down) {
                (MouseButton::Left, false, true) | (MouseButton::Right, true, true) => m.click(gx, gy),
                (MouseButton::Right, false, true) | (MouseButton::Left, true, true) => {
                    m.back();
                    None
                }
                _ => None,
            };
            if let Some(a) = action {
                self.menu_action(a, el);
            }
            self.dirty = true;
            return;
        }
        match (button, self.swapped) {
            (MouseButton::Left, false) | (MouseButton::Right, true) => self.left_button(down),
            (MouseButton::Right, false) | (MouseButton::Left, true) => self.right_button(down),
            (MouseButton::Middle, _) => self.pan = down.then_some(self.mouse),
            _ => {}
        }
    }

    /// Let go of the left button without a click or a drop (a touch taken back, a finger that
    /// walks or pinches instead).
    pub(super) fn cancel_press(&mut self) {
        (self.press, self.press_item, self.item_drag, self.win_drag) = (None, None, None, None);
        (self.left, self.left_jumped, self.dragging, self.guard) = (false, false, false, false);
        self.update_drag();
    }

    /// Both buttons: jump towards the pointer (and a left press held isn't a click).
    pub(super) fn both_buttons(&mut self) {
        self.jump = true;
        self.mouse_jump = true;
        self.left_jumped = self.left;
        self.press = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chest by the Avatar, open, with a few light things in it (new game, save 0).
    /// In combat, a click on a torax right beside the Avatar (him facing away) swings at it:
    /// he turns to it first (near as it is), swings, and the swing reaches it.
    #[test]
    #[ignore] // needs U8 data
    fn a_click_on_a_foe_in_combat_swings_at_it() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let root = std::path::PathBuf::from(&dir);
        let game = u8engine::Game::open(&root, Some(0), None).unwrap();
        let mut app = App::new(game, &root);
        (app.menu, app.film) = (None, None);
        app.game.set_avatar_name("Avatar");
        let a = app.game.world.get(AVATAR).unwrap();
        // A torax (shape 120) standing (egg activity 2) a step from him, where there's room.
        let near = [(96, 0), (-96, 0), (0, 96), (0, -96), (96, 96), (-96, -96), (128, 0), (0, 128)];
        let torax = near
            .iter()
            .find_map(|&(dx, dy)| {
                let (x, y, z) = (a.x + dx, a.y + dy, a.z);
                app.game.hatch_monster(u8data::map::Item { quality: 120, mapnum: 2, x, y, z, ..Default::default() })
            })
            .expect("room for a torax");
        let step = || std::thread::sleep(std::time::Duration::from_millis(20));
        app.command(crate::Command::Combat);
        for _ in 0..60 {
            app.update();
            step();
        }
        assert!(app.game.in_combat(), "in combat stance");
        let towards = app.game.dir_to(AVATAR, torax);
        let away = (towards + 4) % 8;
        app.game.avatar.as_mut().unwrap().dir = away;
        // (As a click on it: a swing at it.)
        (app.attack, app.attack_at) = (true, Some(torax));
        app.update();
        assert_eq!(app.game.avatar.as_ref().unwrap().dir, towards, "turned to it");
        let mut swung = false;
        for _ in 0..40 {
            step();
            app.update();
            swung |= app.game.world.last_anim(AVATAR) == u8data::anim::action::ATTACK;
        }
        assert!(swung, "swung");
        assert!((1..=3).any(|r| app.game.swing_target(AVATAR, towards, r) == Some(torax)), "the swing reaches it");
        // (How often a swing gets through its armour, for the record.)
        let hp = |app: &App| app.game.stats.get(torax).map_or(0, |s| s.hp);
        let (start, mut hits) = (hp(&app), 0);
        for _ in 0..20 {
            let before = hp(&app);
            (app.attack, app.attack_at) = (true, Some(torax));
            for _ in 0..40 {
                step();
                app.update();
            }
            hits += (hp(&app) < before) as u32;
        }
        eprintln!("torax: {start} hit points, {hits} of 20 swings hurt it, {} left", hp(&app));
        assert!(hits > 0, "clicks on it hurt it");
    }

    fn chest_by_the_avatar(dir: &str) -> (App, ObjId, Vec<ObjId>) {
        let root = std::path::PathBuf::from(dir);
        let game = u8engine::Game::open(&root, Some(0), None).unwrap();
        let mut app = App::new(game, &root);
        app.art = art::GumpArt::load(&root, &app.game.data.palette);
        let (gd, w) = (&app.game.data, &mut app.game.world);
        let tf = |s: u32| gd.typeflags.get(s);
        let container = u8data::typeflag::family::CONTAINER;
        let a = w.get(AVATAR).unwrap();
        let chest = (1..2048)
            .find(|&s| tf(s).family == container && !tf(s).has(u8data::typeflag::flag::FIXED) && tf(s).weight > 0)
            .unwrap();
        let chest =
            w.add(gd, u8data::map::Item { shape: chest, x: a.x + 64, y: a.y, z: a.z, ..Default::default() }, true);
        let light = |s: u32| {
            let t = tf(s);
            t.family == 0 && (1..=2).contains(&t.weight) && !t.has(u8data::typeflag::flag::FIXED) && t.volume > 0
        };
        let things: Vec<ObjId> = (100..2048u32)
            .filter(|&s| light(s) && gd.shapes.frame(s, 0).is_some())
            .step_by(11)
            .take(3)
            .map(|shape| {
                let t = w.add(gd, u8data::map::Item { shape, ..Default::default() }, false);
                w.move_inside(gd, t, chest, (10, 10));
                t
            })
            .collect();
        assert_eq!(things.len(), 3);
        (app, chest, things)
    }

    /// The pointer resting on a thing a moment shows what it is (its look, once, till the pointer
    /// leaves it); a click uses it at once (and shows no look after).
    #[test]
    #[ignore]
    fn resting_on_a_thing_looks_and_a_click_uses() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let (mut app, chest, _) = chest_by_the_avatar(&dir);
        (app.menu, app.film, app.focused) = (None, None, true);
        app.game.set_avatar_name("Avatar");
        app.windows.grid = true;
        app.windows.view = (640, 400);
        let art = app.art.as_ref().unwrap();
        app.windows.open(art, chest, 2, None, (640, 400));
        let g = app.windows.grids(&app.game.data, art, &app.game.world).pop().unwrap();
        let (id, c) = g.cells[0];
        let s = app.view.scale as f64;
        app.mouse = ((c[0] + c[2] / 2) as f64 * s, (c[1] + c[3] / 2) as f64 * s);
        let t = Instant::now();
        app.hover(t);
        assert_eq!(app.hover, Some((id, t, false)), "resting on it");
        app.hover(t + HOVER / 2);
        assert_eq!(app.hover, Some((id, t, false)), "not yet");
        app.hover(t + HOVER);
        assert_eq!(app.hover, Some((id, t, true)), "its look shown");
        app.hover = None;
        app.click();
        assert!(matches!(app.hover, Some((i, _, true)) if i == id), "used at once, no look after");
        // Off it: forgotten.
        app.mouse = (0.0, 0.0);
        app.windows.close(chest);
        app.hover(t + HOVER * 3);
        assert!(app.hover.is_none_or(|h| h.0 != id));
    }

    /// With the paperdoll open, a click on a weapon puts it in the Avatar's hand (what he held
    /// goes to the backpack); with it shut, the click uses it as ever.
    #[test]
    #[ignore]
    fn a_click_with_the_paperdoll_open_equips() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let (mut app, chest, _) = chest_by_the_avatar(&dir);
        (app.menu, app.film) = (None, None);
        app.game.set_avatar_name("Avatar");
        let gd = &app.game.data;
        let weapon = (1..2048)
            .find(|&s| {
                u8engine::equip::Slot::of(gd, s) == Some(u8engine::equip::Slot::Weapon)
                    && gd.typeflags.get(s).weight > 0
                    && gd.shapes.frame(s, 0).is_some()
            })
            .unwrap();
        let sword = app.game.world.add(gd, u8data::map::Item { shape: weapon, ..Default::default() }, false);
        app.game.world.move_inside(&app.game.data, sword, chest, (5, 5));
        app.windows.grid = true;
        app.windows.view = (640, 400);
        let art = app.art.as_ref().unwrap();
        app.windows.open(art, chest, 2, None, (640, 400));
        let cell = |app: &App| {
            let art = app.art.as_ref().unwrap();
            let g =
                app.windows.grids(&app.game.data, art, &app.game.world).into_iter().find(|g| g.bag == chest).unwrap();
            let c = g.cells.iter().find(|c| c.0 == sword).unwrap().1;
            let s = app.view.scale as f64;
            ((c[0] + c[2] / 2) as f64 * s, (c[1] + c[3] / 2) as f64 * s)
        };
        // The paperdoll shut: a click uses (it stays in the chest).
        app.mouse = cell(&app);
        app.click();
        assert_eq!(app.game.world.container(sword), Some(chest));
        // Open: a click wields it.
        let art = app.art.as_ref().unwrap();
        app.windows.open(art, AVATAR, gumps::PAPERDOLL, None, (640, 400));
        app.windows.open(art, chest, 2, None, (640, 400)); // (on top)
        app.mouse = cell(&app);
        app.click();
        let it = app.game.world.get(sword).unwrap();
        assert_eq!(app.game.world.container(sword), Some(AVATAR), "in his hand");
        assert!(it.flags & u8engine::world::item_flag::EQUIPPED != 0);
    }

    /// A chest the Avatar carries (in his backpack) has "Take all" too: what's in it comes out
    /// into the backpack; and a right click takes one thing out of it. The backpack itself has
    /// none.
    #[test]
    #[ignore]
    fn a_carried_chest_empties_into_the_backpack() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let (mut app, chest, things) = chest_by_the_avatar(&dir);
        let pack = app.game.backpack().expect("a backpack");
        // (A small bag, so the backpack has room for what comes out of it.)
        let gd = &app.game.data;
        let bag = (1..2048)
            .filter(|&s| {
                let t = gd.typeflags.get(s);
                t.family == u8data::typeflag::family::CONTAINER && t.volume > 0 && gd.shapes.frame(s, 0).is_some()
            })
            .min_by_key(|&s| gd.typeflags.get(s).volume)
            .unwrap();
        let it = app.game.world.get(chest).unwrap();
        app.game.world.set(gd, chest, u8data::map::Item { shape: bag, ..it });
        app.game.world.move_inside(&app.game.data, chest, pack, (10, 10));
        app.windows.grid = true;
        app.windows.view = (640, 400);
        let art = app.art.as_ref().unwrap();
        app.windows.open(art, pack, 2, None, (640, 400));
        app.windows.open(art, chest, 2, Some(pack), (640, 400));
        let grids = app.windows.grids(&app.game.data, art, &app.game.world);
        let of = |bag| grids.iter().find(|g| g.bag == bag).unwrap();
        assert!(of(pack).take_all.is_none(), "not on the backpack itself");
        assert!(of(chest).take_all.is_some(), "on a chest carried in it");
        let (first, c) = of(chest).cells[0];
        let s = app.view.scale as f64;
        app.mouse = ((c[0] + c[2] / 2) as f64 * s, (c[1] + c[3] / 2) as f64 * s);
        assert!(app.take_from_window(), "a right click takes one out");
        assert_eq!(app.game.world.container(first), Some(pack));
        app.take_all(chest);
        for t in things {
            assert_eq!(app.game.world.container(t), Some(pack), "{t} out into the backpack");
        }
    }

    /// "Take all" puts everything in a chest into the Avatar's backpack.
    #[test]
    #[ignore]
    fn take_all_empties_a_chest_into_the_backpack() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let (mut app, chest, things) = chest_by_the_avatar(&dir);
        let pack = app.game.backpack().expect("a backpack");
        app.take_all(chest);
        for t in things {
            assert_eq!(app.game.world.container(t), Some(pack), "{t} in the backpack");
        }
        assert!(app.game.world.contents(chest).is_empty());
    }

    /// A right click on a thing in an open chest's grid takes it (and only that one); one on
    /// the backpack's own things doesn't.
    #[test]
    #[ignore]
    fn a_right_click_takes_a_thing_from_an_open_chest() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let (mut app, chest, things) = chest_by_the_avatar(&dir);
        let pack = app.game.backpack().expect("a backpack");
        app.windows.grid = true;
        app.windows.view = (640, 400);
        let art = app.art.as_ref().unwrap();
        app.windows.open(art, chest, 2, None, (640, 400));
        let g = app.windows.grids(&app.game.data, art, &app.game.world).pop().unwrap();
        let (id, c) = g.cells[1];
        let s = app.view.scale as f64;
        app.mouse = ((c[0] + c[2] / 2) as f64 * s, (c[1] + c[3] / 2) as f64 * s);
        assert!(app.take_from_window(), "taken");
        assert_eq!(app.game.world.container(id), Some(pack));
        let left: Vec<ObjId> = things.iter().copied().filter(|&t| t != id).collect();
        assert!(left.iter().all(|&t| app.game.world.container(t) == Some(chest)), "the rest stay");
        // Now the backpack's own: a right click there does nothing of the kind.
        let art = app.art.as_ref().unwrap();
        app.windows.close(chest);
        app.windows.open(art, pack, 2, None, (640, 400));
        let g = app.windows.grids(&app.game.data, art, &app.game.world).pop().unwrap();
        assert!(g.take_all.is_none(), "no Take all on his own pack");
        let (_, c) = g.cells[0];
        app.mouse = ((c[0] + c[2] / 2) as f64 * s, (c[1] + c[3] / 2) as f64 * s);
        assert!(!app.take_from_window());
    }
}
