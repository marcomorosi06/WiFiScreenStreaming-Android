// The geometry of the commands on T (section 33.3 of the
// specification): the rectangle of the video is
// the smallest one that holds every shared monitor, in logical pixels; a
// value of MOUSE_ABS from 0 to 65535 becomes the pixel round(value x (side -
// 1) / 65535) of that rectangle; the rectangles of the monitors are half
// open, so a pixel is in at most one, and a pixel in none goes to the
// nearest point of the nearest monitor (squared distance, and among equals
// the first monitor in the order of the positions, top to bottom and then
// left to right). The point goes to the RemoteDesktop stream of its
// monitor at the coordinates of the pixel minus the position of the monitor.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The rectangle of the video, the monitors, and where a command points.

use alloc::vec::Vec;

use crate::Error;

/// A shared monitor, in logical pixels of the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monitor {
    /// The stream of the `RemoteDesktop` session for this monitor (an id of
    /// the application).
    pub stream: u32,
    /// Left side.
    pub x: i32,
    /// Top side.
    pub y: i32,
    /// Width, at least 1.
    pub w: u32,
    /// Height, at least 1.
    pub h: u32,
}

/// Where a command points: a stream and its logical coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    /// The stream of the monitor.
    pub stream: u32,
    /// Horizontal, from the left side of the monitor.
    pub x: u32,
    /// Vertical, from the top side of the monitor.
    pub y: u32,
}

/// The monitors of the video of an epoch, and their rectangle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// In the order of their positions: top to bottom, then left to right.
    monitors: Vec<Monitor>,
    ox: i64,
    oy: i64,
    w: u32,
    h: u32,
}

fn end(a: i32, len: u32) -> i64 {
    i64::from(a) + i64::from(len)
}

impl Layout {
    /// The layout of these monitors. [`Error::Format`] without monitors,
    /// with a side of 0, with two monitors that overlap, or with a rectangle
    /// wider or taller than 65536 pixels.
    pub fn new(monitors: &[Monitor]) -> Result<Self, Error> {
        if monitors.is_empty() {
            return Err(Error::Format(wfss_wire::WireError::Length));
        }
        let mut m: Vec<Monitor> = monitors.to_vec();
        m.sort_by_key(|a| (a.y, a.x));
        for (i, a) in m.iter().enumerate() {
            if a.w == 0 || a.h == 0 {
                return Err(Error::Format(wfss_wire::WireError::Range));
            }
            for b in m.iter().skip(i + 1) {
                let apart = end(a.x, a.w) <= i64::from(b.x)
                    || end(b.x, b.w) <= i64::from(a.x)
                    || end(a.y, a.h) <= i64::from(b.y)
                    || end(b.y, b.h) <= i64::from(a.y);
                if !apart {
                    return Err(Error::Format(wfss_wire::WireError::Range));
                }
            }
        }
        let ox = m.iter().map(|a| i64::from(a.x)).min().unwrap_or(0);
        let oy = m.iter().map(|a| i64::from(a.y)).min().unwrap_or(0);
        let rx = m.iter().map(|a| end(a.x, a.w)).max().unwrap_or(0);
        let ry = m.iter().map(|a| end(a.y, a.h)).max().unwrap_or(0);
        let w = u32::try_from(rx - ox).map_err(|_| Error::Format(wfss_wire::WireError::Range))?;
        let h = u32::try_from(ry - oy).map_err(|_| Error::Format(wfss_wire::WireError::Range))?;
        if w > 65_536 || h > 65_536 {
            return Err(Error::Format(wfss_wire::WireError::Range));
        }
        Ok(Self {
            monitors: m,
            ox,
            oy,
            w,
            h,
        })
    }

    /// The sides of the rectangle.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.w, self.h)
    }

    /// The monitors, in the order of their positions.
    #[must_use]
    pub fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }

    /// The centre of the rectangle, where `MOUSE_REL` starts.
    #[must_use]
    pub fn centre(&self) -> (u32, u32) {
        ((self.w - 1) / 2, (self.h - 1) / 2)
    }

    /// The pixel of the rectangle of a `MOUSE_ABS`.
    #[must_use]
    pub fn pixel(&self, x: u16, y: u16) -> (u32, u32) {
        (scale(x, self.w), scale(y, self.h))
    }

    /// A pixel moved by a `MOUSE_REL`, clamped into the rectangle.
    #[must_use]
    pub fn moved(&self, from: (u32, u32), dx: i16, dy: i16) -> (u32, u32) {
        let clamp = |v: u32, d: i16, side: u32| -> u32 {
            let n = (i64::from(v) + i64::from(d)).clamp(0, i64::from(side) - 1);
            u32::try_from(n).unwrap_or(0)
        };
        (clamp(from.0, dx, self.w), clamp(from.1, dy, self.h))
    }

    /// Where a pixel of the rectangle points; a pixel outside it is taken
    /// at its nearest edge first, so no distance can overflow.
    #[must_use]
    pub fn locate(&self, px: u32, py: u32) -> Option<Point> {
        let ax = self.ox + i64::from(px.min(self.w - 1));
        let ay = self.oy + i64::from(py.min(self.h - 1));
        let mut best: Option<(i64, Point)> = None;
        for m in &self.monitors {
            let cx = ax.clamp(i64::from(m.x), end(m.x, m.w) - 1);
            let cy = ay.clamp(i64::from(m.y), end(m.y, m.h) - 1);
            let d = (cx - ax) * (cx - ax) + (cy - ay) * (cy - ay);
            if best.as_ref().is_none_or(|&(bd, _)| d < bd) {
                let p = Point {
                    stream: m.stream,
                    x: u32::try_from(cx - i64::from(m.x)).ok()?,
                    y: u32::try_from(cy - i64::from(m.y)).ok()?,
                };
                best = Some((d, p));
            }
        }
        best.map(|(_, p)| p)
    }
}

/// round(v x (side - 1) / 65535): 65535 is odd, so there is no half.
fn scale(v: u16, side: u32) -> u32 {
    let n = u64::from(v) * u64::from(side.saturating_sub(1)) + 32_767;
    u32::try_from(n / 65_535).unwrap_or(u32::MAX)
}
