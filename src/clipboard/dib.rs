//! The bytes of a `CF_DIB` clipboard image. They are written straight into the memory that the
//! clipboard takes over, so a large screenshot is not held twice.
use crate::capture::Rect;
use windows::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};

const HEADER: usize = std::mem::size_of::<BITMAPINFOHEADER>();

/// A part of a top-down 32-bit BGRA image, to be written as a device-independent bitmap.
pub struct Dib<'a> {
    pixels: &'a [u8],
    stride: usize,
    area: Rect,
}

impl<'a> Dib<'a> {
    /// The pixels of a `width` x `height` image inside `selection`; `None` when there are none
    /// or the buffer is smaller than the image.
    pub fn new(pixels: &'a [u8], width: i32, height: i32, selection: &Rect) -> Option<Self> {
        let area = selection.clamp(width, height);
        let stride = width.max(0) as usize * 4;
        let complete = pixels.len() >= stride * height.max(0) as usize;
        (complete && !area.is_empty()).then_some(Self {
            pixels,
            stride,
            area,
        })
    }

    fn row_bytes(&self) -> usize {
        self.area.width() as usize * 4
    }

    /// The size of the header and the pixels together.
    pub fn byte_len(&self) -> usize {
        HEADER + self.row_bytes() * self.area.height() as usize
    }

    /// Writes the bitmap to `target`, which is [`Self::byte_len`] bytes long. The rows go from
    /// bottom to top, which every program reads, and every pixel is opaque.
    pub fn write_to(&self, target: &mut [u8]) {
        let (header, rows) = target.split_at_mut(HEADER);
        let info = BITMAPINFOHEADER {
            biSize: HEADER as u32,
            biWidth: self.area.width(),
            biHeight: self.area.height(),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: rows.len() as u32,
            ..Default::default()
        };
        header.copy_from_slice(unsafe {
            std::slice::from_raw_parts(std::ptr::from_ref(&info).cast::<u8>(), HEADER)
        });
        let left = self.area.left as usize * 4;
        for (row, y) in rows
            .chunks_exact_mut(self.row_bytes())
            .zip((self.area.top..self.area.bottom).rev())
        {
            let start = y as usize * self.stride + left;
            row.copy_from_slice(&self.pixels[start..start + row.len()]);
            for pixel in row.as_chunks_mut::<4>().0 {
                pixel[3] = 255;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 4 x 3 image whose pixel at (x, y) is `[x, y, 9, 0]`.
    fn image() -> Vec<u8> {
        (0..3u8)
            .flat_map(|y| (0..4u8).flat_map(move |x| [x, y, 9, 0]))
            .collect()
    }

    fn written(selection: Rect) -> Vec<u8> {
        let pixels = image();
        let dib = Dib::new(&pixels, 4, 3, &selection).expect("pixels to copy");
        let mut bytes = vec![0xAA; dib.byte_len()];
        dib.write_to(&mut bytes);
        bytes
    }

    #[test]
    fn the_selected_pixels_are_stored_bottom_row_first_and_opaque() {
        let bytes = written(Rect::new(1, 1, 3, 3));
        assert_eq!(
            bytes[40..],
            [
                1, 2, 9, 255, 2, 2, 9, 255, // the bottom row, y = 2
                1, 1, 9, 255, 2, 1, 9, 255, // the row above it
            ]
        );
    }

    #[test]
    fn the_header_describes_a_bottom_up_32_bit_image() {
        let bytes = written(Rect::new(0, 0, 4, 2));
        let long = |at: usize| i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let short = |at: usize| u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap());
        assert_eq!(long(0), 40, "header size");
        assert_eq!((long(4), long(8)), (4, 2), "positive height: bottom-up");
        assert_eq!((short(12), short(14)), (1, 32), "planes and bits per pixel");
        assert_eq!(long(16), 0, "uncompressed");
        assert_eq!(long(20), 4 * 2 * 4, "pixel bytes");
        assert_eq!(bytes.len(), 40 + 4 * 2 * 4);
    }

    #[test]
    fn a_selection_beyond_the_image_is_cut_to_it() {
        assert_eq!(
            written(Rect::new(-5, -5, 100, 100)),
            written(Rect::new(0, 0, 4, 3))
        );
    }

    #[test]
    fn nothing_to_copy_is_no_bitmap() {
        let pixels = image();
        let everything = Rect::new(0, 0, 4, 3);
        assert!(Dib::new(&pixels, 4, 3, &Rect::new(2, 2, 2, 3)).is_none());
        assert!(Dib::new(&pixels, 4, 3, &Rect::new(5, 0, 9, 3)).is_none());
        assert!(Dib::new(&pixels, 0, 3, &everything).is_none());
        assert!(Dib::new(&pixels, 4, -3, &everything).is_none());
        // One byte short of the image it claims to be.
        assert!(Dib::new(&pixels[1..], 4, 3, &everything).is_none());
    }
}
