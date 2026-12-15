use crate::{Error, Limits};

/// A borrowed 8-bit grey image: `height` rows of `width` pixels, each row `stride` bytes after the
/// one before it. 0 is black, 255 is white.
#[derive(Debug, Clone, Copy)]
pub struct Luma<'a> {
    data: &'a [u8],
    width: usize,
    height: usize,
    stride: usize,
}

impl<'a> Luma<'a> {
    /// Checks the geometry against the buffer and against `limits`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidImage`] if a side is 0, `stride < width`, or `data` is too short;
    /// [`Error::TooWide`], [`Error::TooTall`] or [`Error::TooManyPixels`] past the limits.
    pub fn new(
        data: &'a [u8],
        width: usize,
        height: usize,
        stride: usize,
        limits: &Limits,
    ) -> Result<Self, Error> {
        if width == 0 || height == 0 || stride < width {
            return Err(Error::InvalidImage);
        }
        if width > limits.max_width {
            return Err(Error::TooWide);
        }
        if height > limits.max_height {
            return Err(Error::TooTall);
        }
        match width.checked_mul(height) {
            Some(n) if n <= limits.max_pixels => {}
            _ => return Err(Error::TooManyPixels),
        }
        let need = stride
            .checked_mul(height - 1)
            .and_then(|n| n.checked_add(width))
            .ok_or(Error::InvalidImage)?;
        if data.len() < need {
            return Err(Error::InvalidImage);
        }
        Ok(Luma {
            data,
            width,
            height,
            stride,
        })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// Row `y`; `y < height`, checked by the caller.
    pub(crate) fn row(&self, y: usize) -> &'a [u8] {
        let start = y * self.stride;
        &self.data[start..start + self.width]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_and_limits() {
        let l = Limits::default();
        let buf = [0u8; 100];
        assert!(Luma::new(&buf, 10, 10, 10, &l).is_ok());
        // The last row needs only `width` bytes, not `stride`.
        assert!(Luma::new(&buf[..96], 6, 10, 10, &l).is_ok());
        assert_eq!(
            Luma::new(&buf[..95], 6, 10, 10, &l).err(),
            Some(Error::InvalidImage)
        );
        assert_eq!(
            Luma::new(&buf, 0, 10, 10, &l).err(),
            Some(Error::InvalidImage)
        );
        assert_eq!(
            Luma::new(&buf, 10, 10, 9, &l).err(),
            Some(Error::InvalidImage)
        );
        let small = Limits {
            max_width: 9,
            max_height: 9,
            max_pixels: 80,
            ..l.clone()
        };
        assert_eq!(
            Luma::new(&buf, 10, 5, 10, &small).err(),
            Some(Error::TooWide)
        );
        assert_eq!(
            Luma::new(&buf, 5, 10, 5, &small).err(),
            Some(Error::TooTall)
        );
        assert_eq!(
            Luma::new(&buf, 9, 9, 9, &small).err(),
            Some(Error::TooManyPixels)
        );
        let huge = Limits {
            max_width: usize::MAX,
            max_height: usize::MAX,
            max_pixels: usize::MAX,
            ..l
        };
        assert_eq!(
            Luma::new(&buf, usize::MAX, 2, usize::MAX, &huge).err(),
            Some(Error::TooManyPixels)
        );
        assert_eq!(
            Luma::new(&buf, 1, usize::MAX, usize::MAX, &huge).err(),
            Some(Error::InvalidImage)
        );
    }
}
