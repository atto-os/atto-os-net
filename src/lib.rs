//! `attos-net` — tenant frame networking foundation for the Atto OS.
//!
//! Three building blocks, all bounded and dependency-free:
//!
//! - **Frame ring** — a bounded per-tenant FIFO of frames. A full ring
//!   rejects on send (reject, never wrap); a drained ring reports
//!   `Empty` on receive.
//! - **MTU validation** — a frame longer than the tenant MTU is
//!   rejected at send time.
//! - **Checksum** — Fletcher-16 over frame bytes, golden values pinned
//!   by tests.

/// Largest frame payload in bytes.
pub const MAX_MTU: usize = 1500;

/// A frame with a `len`-byte used prefix of `payload`.
#[derive(Debug, Clone)]
pub struct Frame<const N: usize> {
    pub payload: [u8; N],
    pub len: usize,
}

impl<const N: usize> Frame<N> {
    /// Build a frame from a byte slice, rejecting anything longer than N.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > N {
            return None;
        }
        let mut payload = [0u8; N];
        payload[..bytes.len()].copy_from_slice(bytes);
        Some(Self {
            payload,
            len: bytes.len(),
        })
    }

    /// The used bytes of the payload.
    pub fn as_slice(&self) -> &[u8] {
        &self.payload[..self.len]
    }
}

/// Fletcher-16 checksum (mod-255 pair-sum variant). Empty input -> 0.
pub fn fletcher16(bytes: &[u8]) -> u16 {
    let mut c1: u16 = 0;
    let mut c2: u16 = 0;
    for &b in bytes {
        c1 += b as u16;
        if c1 >= 255 {
            c1 -= 255;
        }
        c2 += c1;
        if c2 >= 255 {
            c2 -= 255;
        }
    }
    (c2 << 8) | c1
}

/// Why a send was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendError {
    /// The ring is full — reject, never wrap.
    Full,
    /// The frame exceeds the tenant MTU.
    OverMtu,
}

/// Why a receive found nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecvError {
    Empty,
}

/// A bounded FIFO ring of frames for one tenant, with an MTU bound.
#[derive(Debug)]
pub struct FrameRing<const N: usize> {
    slots: [Option<Frame<N>>; CAP],
    head: usize,
    tail: usize,
    count: usize,
    mtu: usize,
}

/// Ring capacity: number of frame slots per tenant.
pub const CAP: usize = 8;

impl<const N: usize> FrameRing<N> {
    /// An empty ring for `tenant_id` allowing frames up to `mtu` bytes.
    /// `mtu` must be within `[1, MAX_MTU]`.
    pub fn new(mtu: usize) -> Option<Self> {
        if mtu < 1 || mtu > MAX_MTU {
            return None;
        }
        Some(Self {
            slots: Default::default(),
            head: 0,
            tail: 0,
            count: 0,
            mtu,
        })
    }

    /// The tenant MTU.
    pub fn mtu(&self) -> usize {
        self.mtu
    }

    /// Frames currently queued.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Whether the ring is empty.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Whether the ring is full.
    pub fn is_full(&self) -> bool {
        self.count == CAP
    }

    /// Enqueue a frame. Rejects `Full` when the ring is full and
    /// `OverMtu` when the frame is longer than the tenant MTU.
    pub fn send(&mut self, f: &Frame<N>) -> Result<(), SendError> {
        if self.count >= CAP {
            return Err(SendError::Full);
        }
        if f.len > self.mtu {
            return Err(SendError::OverMtu);
        }
        self.slots[self.tail] = Some(f.clone());
        self.tail = (self.tail + 1) % CAP;
        self.count += 1;
        Ok(())
    }

    /// Dequeue the oldest frame. `Empty` when nothing is queued.
    pub fn recv(&mut self) -> Result<Frame<N>, RecvError> {
        if self.count == 0 {
            return Err(RecvError::Empty);
        }
        match self.slots[self.head].take() {
            Some(f) => {
                self.head = (self.head + 1) % CAP;
                self.count -= 1;
                Ok(f)
            }
            None => unreachable!("count tracks occupancy"),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_rejects_oversize_input() {
        let f = Frame::<4>::new(&[1, 2, 3, 4]);
        assert!(f.is_some());
        assert_eq!(f.unwrap().len, 4);
        // One byte too long: rejected, not truncated.
        assert!(Frame::<4>::new(&[1, 2, 3, 4, 5]).is_none());
    }

    #[test]
    fn fletcher16_golden_values() {
        // Classic golden vectors for the mod-255 variant.
        assert_eq!(fletcher16(b""), 0);
        assert_eq!(fletcher16(b"a"), 0x6161);
        // "abc": c1 folds to 39 (294-255); c2 = 97+195+39 = 331 -> 76.
        assert_eq!(fletcher16(b"abc"), 0x4c27);
        // Fold boundary: c1 wraps 255->0, but c2 keeps the 254 already
        // accumulated -> (254<<8)|0.
        assert_eq!(fletcher16(&[254u8, 1]), 0xfe00);
    }

    #[test]
    fn mtu_bounds_fail_closed() {
        // MTU must be in [1, MAX_MTU]; 0 and MAX+1 are rejected.
        assert!(FrameRing::<16>::new(0).is_none());
        assert!(FrameRing::<16>::new(MAX_MTU + 1).is_none());
        assert!(FrameRing::<16>::new(1).is_some());
        assert!(FrameRing::<16>::new(MAX_MTU).is_some());
    }

    #[test]
    fn ring_is_bounded_fifo_reject_not_wrap() {
        let mut ring = FrameRing::<8>::new(8).unwrap();
        let f1 = Frame::new(b"one").unwrap();
        let f2 = Frame::new(b"two").unwrap();
        assert_eq!(ring.send(&f1), Ok(()));
        assert_eq!(ring.send(&f2), Ok(()));
        assert_eq!(ring.len(), 2);

        // Fill to capacity, then the next send rejects (never wraps).
        for _ in 2..CAP {
            ring.send(&f1).unwrap();
        }
        assert!(ring.is_full());
        assert_eq!(ring.send(&f2), Err(SendError::Full));
        assert_eq!(ring.len(), CAP);

        // FIFO order preserved on drain.
        assert_eq!(ring.recv().unwrap().as_slice(), b"one");
        assert_eq!(ring.recv().unwrap().as_slice(), b"two");
        for _ in 2..CAP {
            ring.recv().unwrap();
        }
        assert!(ring.is_empty());
        assert!(matches!(ring.recv(), Err(RecvError::Empty)));
    }

    #[test]
    fn ring_enforces_mtu_at_send() {
        let mut ring = FrameRing::<16>::new(4).unwrap();
        let small = Frame::new(b"abcd").unwrap(); // len == mtu: allowed
        let big = Frame::new(b"abcde").unwrap(); // len == mtu+1: rejected
        assert_eq!(ring.send(&small), Ok(()));
        assert_eq!(ring.send(&big), Err(SendError::OverMtu));
        assert_eq!(ring.len(), 1);
    }

    #[test]
    fn rings_are_isolated_per_tenant() {
        let mut a = FrameRing::<8>::new(8).unwrap();
        let mut b = FrameRing::<8>::new(8).unwrap();
        a.send(&Frame::new(b"x").unwrap()).unwrap();
        assert_eq!(b.len(), 0);
        assert!(matches!(b.recv(), Err(RecvError::Empty)));
    }
}
