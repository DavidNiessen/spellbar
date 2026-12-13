//! Images with text for the recognition tests, drawn with a 5×7 dot font so that no font file
//! is needed.

/// Rows of each glyph, five bits each, the leftmost dot in the highest bit.
fn glyph(c: char) -> [u8; 7] {
    match c {
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        _ => [0; 7],
    }
}

/// A PNG of `text` in black on white, each dot `SCALE` pixels wide.
pub(crate) fn png(text: &str) -> Vec<u8> {
    const SCALE: u32 = 8;
    const MARGIN: u32 = 4 * SCALE;
    let count = u32::try_from(text.chars().count()).expect("short text");
    let width = MARGIN * 2 + count * 6 * SCALE;
    let height = MARGIN * 2 + 7 * SCALE;
    let mut image = image::GrayImage::from_pixel(width, height, image::Luma([255]));
    for (index, c) in (0_u32..).zip(text.chars()) {
        for (row, bits) in (0_u32..).zip(glyph(c)) {
            for column in 0..5 {
                if bits & (0x10 >> column) == 0 {
                    continue;
                }
                let x0 = MARGIN + (index * 6 + column) * SCALE;
                let y0 = MARGIN + row * SCALE;
                for y in y0..y0 + SCALE {
                    for x in x0..x0 + SCALE {
                        image.put_pixel(x, y, image::Luma([0]));
                    }
                }
            }
        }
    }
    let mut png = Vec::new();
    image
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("encode");
    png
}
