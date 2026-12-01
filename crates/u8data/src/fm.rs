//! The music as a Sound Blaster plays it (ours): MUSIC.FLX's songs through an emulated Yamaha
//! OPL FM chip (Nuked-OPL3, in its OPL2 mode), driven the way the Miles AIL AdLib driver the
//! game ships (SOUND/A16SBFM.DLL) drives it, with the game's own FM instruments (MUSIC.FLX
//! entry 259, AIL's "global timbre library" — the SAMPLE.AD format). So it sounds as it does in
//! DOS (and DOSBox) on a Sound Blaster, not as the MT-32's instruments guessed at in General MIDI.
//!
//! The driver as ScummVM's `MidiDriver_Miles_AdLib` describes it: nine two-operator voices;
//! a program change picks the instrument (bank, patch) from the library, the bank set by XMIDI
//! controller 114 beforehand; the percussion channel (10) plays bank 127's instrument for each
//! note, at the note that instrument names; a note's loudness is the channel's volume times its
//! expression times the note's velocity (through AIL's sensitivity table), taken off the
//! carrier's level (and the modulator's too when the two are added).
use crate::flex::Flex;
use std::collections::HashMap;

/// The instrument library's place in MUSIC.FLX.
pub const LIBRARY: usize = 259;
/// The OPL2's voices.
const VOICES: usize = 9;
/// Each voice's modulator operator (its carrier is 3 on).
const OPERATOR: [u16; VOICES] = [0x00, 0x01, 0x02, 0x08, 0x09, 0x0A, 0x10, 0x11, 0x12];
/// MIDI channel 10, the drums, and the bank its instruments are in (by note).
const DRUMS: usize = 9;
const DRUM_BANK: u8 = 127;
/// XMIDI's patch bank select.
const BANK_SELECT: u8 = 114;
/// AIL's velocity sensitivity: a note's velocity / 8 to its loudness (of 127).
const SENSITIVITY: [i32; 16] = [82, 85, 88, 91, 94, 97, 100, 103, 106, 109, 112, 115, 118, 121, 124, 127];
/// The chip's output (16-bit) to the mix's level: about as loud as the SoundFont's music.
const GAIN: f32 = 2.5 / 32768.0;

/// One FM instrument: two operators' registers and how it's connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instrument {
    /// Semitones to shift a note by; for a drum, the note it sounds at.
    pub transpose: i8,
    /// Registers 0x20, 0x40, 0x60, 0x80, 0xE0 for the modulator, then the carrier.
    pub modulator: [u8; 5],
    pub carrier: [u8; 5],
    /// Register 0xC0: feedback and connection (bit 0: the operators added, not one into the other).
    pub connection: u8,
}

/// The instruments, by (bank, patch).
#[derive(Clone, Debug, Default)]
pub struct Library(HashMap<(u8, u8), Instrument>);

impl Library {
    /// Read AIL's timbre library: (patch, bank, offset) records to an 0xFF, each instrument at
    /// its offset as a length (14) and 12 bytes.
    pub fn parse(d: &[u8]) -> Option<Self> {
        let mut lib = HashMap::new();
        let mut i = 0;
        while *d.get(i)? != 0xFF {
            let (patch, bank) = (d[i], *d.get(i + 1)?);
            let at = u32::from_le_bytes(d.get(i + 2..i + 6)?.try_into().ok()?) as usize;
            i += 6;
            let t = d.get(at..at + 14)?;
            if u16::from_le_bytes([t[0], t[1]]) < 14 {
                continue;
            }
            let ins = Instrument {
                transpose: t[2] as i8,
                modulator: [t[3], t[4], t[5], t[6], t[7]],
                connection: t[8],
                carrier: [t[9], t[10], t[11], t[12], t[13]],
            };
            lib.insert((bank, patch), ins);
        }
        (!lib.is_empty()).then_some(Self(lib))
    }

