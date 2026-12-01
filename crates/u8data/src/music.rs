//! MUSIC.FLX: entry 0 is a text index ("tenebrae.xmi 8 51 1" — the 2nd field's ASCII code is the
//! song's Flex index); songs are XMIDI (Miles AIL) files. XMIDI → timed MIDI messages.
use crate::flex::Flex;

/// XMIDI timing: AIL plays at a fixed 120 ticks per second.
pub const TICKS_PER_SEC: u32 = 120;

/// One short MIDI message (status, data1, data2) at a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub tick: u32,
    pub status: u8,
    pub d1: u8,
    pub d2: u8,
}

#[derive(Clone, Debug)]
pub struct Song {
    pub name: String,
    pub index: usize,
}

/// Song list from the index text, in file order.
pub fn songs(f: &Flex) -> Vec<Song> {
    let Some(txt) = f.get(0) else { return vec![] };
    String::from_utf8_lossy(txt)
        .lines()
        .take_while(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let name = w.next()?.trim_end_matches(".xmi").to_string();
            let key = w.next()?.bytes().next()? as usize;
            f.get(key).is_some().then_some(Song { name, index: key })
        })
        .collect()
}

fn be32(d: &[u8], o: usize) -> Option<usize> {
    d.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// Find the `n`th EVNT chunk (one per XMID sequence; files may hold several in a CAT).
fn evnt_chunk(d: &[u8], n: usize) -> Option<&[u8]> {
    let mut found = 0;
    let mut o = 0;
    while o + 8 <= d.len() {
        let id = &d[o..o + 4];
        let len = be32(d, o + 4)?;
        match id {
            // Containers: FORM/CAT have a 4-byte type after the length; descend into them.
            b"FORM" | b"CAT " => o += 12,
            b"EVNT" => {
                if found == n {
                    return d.get(o + 8..o + 8 + len);
                }
                found += 1;
                o += 8 + len + (len & 1);
            }
            _ => o += 8 + len + (len & 1),
        }
    }
    None
}

fn vlq(d: &[u8], p: &mut usize) -> Option<u32> {
    let mut v = 0u32;
    for _ in 0..4 {
        let b = *d.get(*p)?;
        *p += 1;
        v = (v << 7) | (b & 0x7F) as u32;
        if b & 0x80 == 0 {
            return Some(v);
        }
    }
    Some(v)
}

/// Decode sequence `n` of an XMIDI file into time-ordered MIDI messages.
/// XMIDI differences from SMF: delays are sums of bytes < 0x80, and note-ons carry a duration
/// (we synthesise the note-off). Sysex and meta events are skipped (end-of-track stops).
pub fn parse_xmidi(d: &[u8], n: usize) -> Option<Vec<Event>> {
    let ev = evnt_chunk(d, n)?;
    // Each with where it sorts among those at its tick: the end of a note begun earlier first (a
    // note struck again at once isn't cut), then the rest as they came, then the end of a note
    // that lasts no time at all, after its own start (else it never stopped: 17 such in the
    // docks' song, 88 in the earth's).
    let (mut out, mut p, mut tick) = (Vec::<(Event, u8)>::new(), 0usize, 0u32);
    while p < ev.len() {
        let b = ev[p];
        if b < 0x80 {
            tick += b as u32;
            p += 1;
            continue;
        }
        p += 1;
        let ch = b & 0x0F;
        match b & 0xF0 {
            0x90 => {
                let (note, vel) = (*ev.get(p)?, *ev.get(p + 1)?);
                p += 2;
                let dur = vlq(ev, &mut p)?;
                out.push((Event { tick, status: b, d1: note, d2: vel }, 1));
                out.push((
                    Event { tick: tick + dur, status: 0x80 | ch, d1: note, d2: 0 },
                    if dur == 0 { 2 } else { 0 },
                ));
            }
            0x80 | 0xA0 | 0xB0 | 0xE0 => {
                out.push((Event { tick, status: b, d1: *ev.get(p)?, d2: *ev.get(p + 1)? }, 1));
                p += 2;
            }
            0xC0 | 0xD0 => {
                out.push((Event { tick, status: b, d1: *ev.get(p)?, d2: 0 }, 1));
                p += 1;
            }
            _ => match b {
                0xFF => {
                    let ty = *ev.get(p)?;
                    p += 1;
                    let len = vlq(ev, &mut p)? as usize;
                    p += len;
                    if ty == 0x2F {
                        break;
                    }
                }
                0xF0 | 0xF7 => {
                    let len = vlq(ev, &mut p)? as usize;
                    p += len;
                }
                _ => return None,
            },
        }
    }
    out.sort_by_key(|&(e, order)| (e.tick, order)); // (stable: the rest as they came)
    Some(out.into_iter().map(|(e, _)| e).collect())
}

/// XMIDI's own controllers (the AIL driver acts on them; they're never sent to a synth):
/// 110–113 channel and voice locks, 114 patch bank select, 115 indirect, 116 FOR (a loop's
/// start, how many times: 0 for ever), 117 NEXT (its end: 64 and up goes back), 118 clear the
/// beat count, 119 callback, 120 sequence branch index (the game's songs mark where another can
/// take over there; to a synth, 120 is "all sound off").
pub fn ail_controller(e: &Event) -> bool {
    e.status & 0xF0 == 0xB0 && (110..=120).contains(&e.d1)
}
const FOR: u8 = 116;
const NEXT: u8 = 117;

/// A song's loop (XMIDI's FOR and NEXT, as AIL plays them): the events from `from` to `to`
/// (indexes) again, `times` times (0: for ever).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loop {
    pub from: usize,
    pub to: usize,
    pub times: u8,
}

