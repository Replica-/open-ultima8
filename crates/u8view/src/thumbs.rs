//! A picture of the game with each save (ours): the world as it was (no windows or menus over
//! it), small, beside the save as SAVEGAME/U8SAVE.nnn.png, shown in the diary by its entry.
use super::*;

/// The picture's size (pixels).
pub(crate) const THUMB: (u32, u32) = (160, 100);

/// Where the picture of saved game `slot` is kept.
pub(crate) fn thumb_path(root: &std::path::Path, slot: u32) -> Option<std::path::PathBuf> {
    Some(u8data::find_file(root, "SAVEGAME").ok()?.join(format!("U8SAVE.{slot:03}.png")))
}

/// `px` (RGBA, `w`×`h`) shrunk to [`THUMB`]: its middle at the picture's shape, each pixel the
/// mean of those it covers.
pub(crate) fn shrink(px: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (tw, th) = THUMB;
    // (The middle of the frame, cut to the picture's shape.)
    let (cw, ch) = if w * th > h * tw { (h * tw / th, h) } else { (w, w * th / tw) };
    let (x0, y0) = ((w - cw) / 2, (h - ch) / 2);
    let mut out = vec![0u8; (tw * th * 4) as usize];
    for ty in 0..th {
        let (sy0, sy1) = (y0 + ty * ch / th, (y0 + (ty + 1) * ch / th).max(y0 + ty * ch / th + 1));
        for tx in 0..tw {
            let (sx0, sx1) = (x0 + tx * cw / tw, (x0 + (tx + 1) * cw / tw).max(x0 + tx * cw / tw + 1));
            let mut sum = [0u32; 3];
            let mut n = 0;
            for sy in sy0..sy1.min(h) {
                for sx in sx0..sx1.min(w) {
                    let s = ((sy * w + sx) * 4) as usize;
                    for k in 0..3 {
                        sum[k] += px[s + k] as u32;
                    }
                    n += 1;
                }
            }
            let d = ((ty * tw + tx) * 4) as usize;
            for k in 0..3 {
                out[d + k] = (sum[k] / n.max(1)) as u8;
            }
            out[d + 3] = 255;
        }
    }
    out
}

/// A PNG of an RGBA picture.
fn png_bytes(px: &[u8], (w, h): (u32, u32)) -> Option<Vec<u8>> {
    let mut out = vec![];
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().ok()?.write_image_data(px).ok()?;
    Some(out)
}

/// The picture kept with saved game `slot`, if there is one: RGBA, [`THUMB`] in size.
pub(crate) fn read_thumb(root: &std::path::Path, slot: u32) -> Option<Vec<u8>> {
    let data = std::fs::read(thumb_path(root, slot)?).ok()?;
    let mut r = png::Decoder::new(std::io::Cursor::new(data)).read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let ok = info.color_type == png::ColorType::Rgba
        && info.bit_depth == png::BitDepth::Eight
        && (info.width, info.height) == THUMB;
    ok.then(|| buf[..info.buffer_size()].to_vec())
}

impl App {
    /// The game was saved in `slot`: a picture of the world as last drawn goes with it.
    pub(super) fn keep_thumb(&self, slot: u32) {
        let (ww, wh) = self.world_size();
        let (bw, bh) = (ww * self.frame_ss, wh * self.frame_ss);
        if self.buf.len() != (bw * bh * 4) as usize || bw == 0 || bh == 0 {
            return; // (nothing drawn yet)
        }
        let Some(p) = thumb_path(&self.root, slot) else { return };
        if let Some(png) = png_bytes(&shrink(&self.buf, bw, bh), THUMB) {
            if let Err(e) = std::fs::write(&p, png) {
                eprintln!("couldn't keep the save's picture in {}: {e}", p.display());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame shrinks to the picture's size from its middle (cut to its shape), the colours
    /// kept; it goes to a PNG and comes back the same.
    #[test]
    fn a_save_keeps_a_small_picture() {
        // A frame wider than the picture's shape: red on the left half, blue on the right, with
        // a green band down its far left that's cut off.
        let (w, h) = (400u32, 200u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                let c = if x < 20 {
                    [0, 255, 0]
                } else if x < w / 2 {
                    [255, 0, 0]
                } else {
                    [0, 0, 255]
                };
                px[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        let t = shrink(&px, w, h);
        assert_eq!(t.len(), (THUMB.0 * THUMB.1 * 4) as usize);
        let at = |x: u32, y: u32| &t[((y * THUMB.0 + x) * 4) as usize..][..3];
        assert_eq!(at(0, 50), [255, 0, 0], "the left edge cut off: no green");
        assert_eq!(at(THUMB.0 - 1, 50), [0, 0, 255]);
        let dir = std::env::temp_dir().join(format!("u8-thumb-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("SAVEGAME")).unwrap();
        std::fs::write(thumb_path(&dir, 3).unwrap(), png_bytes(&t, THUMB).unwrap()).unwrap();
        assert_eq!(read_thumb(&dir, 3).as_deref(), Some(&t[..]));
        assert!(read_thumb(&dir, 4).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }
}
