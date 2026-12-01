//! Autosaves (ours): the diary's Entry 2 when the Avatar comes into another area, Entry 3 every
//! few minutes of play. (Entry 1 is the beginning, which can't be written.) Each waits till the
//! game can be saved: no scene running, nothing to answer, the Avatar alive.
use super::*;

/// The diary's Entry 2 and 3 (slots are entries less one).
pub(crate) const AREA_SLOT: u32 = 1;
pub(crate) const TIMED_SLOT: u32 = 2;
/// Seconds of play between timed saves (the game waiting in a menu doesn't count).
pub(crate) const EVERY: f32 = 300.0;

#[derive(Debug, Default)]
pub(crate) struct AutoSaves {
    /// Into another area: its save is to be made.
    pub area_due: bool,
    /// Seconds played since the last timed save.
    pub played: f32,
}

impl App {
    /// After an update of `dt` seconds of play: the autosaves due, made once the game can be
    /// saved (one a frame).
    pub(super) fn autosave(&mut self, dt: f32) {
        if !self.settings.autosave {
            self.autosaves = AutoSaves::default();
            return;
        }
        self.autosaves.played += dt;
        let timed = self.autosaves.played >= EVERY;
        if !self.autosaves.area_due && !timed {
            return;
        }
        if !self.can_autosave() {
            return;
        }
        let slot = if self.autosaves.area_due { AREA_SLOT } else { TIMED_SLOT };
        let desc = format!("Autosave: {}", presence::place(self.game.world.map()));
        match self.game.save(&self.root, slot, &desc) {
            Ok(_) => {
                self.keep_fog(slot);
                self.keep_thumb(slot);
                self.notice("Autosaved.");
            }
            Err(e) => eprintln!("autosave: {e}"),
        }
        if slot == AREA_SLOT {
            self.autosaves.area_due = false;
        } else {
            self.autosaves.played = 0.0;
        }
    }

    /// Could the game be saved now: the Avatar about and alive, no scene, nothing to answer or
    /// carried, no name still to give?
    fn can_autosave(&self) -> bool {
        self.game.avatar.is_some()
            && !self.game.avatar_dead()
            && !self.game.in_stasis()
            && !self.ui_blocking()
            && self.item_drag.is_none()
            && self.slider.is_none()
            && !self.game.needs_name()
            && !self.menu_open()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Into another area: Entry 2 is written (named for the place); every five minutes of play:
    /// Entry 3. Nothing with autosaving off. (Writes into a copy of the game's folder.)
    #[test]
    #[ignore] // needs U8 data
    fn autosaves_go_in_entries_two_and_three() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let tmp = std::env::temp_dir().join(format!("u8-autosave-{}", std::process::id()));
        let copy = |from: &std::path::Path, to: &std::path::Path| {
            for e in walk(from) {
                let rel = e.strip_prefix(from).unwrap();
                let dest = to.join(rel);
                std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
                std::fs::copy(&e, &dest).unwrap();
            }
        };
        let root = std::path::PathBuf::from(&dir);
        // (Only what a game needs: STATIC, USECODE, SOUND's index, SAVEGAME.)
        for sub in ["STATIC", "USECODE", "SAVEGAME"] {
            copy(&root.join(sub), &tmp.join(sub));
        }
        let game = u8engine::Game::open(&tmp, Some(0), None).unwrap();
        let mut app = App::new(game, &tmp);
        app.game.set_avatar_name("Avatar");
        (app.menu, app.film) = (None, None);
        let saved = |slot: u32| u8data::save::list(&tmp).into_iter().find(|s| s.0 == slot).map(|s| s.1);
        assert!(saved(AREA_SLOT).is_none() && saved(TIMED_SLOT).is_none());
        app.settings.autosave = true;
        app.autosaves.area_due = true;
        // (A world frame as if drawn: a gradient, for the save's picture.)
        app.frame_ss = 1;
        let (ww, wh) = app.world_size();
        app.buf = (0..ww * wh).flat_map(|i| [(i % ww * 255 / ww) as u8, 90, (i / ww * 255 / wh) as u8, 255]).collect();
        app.autosave(0.1);
        let place = presence::place(app.game.world.map());
        assert_eq!(saved(AREA_SLOT), Some(format!("Autosave: {place}")), "Entry 2 on coming into an area");
        assert!(crate::thumbs::read_thumb(&tmp, AREA_SLOT).is_some(), "its picture with it");
        // The diary shows it in Entry 2.
        let pal = app.game.data.palette.clone();
        let (mut m, mut art) = (menu::Menu::load(&tmp, &pal).unwrap(), art::GumpArt::load(&tmp, &pal).unwrap());
        m.open(menu::Page::Diary(menu::Diary::Read));
        let mut px = vec![0u8; 320 * 200 * 4 * 9];
        art.set_style(3, false);
        m.draw(&mut Canvas::new(&mut px, 960, 600), &mut art, (320, 200));
        if let Ok(out) = std::env::var("U8_SHOTS") {
            let mut ppm = b"P6 960 600 255\n".to_vec();
            px.chunks(4).for_each(|p| ppm.extend(&p[..3]));
            std::fs::write(format!("{out}/diary_thumbs.ppm"), ppm).unwrap();
        }
        assert!(saved(TIMED_SLOT).is_none());
        app.autosave(EVERY - 1.0);
        assert!(saved(TIMED_SLOT).is_none(), "not yet");
        app.autosave(2.0);
        assert!(saved(TIMED_SLOT).is_some(), "Entry 3 after five minutes' play");
        assert!(app.autosaves.played < 1.0);
        std::fs::remove_dir_all(&tmp).ok();
    }

    fn walk(d: &std::path::Path) -> Vec<std::path::PathBuf> {
        let Ok(rd) = std::fs::read_dir(d) else { return vec![] };
        rd.flatten().flat_map(|e| if e.path().is_dir() { walk(&e.path()) } else { vec![e.path()] }).collect()
    }
}