/// The first FOR … NEXT in `events`.
pub fn find_loop(events: &[Event]) -> Option<Loop> {
    let is = |e: &Event, c| e.status & 0xF0 == 0xB0 && e.d1 == c;
    let from = events.iter().position(|e| is(e, FOR))?;
    let to = from + events[from..].iter().position(|e| is(e, NEXT) && e.d2 >= 64)?;
    Some(Loop { from, to, times: events[from].d2 })
}

/// What makes the sound: a General MIDI SoundFont, or the emulated Sound Blaster FM chip with the
/// game's own instruments.
///
/// The songs are General MIDI as they are: the installer's music cards are an AdLib, a Sound
/// Blaster Pro (FM, through A16SBFM.DLL), or a Wave Blaster, a Sound Canvas or "General MIDI
/// MPU-401 Compatible" (through A16MT32.DLL, Miles' MPU-401 driver, despite its name), and the
/// programs are an orchestra in GM (49 strings, 52 choir, 47 timpani, 60 horn, 73 flute…). So
/// they go to the SoundFont unchanged, as DOS sends them to a GM synth (GOG's DOSBox: the
/// MPU-401 to Windows' own GS synth). (They were once taken for MT-32 programs and mapped to GM:
/// timpani came out as a square-wave lead, the choir as a viola.)
#[cfg(feature = "synth")]
enum Engine {
    SoundFont(Box<rustysynth::Synthesizer>),
    Fm(Box<crate::fm::FmSynth>),
    /// Out to a MIDI device (the system's synth: Windows' GS Wavetable, as GOG's DOSBox sends it),
    /// on time; nothing comes back to the mix.
    Out(Box<Port>),
}

/// A MIDI device the music is sent to: its sink, the music's volume (each channel's own, as
/// the song set it, scaled by it) and those volumes.
#[cfg(feature = "synth")]
struct Port {
    send: MidiSink,
    volume: f32,
    channel_volume: [u8; 16],
}

/// Sends one short MIDI message (status, data1, data2) to a device.
pub type MidiSink = Box<dyn FnMut([u8; 3]) + Send>;

#[cfg(feature = "synth")]
impl Port {
    /// Every channel quiet and back to its defaults (GM's volume, 100).
    fn reset(&mut self) {
        for ch in 0..16u8 {
            (self.send)([0xB0 | ch, 120, 0]); // all sounds off
            (self.send)([0xB0 | ch, 121, 0]); // controllers back
            (self.send)([0xB0 | ch, 123, 0]); // all notes off
        }
        self.channel_volume = [100; 16];
        self.send_volumes();
    }

    fn send_volumes(&mut self) {
        for ch in 0..16 {
            let v = (self.channel_volume[ch] as f32 * self.volume).round().clamp(0.0, 127.0) as u8;
            (self.send)([0xB0 | ch as u8, 7, v]);
        }
    }