    /// From MUSIC.FLX.
    pub fn from_music(f: &Flex) -> Option<Self> {
        Self::parse(f.get(LIBRARY)?)
    }

    pub fn get(&self, bank: u8, patch: u8) -> Option<&Instrument> {
        self.0.get(&(bank, patch))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Clone, Copy)]
struct Channel {
    bank: u8,
    instrument: Option<Instrument>,
    volume: i32,
    expression: i32,
    /// Pitch bend, -8192..8191 (two semitones either way).
    bend: i32,
    sustain: bool,
}

impl Default for Channel {
    fn default() -> Self {
        Self { bank: 0, instrument: None, volume: 127, expression: 127, bend: 0, sustain: false }
    }
}

#[derive(Clone, Copy, Default)]
struct Voice {
    /// The note it plays (MIDI channel, note), and the instrument it plays it with.
    note: Option<(usize, u8)>,
    instrument: Option<Instrument>,
    velocity: u8,
    /// Let go while the sustain pedal was down: it sounds on till the pedal comes up.
    held: bool,
    /// When it started (for taking the oldest when all are busy).
    age: u64,
}

/// The FM synthesiser: MIDI messages in, stereo samples out.
pub struct FmSynth {
    chip: nuked_opl3::Opl3Chip,
    library: Library,
    channels: [Channel; 16],
    voices: [Voice; VOICES],
    count: u64,
    volume: f32,
    buf: Vec<i16>,
}

impl FmSynth {
    pub fn new(library: Library, rate: u32) -> Self {
        let mut s = Self {
            chip: nuked_opl3::Opl3Chip::new(rate),
            library,
            channels: [Channel::default(); 16],
            voices: [Voice::default(); VOICES],
            count: 0,
            volume: 1.0,
            buf: vec![],
        };
        s.reset();
        s
    }

    /// Everything off and back to the start: the OPL2's waveforms on, no voice sounding.
    pub fn reset(&mut self) {
        self.chip.write_register(0x105, 0x00); // (an OPL2, as the Sound Blaster's)
        self.chip.write_register(0x01, 0x20); // (its waveform select on)
        self.chip.write_register(0x08, 0x00);
        self.chip.write_register(0xBD, 0x00); // (melodic: no rhythm section)
        for (v, op) in OPERATOR.into_iter().enumerate() {
            self.key(v, false, 0, 0);
            self.chip.write_register(0x40 + op, 0x3F);
            self.chip.write_register(0x43 + op, 0x3F);
        }
        self.channels = [Channel::default(); 16];
        self.voices = [Voice::default(); VOICES];
    }

    pub fn set_volume(&mut self, v: f32) {
        self.volume = v;
    }

    /// Every note let go.
    pub fn note_off_all(&mut self) {
        for v in 0..VOICES {
            self.release(v);
        }
    }

    /// One MIDI message: `cmd` (0x80, 0x90, 0xB0, 0xC0, 0xE0…) on channel `ch`.
    pub fn midi(&mut self, ch: usize, cmd: u8, d1: u8, d2: u8) {
        let ch = ch & 15;
        match cmd {
            0x80 => self.note_off(ch, d1),
            0x90 if d2 == 0 => self.note_off(ch, d1),
            0x90 => self.note_on(ch, d1, d2),
            0xB0 => self.controller(ch, d1, d2),
            0xC0 => {
                let c = &mut self.channels[ch];
                // (AIL: the patch from the bank chosen; one not in it, from bank 0.)
                c.instrument = self.library.get(c.bank, d1).or_else(|| self.library.get(0, d1)).copied();
            }
            0xE0 => {
                self.channels[ch].bend = ((d2 as i32) << 7 | d1 as i32) - 8192;
                for v in 0..VOICES {
                    if self.voices[v].note.is_some_and(|(c, _)| c == ch) {
                        self.pitch(v, true);
                    }
                }
            }
            _ => {}
        }
    }

