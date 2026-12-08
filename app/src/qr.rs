//! QR codes as images the window shows on white.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Pixels per module. The window scales the image with nearest-neighbour sampling, so a small one
/// stays sharp.
const SCALE: usize = 4;
/// Modules of white around the code. The card around it adds more.
const BORDER: i32 = 1;
const WHITE: Rgba8Pixel = Rgba8Pixel {
    r: 0xff,
    g: 0xff,
    b: 0xff,
    a: 0xff,
};
/// The site's ink, `#0d2229`.
const INK: Rgba8Pixel = Rgba8Pixel {
    r: 0x0d,
    g: 0x22,
    b: 0x29,
    a: 0xff,
};

/// `text` as a dark-on-white QR code, or an empty image if it is too long for one.
pub fn image(text: &str) -> Image {
    use qrcodegen::{QrCode, QrCodeEcc};
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Medium) else {
        return Image::default();
    };
    let modules = usize::try_from(code.size() + BORDER * 2).unwrap_or(0);
    let side = modules * SCALE;
    let Ok(side_px) = u32::try_from(side) else {
        return Image::default();
    };
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(side_px, side_px);
    let pixels = buffer.make_mut_slice();
    pixels.fill(WHITE);
    for my in 0..modules {
        for mx in 0..modules {
            let (x, y) = (
                i32::try_from(mx).unwrap_or(0),
                i32::try_from(my).unwrap_or(0),
            );
            if !code.get_module(x - BORDER, y - BORDER) {
                continue;
            }
            for row in my * SCALE..(my + 1) * SCALE {
                let start = row * side + mx * SCALE;
                pixels[start..start + SCALE].fill(INK);
            }
        }
    }
    Image::from_rgba8(buffer)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_link_makes_a_square_image() {
        let image = super::image("https://sluicedrop.com/r#sluice1abc");
        let size = image.size();
        assert!(size.width > 0);
        assert_eq!(size.width, size.height);
    }
}
