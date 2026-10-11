//! What a screen capture asks of a backend, and writing pixels into a
//! client's shm buffer.

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_shm::Format;
use smithay::utils::{Physical, Rectangle};
use smithay::wayland::shm::{BufferData, with_buffer_contents_mut};

/// Where captured pixels go.
#[derive(Debug)]
pub(crate) enum CaptureTarget {
    /// A `wl_shm` buffer in `Xrgb8888` or `Argb8888`, the region's size.
    Shm(WlBuffer),
    Dmabuf(Dmabuf),
}

/// One capture of an output's frame.
#[derive(Debug)]
pub(crate) struct Capture {
    /// The part of the output, in its pixels.
    pub(crate) region: Rectangle<i32, Physical>,
    pub(crate) target: CaptureTarget,
    /// Whether the cursor is in the picture.
    pub(crate) cursor: bool,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum CaptureError {
    #[error("this backend cannot capture")]
    Unsupported,
    #[error("the buffer is not a shm buffer of the right size and format")]
    Buffer,
    #[error("{0}")]
    Renderer(String),
}

/// The shm formats captures accept; the first is the one offered.
pub(crate) const SHM_FORMATS: [Format; 2] = [Format::Xrgb8888, Format::Argb8888];

/// Copies `rows` (`width × 4` bytes each, top first, in the buffer's
/// format) into `buffer`, honouring its stride.
pub(crate) fn write_shm(
    buffer: &WlBuffer,
    width: usize,
    rows: impl Iterator<Item = Vec<u8>>,
) -> Result<(), CaptureError> {
    let rows: Vec<Vec<u8>> = rows.collect();
    with_buffer_contents_mut(buffer, |ptr, len, data| {
        let offsets = row_offsets(data, width, rows.len(), len).ok_or(CaptureError::Buffer)?;
        for (row, offset) in rows.iter().zip(offsets) {
            let n = row.len().min(width * 4);
            // SAFETY: `row_offsets` keeps every write inside the pool's
            // `len` bytes, which Smithay maps for the duration of this
            // closure; the source is our own buffer, so they never
            // overlap. The client may write the same memory meanwhile,
            // which only garbles its own picture.
            #[allow(unsafe_code)]
            unsafe {
                std::ptr::copy_nonoverlapping(row.as_ptr(), ptr.add(offset), n);
            }
        }
        Ok(())
    })
    .map_err(|_| CaptureError::Buffer)?
}

/// Where each of `height` rows of `width` pixels starts in a pool of
/// `len` bytes; `None` when the buffer is too small for them.
fn row_offsets(data: BufferData, width: usize, height: usize, len: usize) -> Option<Vec<usize>> {
    let offset = usize::try_from(data.offset).ok()?;
    let stride = usize::try_from(data.stride).ok()?;
    let buffer_height = usize::try_from(data.height).ok()?;
    let buffer_width = usize::try_from(data.width).ok()?;
    if buffer_width < width || buffer_height < height || stride < width * 4 {
        return None;
    }
    let offsets: Vec<usize> = (0..height).map(|row| offset + row * stride).collect();
    let last = offsets.last().map_or(0, |start| start + width * 4);
    (last <= len).then_some(offsets)
}

/// A `width × 4` byte row of `[b, g, r, a]` pixels: `Xrgb8888` and
/// `Argb8888` in memory, little endian.
pub(crate) fn solid_row(width: usize, [r, g, b]: [u8; 3]) -> Vec<u8> {
    [b, g, r, 0xff].repeat(width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(width: i32, height: i32, stride: i32, offset: i32) -> BufferData {
        BufferData {
            offset,
            width,
            height,
            stride,
            format: Format::Xrgb8888,
        }
    }

    #[test]
    fn rows_stay_inside_the_pool() {
        assert_eq!(
            row_offsets(data(2, 2, 12, 4), 2, 2, 4 + 12 + 8),
            Some(vec![4, 16])
        );
        assert_eq!(
            row_offsets(data(2, 2, 12, 4), 2, 2, 23),
            None,
            "pool too small"
        );
        assert_eq!(
            row_offsets(data(2, 2, 4, 0), 2, 2, 64),
            None,
            "stride too small"
        );
        assert_eq!(
            row_offsets(data(1, 2, 8, 0), 2, 2, 64),
            None,
            "buffer too narrow"
        );
    }

    #[test]
    fn solid_rows_are_bgra() {
        assert_eq!(solid_row(2, [1, 2, 3]), [3, 2, 1, 255, 3, 2, 1, 255]);
    }
}