    fn controller(&mut self, ch: usize, c: u8, v: u8) {
        match c {
            7 | 11 => {
                if c == 7 {
                    self.channels[ch].volume = v as i32;
                } else {
                    self.channels[ch].expression = v as i32;
                }
                for i in 0..VOICES {
                    if self.voices[i].note.is_some_and(|(c, _)| c == ch) {
                        self.level(i);
                    }
                }
            }
            64 => {
                self.channels[ch].sustain = v >= 64;
                if v < 64 {
                    for i in 0..VOICES {
                        if self.voices[i].held && self.voices[i].note.is_some_and(|(c, _)| c == ch) {
                            self.release(i);
                        }
                    }
                }
            }
            BANK_SELECT => self.channels[ch].bank = v,
            121 => {
                let c = &mut self.channels[ch];
                (c.volume, c.expression, c.bend, c.sustain) = (127, 127, 0, false);
            }
            120 | 123 => {
                for i in 0..VOICES {
                    if self.voices[i].note.is_some_and(|(c, _)| c == ch) {
                        self.release(i);
                    }
                }
            }
            _ => {}
        }
    }

    fn note_on(&mut self, ch: usize, note: u8, velocity: u8) {
        let ins = match ch {
            DRUMS => self.library.get(DRUM_BANK, note).copied(),
            _ => self.channels[ch].instrument,
        };
        let Some(ins) = ins else { return };
        // A free voice (the one let go longest ago, its sound most died away); with none free, one
        // from the channel sounding the most at once (a chord's note gives way before a tune's
        // or the bass's only one), its oldest; the drums last of all.
        let free = (0..VOICES).filter(|&v| self.voices[v].note.is_none()).min_by_key(|&v| self.voices[v].age);
        let v = free.unwrap_or_else(|| {
            let busy = |c: usize| self.voices.iter().filter(|v| v.note.is_some_and(|(vc, _)| vc == c)).count();
            (0..VOICES)
                .min_by_key(|&v| {
                    let c = self.voices[v].note.map_or(0, |(c, _)| c);
                    (c == DRUMS, std::cmp::Reverse(busy(c)), self.voices[v].age)
                })
                .unwrap_or(0)
        });
        self.key(v, false, 0, 0);
        self.count += 1;
        self.voices[v] =
            Voice { note: Some((ch, note)), instrument: Some(ins), velocity, held: false, age: self.count };
        let (m, c) = (OPERATOR[v], OPERATOR[v] + 3);
        for (k, reg) in [0x20u16, 0x40, 0x60, 0x80, 0xE0].into_iter().enumerate() {
            self.chip.write_register(reg + m, ins.modulator[k]);
            self.chip.write_register(reg + c, ins.carrier[k]);
        }
        self.chip.write_register(0xC0 + v as u16, ins.connection & 0x0F);
        self.level(v);
        self.pitch(v, true);
    }

    fn note_off(&mut self, ch: usize, note: u8) {
        for v in 0..VOICES {
            if self.voices[v].note == Some((ch, note)) && !self.voices[v].held {
                if self.channels[ch].sustain {
                    self.voices[v].held = true;
                } else {
                    self.release(v);
                }
            }
        }
    }

    /// Voice `v` let go: its sound dies away as its instrument's release says.
    fn release(&mut self, v: usize) {
        if self.voices[v].note.is_some() {
            self.pitch(v, false);
            self.voices[v].note = None;
            self.voices[v].held = false;
        }
    }

    /// Voice `v`'s loudness: its channel's volume, expression and its velocity, off the carrier's
    /// level (and the modulator's when the two are added).
    fn level(&mut self, v: usize) {
        let Voice { note: Some((ch, _)), instrument: Some(ins), velocity, .. } = self.voices[v] else { return };
        let c = self.channels[ch];
        let loud = (c.volume * c.expression / 127 * SENSITIVITY[(velocity >> 3) as usize] / 127).clamp(0, 127);
        let scale = |reg: u8| (reg & 0xC0) | (63 - ((63 - (reg & 0x3F) as i32) * loud / 127)) as u8;
        self.chip.write_register(0x40 + OPERATOR[v] + 3, scale(ins.carrier[1]));
        if ins.connection & 1 != 0 {
            self.chip.write_register(0x40 + OPERATOR[v], scale(ins.modulator[1]));
        }
    }