    fn midi(&mut self, status: u8, d1: u8, d2: u8) {
        let (cmd, ch) = (status & 0xF0, (status & 0x0F) as usize);
        match (cmd, d1) {
            // (AIL's own controllers, bank select, loops and the like: its driver keeps them.)
            (0xB0, 110..=120) => {}
            (0xB0, 7) => {
                self.channel_volume[ch] = d2;
                let v = (d2 as f32 * self.volume).round().clamp(0.0, 127.0) as u8;
                (self.send)([status, 7, v]);
            }
            (0xC0 | 0xD0, _) => (self.send)([status, d1, 0]),
            _ => (self.send)([status, d1, d2]),
        }
    }
}

/// Plays decoded XMIDI through a synth (pure Rust apart from the FM chip's C; no system audio
/// needed).
#[cfg(feature = "synth")]
pub struct Sequencer {
    synth: Engine,
    events: Vec<Event>,
    pos: usize,
    /// Current song time in ticks (fractional).
    tick: f64,
    rate: u32,
    pub looping: bool,
    /// The song's loop (FOR … NEXT) and how many times it's gone back; the ends of notes still
    /// sounding when it went back, due on the time it went back to.
    lp: Option<Loop>,
    rounds: u8,
    pending: Vec<Event>,
}

#[cfg(feature = "synth")]
impl Sequencer {
    /// Load a .sf2 SoundFont.
    pub fn new(sf2: &std::path::Path, rate: u32) -> crate::Result<Self> {
        let bad = |e: &dyn std::fmt::Display| crate::Error::Bad(format!("{}: {e}", sf2.display()));
        let sf =
            rustysynth::SoundFont::new(&mut std::io::BufReader::new(std::fs::File::open(sf2)?)).map_err(|e| bad(&e))?;
        let synth =
            rustysynth::Synthesizer::new(&std::sync::Arc::new(sf), &rustysynth::SynthesizerSettings::new(rate as i32))
                .map_err(|e| bad(&e))?;
        Ok(Self::with(Engine::SoundFont(Box::new(synth)), rate))
    }

    /// The Sound Blaster's FM chip, with the game's FM instruments (see [`crate::fm`]).
    pub fn fm(library: crate::fm::Library, rate: u32) -> Self {
        Self::with(Engine::Fm(Box::new(crate::fm::FmSynth::new(library, rate))), rate)
    }

    /// Out to a MIDI device through `send` (timed by the mix's `rate`, as the others).
    pub fn port(send: MidiSink, rate: u32) -> Self {
        let mut port = Port { send, volume: 1.0, channel_volume: [100; 16] };
        port.reset();
        Self::with(Engine::Out(Box::new(port)), rate)
    }

    fn with(synth: Engine, rate: u32) -> Self {
        Self { synth, events: vec![], pos: 0, tick: 0.0, rate, looping: true, lp: None, rounds: 0, pending: vec![] }
    }

    /// Is it the FM chip?
    pub fn is_fm(&self) -> bool {
        matches!(self.synth, Engine::Fm(_))
    }

    /// Is it a MIDI device?
    pub fn is_port(&self) -> bool {
        matches!(self.synth, Engine::Out(_))
    }

    /// Start a song from the beginning (empty = silence).
    pub fn play(&mut self, events: Vec<Event>) {
        match &mut self.synth {
            Engine::SoundFont(s) => s.reset(),
            Engine::Fm(s) => s.reset(),
            Engine::Out(p) => p.reset(),
        }
        self.lp = find_loop(&events);
        self.events = events;
        self.pos = 0;
        self.tick = 0.0;
        self.rounds = 0;
        self.pending.clear();
    }

    pub fn set_volume(&mut self, v: f32) {
        match &mut self.synth {
            Engine::SoundFont(s) => s.set_master_volume(v),
            Engine::Fm(s) => s.set_volume(v),
            Engine::Out(p) => {
                p.volume = v;
                p.send_volumes();
            }
        }
    }

    pub fn finished(&self) -> bool {
        self.pos >= self.events.len()
    }

    fn send(&mut self, e: Event) {
        let (cmd, ch) = (e.status & 0xF0, e.status & 0x0F);
        // (AIL's own controllers stay with it; the FM chip takes the bank select, as AIL's
        // AdLib driver does.)
        if ail_controller(&e) && !(self.is_fm() && e.d1 == 114) {
            return;
        }
        match &mut self.synth {
            Engine::SoundFont(s) => s.process_midi_message(ch as i32, cmd as i32, e.d1 as i32, e.d2 as i32),
            Engine::Fm(s) => s.midi(ch as usize, cmd, e.d1, e.d2),
            Engine::Out(p) => p.midi(e.status, e.d1, e.d2),
        }
    }

