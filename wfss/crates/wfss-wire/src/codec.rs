// Byte reader and writer for the fixed-size formats: big-endian integers,
// fixed arrays, reserved bytes that must be zero. No allocation, no panic.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

use crate::WireError;

/// Reads fields in order from a byte slice.
pub(crate) struct Reader<'a> {
    buf: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(buf: &'a [u8]) -> Self {
        Self { buf }
    }

    pub(crate) fn arr<const N: usize>(&mut self) -> Result<[u8; N], WireError> {
        Ok(*self.arr_ref::<N>()?)
    }

    /// The next `N` bytes in place, without a copy: for fields that hold
    /// secrets, so that no unerased copy is left on the stack.
    pub(crate) fn arr_ref<const N: usize>(&mut self) -> Result<&'a [u8; N], WireError> {
        let (head, tail) = self.buf.split_first_chunk::<N>().ok_or(WireError::Length)?;
        self.buf = tail;
        Ok(head)
    }

    /// Skip `n` bytes that this parser does not read.
    pub(crate) fn skip(&mut self, n: usize) -> Result<(), WireError> {
        self.slice(n).map(|_| ())
    }

    pub(crate) fn slice(&mut self, n: usize) -> Result<&'a [u8], WireError> {
        let (head, tail) = self.buf.split_at_checked(n).ok_or(WireError::Length)?;
        self.buf = tail;
        Ok(head)
    }

    pub(crate) fn u8(&mut self) -> Result<u8, WireError> {
        Ok(u8::from_be_bytes(self.arr::<1>()?))
    }

    pub(crate) fn u16(&mut self) -> Result<u16, WireError> {
        Ok(u16::from_be_bytes(self.arr::<2>()?))
    }

    pub(crate) fn u32(&mut self) -> Result<u32, WireError> {
        Ok(u32::from_be_bytes(self.arr::<4>()?))
    }

    pub(crate) fn u64(&mut self) -> Result<u64, WireError> {
        Ok(u64::from_be_bytes(self.arr::<8>()?))
    }

    /// `n` reserved bytes: all must be zero.
    pub(crate) fn zeros(&mut self, n: usize) -> Result<(), WireError> {
        let s = self.slice(n)?;
        if s.iter().all(|&b| b == 0) {
            Ok(())
        } else {
            Err(WireError::Reserved)
        }
    }

    /// Every byte has been read.
    pub(crate) fn end(&self) -> Result<(), WireError> {
        if self.buf.is_empty() {
            Ok(())
        } else {
            Err(WireError::Length)
        }
    }
}

/// Writes fields in order into a fixed buffer. A write past the end is
/// dropped and remembered; `done` reports it. The serializers write exactly
/// the length of their format, which the round-trip tests and the Kani
/// proofs check.
pub(crate) struct Writer<'a> {
    buf: &'a mut [u8],
    pos: usize,
    ok: bool,
}

impl<'a> Writer<'a> {
    pub(crate) fn new(buf: &'a mut [u8]) -> Self {
        Self {
            buf,
            pos: 0,
            ok: true,
        }
    }

    pub(crate) fn bytes(&mut self, b: &[u8]) {
        let end = self.pos.checked_add(b.len());
        match end.and_then(|e| self.buf.get_mut(self.pos..e)) {
            Some(dst) => {
                dst.copy_from_slice(b);
                self.pos = self.pos.saturating_add(b.len());
            }
            None => self.ok = false,
        }
    }

    pub(crate) fn u8(&mut self, v: u8) {
        self.bytes(&v.to_be_bytes());
    }

    pub(crate) fn u16(&mut self, v: u16) {
        self.bytes(&v.to_be_bytes());
    }

    pub(crate) fn u32(&mut self, v: u32) {
        self.bytes(&v.to_be_bytes());
    }

    pub(crate) fn u64(&mut self, v: u64) {
        self.bytes(&v.to_be_bytes());
    }

    pub(crate) fn zeros(&mut self, n: usize) {
        for _ in 0..n {
            self.u8(0);
        }
    }

    /// True if every write fitted and the buffer is exactly full.
    pub(crate) fn done(&self) -> bool {
        self.ok && self.pos == self.buf.len()
    }
}