    /// Voice `v`'s pitch (its note, transposed, bent), keyed on or off.
    fn pitch(&mut self, v: usize, on: bool) {
        let Voice { note: Some((ch, note)), instrument: Some(ins), .. } = self.voices[v] else { return };
        let note = match ch {
            DRUMS => ins.transpose as f32,
            _ => note as f32 + ins.transpose as f32 + self.channels[ch].bend as f32 / 4096.0,
        };
        let hz = 440.0 * 2f32.powf((note - 69.0) / 12.0);
        let (block, fnum) = fnumber(hz);
        self.key(v, on, block, fnum);
    }

    fn key(&mut self, v: usize, on: bool, block: u8, fnum: u16) {
        self.chip.write_register(0xA0 + v as u16, fnum as u8);
        self.chip.write_register(0xB0 + v as u16, (on as u8) << 5 | block << 2 | (fnum >> 8) as u8 & 3);
    }

    /// Fill stereo buffers (adding nothing: they're set).
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        self.buf.resize(n * 2, 0);
        _ = self.chip.generate_stream(&mut self.buf);
        let g = GAIN * self.volume;
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).take(n).enumerate() {
            *l = self.buf[2 * i] as f32 * g;
            *r = self.buf[2 * i + 1] as f32 * g;
        }
    }
}