    /// At the loop's NEXT, back to its FOR (if it goes round again: for ever, or till it's gone
    /// round as many times as it says; a song played once doesn't go round for ever). Notes
    /// still sounding there end when they would have: their ends are kept, on the new time.
    fn go_back(&mut self) -> bool {
        let Some(lp) = self.lp.filter(|l| l.to == self.pos) else { return false };
        let again = if lp.times == 0 { self.looping } else { self.rounds + 1 < lp.times };
        if !again {
            return false;
        }
        let (end, start) = (self.events[lp.to].tick, self.events[lp.from].tick);
        let ends = self.events[lp.to + 1..].iter().filter(|e| e.status & 0xF0 == 0x80);
        self.pending.extend(ends.map(|e| Event { tick: e.tick - end + start, ..*e }));
        self.rounds = self.rounds.saturating_add(1);
        self.tick = start as f64 + (self.tick - end as f64);
        self.pos = lp.from + 1; // (past the FOR itself)
        true
    }

    fn note_off_all(&mut self) {
        match &mut self.synth {
            Engine::SoundFont(s) => s.note_off_all(false),
            Engine::Fm(s) => s.note_off_all(),
            Engine::Out(p) => {
                for ch in 0..16u8 {
                    (p.send)([0xB0 | ch, 123, 0]);
                }
            }
        }
    }

    /// Fill stereo buffers, firing events on time; loops the song if `looping`.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        const BLOCK: usize = 64;
        let ticks_per_sample = TICKS_PER_SEC as f64 / self.rate as f64;
        let mut i = 0;
        while i < left.len() {
            let now = self.tick;
            let due: Vec<Event> = self.pending.iter().copied().filter(|e| e.tick as f64 <= now).collect();
            self.pending.retain(|e| e.tick as f64 > now);
            due.into_iter().for_each(|e| self.send(e));
            while self.pos < self.events.len() && self.events[self.pos].tick as f64 <= self.tick {
                if self.go_back() {
                    continue;
                }
                self.send(self.events[self.pos]);
                self.pos += 1;
            }
            if self.looping && !self.events.is_empty() && self.finished() {
                self.note_off_all();
                self.pending.clear();
                self.pos = 0;
                self.tick = 0.0;
            }
            let n = BLOCK.min(left.len() - i);
            match &mut self.synth {
                Engine::SoundFont(s) => s.render(&mut left[i..i + n], &mut right[i..i + n]),
                Engine::Fm(s) => s.render(&mut left[i..i + n], &mut right[i..i + n]),
                Engine::Out(_) => {
                    // (The device makes the sound: nothing here.)
                    left[i..i + n].fill(0.0);
                    right[i..i + n].fill(0.0);
                }
            }
            self.tick += n as f64 * ticks_per_sample;
            i += n;
        }
    }
}

/// A device let go of is left quiet (a note held when the music changed would sound on).
#[cfg(feature = "synth")]
impl Drop for Sequencer {
    fn drop(&mut self) {
        if let Engine::Out(p) = &mut self.synth {
            p.reset();
        }
    }
}

