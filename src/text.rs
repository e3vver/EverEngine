use crate::package::Asset;
use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
pub fn clock(style: usize) -> Asset {
    let now = chrono::Local::now();
    let text = now
        .format(match style {
            0 => "%H:%M",
            1 => "%d.%m.%Y",
            _ => "%A",
        })
        .to_string();
    let font = FontRef::try_from_slice(include_bytes!("fonts/Unbounded-600.ttf")).unwrap();
    let f = font.as_scaled(PxScale::from(112.));
    let width = (text
        .chars()
        .map(|c| f.h_advance(f.glyph_id(c)))
        .sum::<f32>()
        .ceil() as u32)
        + 8;
    let height = 128;
    let mut bytes = vec![0; (width * height * 4) as usize];
    let mut x = 4.;
    for c in text.chars() {
        let mut glyph = f.scaled_glyph(c);
        glyph.position = point(x, 8. + f.ascent());
        x += f.h_advance(glyph.id);
        if let Some(out) = font.outline_glyph(glyph) {
            let bounds = out.px_bounds();
            out.draw(|px, py, a| {
                let x = px as i32 + bounds.min.x as i32;
                let y = py as i32 + bounds.min.y as i32;
                if x >= 0 && x < width as i32 && y >= 0 && y < height as i32 {
                    let i = 4 * (y as usize * width as usize + x as usize);
                    bytes[i..i + 4].copy_from_slice(&[255, 255, 255, (a * 255.) as u8]);
                }
            });
        }
    }
    Asset::Pixels {
        width,
        height,
        format: 0,
        bytes,
        crop: [1.; 2],
        frames: vec![],
    }
}