/// A frequency as the OPL takes it: the octave block (0–7) and the F-number (under 1024) for
/// `hz` (the chip's 49716 Hz clock: hz = fnum × 49716 / 2^(20 − block)).
pub fn fnumber(hz: f32) -> (u8, u16) {
    for block in 0..8u8 {
        let f = (hz * (1u32 << (20 - block)) as f32 / 49716.0).round();
        if f < 1024.0 {
            return (block, f.max(0.0) as u16);
        }
    }
    (7, 1023)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A (440 Hz) as the OPL takes it: block 4, F-number 580 (580 × 49716 / 2^16 = 440).
    #[test]
    fn notes_become_blocks_and_f_numbers() {
        assert_eq!(fnumber(440.0), (4, 580));
        let (b, f) = fnumber(110.0);
        assert!(b < 4 && f < 1024 && f >= 512, "{b} {f}");
        let back = |(b, f): (u8, u16)| f as f32 * 49716.0 / (1u32 << (20 - b)) as f32;
        for hz in [30.0f32, 261.6, 1000.0, 4000.0] {
            assert!((back(fnumber(hz)) - hz).abs() / hz < 0.01, "{hz}");
        }
    }

    /// The library's records: (patch, bank, offset), each instrument 14 bytes from its length.
    #[test]
    fn a_timbre_library_parses() {
        let mut d = vec![5, 1, 7, 0, 0, 0, 0xFF];
        d.extend([14, 0, 0xF4, 1, 0x4F, 0xB1, 0x53, 0, 6, 0x11, 0, 0xC2, 0x74, 0]);
        let lib = Library::parse(&d).unwrap();
        let ins = lib.get(1, 5).unwrap();
        assert_eq!((ins.transpose, ins.modulator, ins.connection), (-12, [1, 0x4F, 0xB1, 0x53, 0], 6));
        assert_eq!(ins.carrier, [0x11, 0, 0xC2, 0x74, 0]);
        assert!(lib.get(0, 5).is_none());
    }

    /// Every song's instruments are in the game's library: each program change, from the bank its
    /// channel chose (or bank 0), and each drum.
    #[test]
    #[ignore] // needs U8 data
    fn every_song_finds_its_instruments() {
        let Ok(dir) = std::env::var("U8_DATA") else { return };
        let root = std::path::Path::new(&dir);
        let f = Flex::parse(std::fs::read(crate::find_file(root, "SOUND/MUSIC.FLX").unwrap()).unwrap()).unwrap();
        let lib = Library::from_music(&f).expect("entry 259");
        assert_eq!(lib.len(), 269);
        let (mut missing, mut used) = (vec![], 0);
        for song in crate::music::songs(&f) {
            let events = crate::music::parse_xmidi(f.get(song.index).unwrap(), 0).unwrap();
            let mut bank = [0u8; 16];
            let mut busiest = 0;
            let mut on = std::collections::HashSet::new();
            for e in &events {
                let ch = (e.status & 15) as usize;
                match e.status & 0xF0 {
                    0xB0 if e.d1 == BANK_SELECT => bank[ch] = e.d2,
                    0xC0 if ch != DRUMS => {
                        used += 1;
                        if lib.get(bank[ch], e.d1).or_else(|| lib.get(0, e.d1)).is_none() {
                            missing.push((song.name.clone(), bank[ch], e.d1));
                        }
                    }
                    // (Drum 27 has no instrument: the driver plays nothing for it either.)
                    0x90 if ch == DRUMS && e.d2 > 0 && e.d1 != 27 && lib.get(DRUM_BANK, e.d1).is_none() => {
                        missing.push((song.name.clone(), DRUM_BANK, e.d1));
                    }
                    0x90 if e.d2 > 0 => _ = on.insert((ch, e.d1)),
                    0x80 | 0x90 => _ = on.remove(&(ch, e.d1)),
                    _ => {}
                }
                busiest = busiest.max(on.len());
            }
            eprintln!("{:10} at most {busiest} notes at once", song.name);
        }
        assert!(used > 50, "programs: {used}");
        assert!(missing.is_empty(), "not in the library: {missing:?}");
    }

    /// A note sounds and stops; ten at once share nine voices (the oldest gives way); drums play
    /// their own instrument at its own note.
    #[test]
    fn notes_sound_on_the_chip() {
        let ins = Instrument {
            transpose: 0,
            modulator: [0x01, 0x10, 0xF0, 0x77, 0],
            carrier: [0x01, 0x00, 0xF0, 0x77, 0],
            connection: 0,
        };
        let drum = Instrument { transpose: 40, ..ins };
        let lib = Library([((0, 0), ins), ((DRUM_BANK, 36), drum)].into_iter().collect());
        let mut s = FmSynth::new(lib, 44100);
        let (mut l, mut r) = (vec![0.0f32; 2048], vec![0.0f32; 2048]);
        s.render(&mut l, &mut r);
        assert!(l.iter().all(|&v| v == 0.0), "silent to begin with");
        s.midi(0, 0xC0, 0, 0);
        s.midi(0, 0x90, 60, 100);
        s.render(&mut l, &mut r);
        assert!(l.iter().any(|&v| v.abs() > 0.01), "a note sounds");
        s.midi(1, 0xC0, 0, 0);
        s.midi(1, 0x90, 30, 100); // (a bass line: one note on its channel)
        for n in 0..10 {
            s.midi(0, 0x90, 40 + n, 100);
        }
        assert_eq!(s.voices.iter().filter(|v| v.note.is_some()).count(), VOICES);
        assert!(!s.voices.iter().any(|v| v.note == Some((0, 60))), "the first gave way");
        assert!(s.voices.iter().any(|v| v.note == Some((1, 30))), "the chord's notes give way, not the bass");
        s.midi(DRUMS, 0x90, 36, 100);
        assert!(s.voices.iter().any(|v| v.note == Some((DRUMS, 36)) && v.instrument == Some(drum)));
        s.note_off_all();
        assert!(s.voices.iter().all(|v| v.note.is_none()));
    }
}