#[cfg(all(test, feature = "synth"))]
mod port_tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// Out to a device: the song's messages go on time, its volumes scaled by the music's,
    /// AIL's own controllers (bank select 114…) kept back; a new song (or letting go) quietens
    /// every channel first; nothing comes back to the mix.
    #[test]
    fn songs_go_out_to_a_midi_device() {
        let sent = Arc::new(Mutex::new(Vec::<[u8; 3]>::new()));
        let log = sent.clone();
        let mut seq = Sequencer::port(Box::new(move |m| log.lock().unwrap().push(m)), 1200);
        seq.set_volume(0.5);
        sent.lock().unwrap().clear();
        let ev = |tick, status, d1, d2| Event { tick, status, d1, d2 };
        seq.play(vec![
            ev(0, 0xB0, 114, 1),
            ev(0, 0xB0, 7, 120),
            ev(0, 0xC0, 49, 0),
            ev(10, 0x90, 60, 100),
            ev(20, 0x80, 60, 0),
        ]);
        let quiet = sent.lock().unwrap().iter().filter(|m| m[1] == 123).count();
        assert_eq!(quiet, 16, "every channel's notes off first");
        sent.lock().unwrap().clear();
        let (mut l, mut r) = (vec![1.0f32; 50], vec![1.0f32; 50]); // (1200 Hz: 10 samples a tick)
        seq.render(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|&v| v == 0.0), "the device sounds, not the mix");
        let got = sent.lock().unwrap().clone();
        assert_eq!(got, vec![[0xB0, 7, 60], [0xC0, 49, 0]], "volume halved; bank select kept back; the note not yet");
        let (mut l, mut r) = (vec![0.0f32; 200], vec![0.0f32; 200]);
        seq.render(&mut l, &mut r);
        let got = sent.lock().unwrap().clone();
        assert_eq!(&got[2..4], &[[0x90, 60, 100], [0x80, 60, 0]], "the note on time");
        sent.lock().unwrap().clear();
        drop(seq);
        assert_eq!(sent.lock().unwrap().iter().filter(|m| m[1] == 120).count(), 16, "let go of: quiet");
    }

    /// An XMIDI note-on: delay, status, note, velocity, duration.
    fn xmidi(body: &[u8]) -> Vec<u8> {
        let mut d = b"FORM\0\0\0\0XMIDEVNT".to_vec();
        d.extend((body.len() as u32 + 3).to_be_bytes());
        d.extend(body);
        d.extend([0xFF, 0x2F, 0]);
        d
    }

    /// A note that lasts no time ends after it starts, not before (it sounded on for ever); one
    /// struck again as the last ends isn't cut.
    #[test]
    fn a_note_of_no_length_still_ends() {
        let d = xmidi(&[0x90, 60, 100, 0, 10, 0x90, 62, 100, 10, 10, 0x90, 62, 100, 5]);
        let ev = parse_xmidi(&d, 0).unwrap();
        let at = |s, n, t| ev.iter().position(|e| e.status == s && e.d1 == n && e.tick == t).unwrap();
        assert!(at(0x90, 60, 0) < at(0x80, 60, 0), "{ev:?}");
        assert!(at(0x80, 62, 20) < at(0x90, 62, 20), "the first 62 ends, then the second starts");
    }

    /// Every song, played through twice and round its loop: every note that starts ends (none
    /// held on), nothing of AIL's own reaches the synth.
    #[test]
    #[ignore] // needs U8 data
    fn no_note_is_left_sounding_in_any_song() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let root = std::path::Path::new(&dir);
        let f = crate::flex::Flex::parse(std::fs::read(crate::find_file(root, "SOUND/MUSIC.FLX").unwrap()).unwrap())
            .unwrap();
        for song in songs(&f) {
            let ev = parse_xmidi(f.get(song.index).unwrap(), 0).unwrap();
            let len = ev.last().map_or(0, |e| e.tick) as usize;
            // (The longest note the song writes: none sounds longer.)
            let mut starts = std::collections::HashMap::<(u8, u8), u32>::new();
            let mut written = 0u32;
            for e in &ev {
                let key = (e.status & 15, e.d1);
                match e.status & 0xF0 {
                    0x90 => _ = starts.insert(key, e.tick),
                    0x80 => written = written.max(starts.remove(&key).map_or(0, |s| e.tick - s)),
                    _ => {}
                }
            }
            let sent = Arc::new(Mutex::new(Vec::<(usize, [u8; 3])>::new()));
            let (log, clock) = (sent.clone(), Arc::new(Mutex::new(0usize)));
            let now = clock.clone();
            let mut seq =
                Sequencer::port(Box::new(move |m| log.lock().unwrap().push((*now.lock().unwrap(), m))), 120 * 64);
            seq.play(ev);
            let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
            for t in 0..len * 2 + 200 {
                *clock.lock().unwrap() = t;
                seq.render(&mut l, &mut r);
            }
            let sent = sent.lock().unwrap();
            assert!(!sent.iter().any(|(_, m)| m[0] & 0xF0 == 0xB0 && (110..=119).contains(&m[1])), "{}", song.name);
            // (Notes on and not yet off at the end, the last few ticks' aside.)
            let mut on = std::collections::HashMap::<(u8, u8), usize>::new();
            let mut longest = 0;
            for &(t, m) in sent.iter() {
                let (cmd, key) = (m[0] & 0xF0, (m[0] & 15, m[1]));
                if cmd == 0x90 && m[2] > 0 {
                    on.insert(key, t);
                } else if cmd == 0x80 || cmd == 0x90 {
                    if let Some(s) = on.remove(&key) {
                        longest = longest.max(t - s);
                    }
                }
            }
            let end = len * 2 + 200;
            let most = written as usize + 2;
            let held: Vec<_> = on.iter().filter(|(_, &s)| end - s > most).collect();
            eprintln!(
                "{:9} longest note {:.1}s (written {:.1}s)",
                song.name,
                longest as f32 / 120.0,
                written as f32 / 120.0
            );
            assert!(longest <= most, "{}: a note sounded on past its length", song.name);
            assert!(held.is_empty(), "{}: notes left on: {held:?}", song.name);
        }
    }

    /// The song's loop (FOR … NEXT) goes round from its FOR, not the song's start (the intro
    /// plays once), with notes held across it ending on time; AIL's own controllers (the loop's,
    /// the branch marks: 120 is "all sound off" to a synth) never reach the synth.
    #[test]
    fn songs_loop_as_ail_plays_them() {
        let d = xmidi(&[
            0x90, 40, 100, 5, // intro note
            10, 0xB0, 116, 0, // FOR (for ever), tick 10
            0xB0, 120, 1, // a branch mark
            0x90, 50, 100, 25, // held across the loop: ends at 35
            20, 0xB0, 117, 127, // NEXT, tick 30
        ]);
        let ev = parse_xmidi(&d, 0).unwrap();
        assert_eq!(find_loop(&ev).map(|l| (ev[l.from].tick, ev[l.to].tick, l.times)), Some((10, 30, 0)));
        let sent = Arc::new(Mutex::new(Vec::<[u8; 3]>::new()));
        let log = sent.clone();
        // (A tick to each 64 samples, the block it looks for what's due in.)
        let mut seq = Sequencer::port(Box::new(move |m| log.lock().unwrap().push(m)), 120 * 64);
        seq.play(ev);
        sent.lock().unwrap().clear();
        let (mut l, mut r) = (vec![0.0f32; 64 * 64], vec![0.0f32; 64 * 64]);
        seq.render(&mut l, &mut r);
        let got = sent.lock().unwrap().clone();
        let ons: Vec<u8> = got.iter().filter(|m| m[0] == 0x90).map(|m| m[1]).collect();
        assert_eq!(ons.iter().filter(|&&n| n == 40).count(), 1, "the intro once: {got:?}");
        assert!(ons.iter().filter(|&&n| n == 50).count() >= 2, "the loop again: {got:?}");
        assert!(!got.iter().any(|m| m[0] == 0xB0 && (116..=120).contains(&m[1])), "AIL's controllers kept back");
        // Every 50 started is ended (the one held across the loop too, 5 ticks after going round).
        let offs = got.iter().filter(|m| m[0] == 0x80 && m[1] == 50).count();
        assert!(offs + 1 >= ons.iter().filter(|&&n| n == 50).count(), "{got:?}");
    }
}

/// Find a General MIDI SoundFont: `$U8_SOUNDFONT`, any .sf2 in the data dir (or its SOUND),
/// then in `extra` (the program's own folders, the settings folder…), then common system paths:
/// Linux's, Homebrew's, and macOS's own place for sound banks.
pub fn find_soundfont(data_dir: &std::path::Path, extra: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    if let Ok(p) = std::env::var("U8_SOUNDFONT") {
        return Some(PathBuf::from(p));
    }
    let sf2_in = |d: &std::path::Path| -> Option<PathBuf> {
        std::fs::read_dir(d)
            .ok()?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("sf2")))
    };
    let banks = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Audio/Sounds/Banks"));
    [data_dir.to_path_buf(), data_dir.join("SOUND")]
        .into_iter()
        .chain(extra.iter().cloned())
        .chain(banks)
        .chain([
            PathBuf::from("/usr/share/soundfonts"),
            PathBuf::from("/usr/share/sounds/sf2"),
            PathBuf::from("/usr/share/sounds/sf3"),
            PathBuf::from("/usr/local/share/soundfonts"),
            PathBuf::from("/opt/homebrew/share/soundfonts"),
        ])
        .find_map(|d| sf2_in(&d))
}
