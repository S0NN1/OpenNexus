//! iCUE's slot geometry (docs/protocol.md section 6).

pub const SLOT_WIDTH: u32 = 100;
pub const SLOT_SPACING: u32 = 8;
pub const SLOTS: u8 = 6;
pub const SLOT_PITCH: u32 = SLOT_WIDTH + SLOT_SPACING;

pub const fn slot_x(slot: u8) -> u32 {
    slot as u32 * SLOT_PITCH
}

pub const fn span_width(n: u8) -> u32 {
    let n = if n == 0 { 1 } else { n } as u32;
    SLOT_WIDTH * n + SLOT_SPACING * (n - 1)
}

/// Unlike [`hit`], a gap counts as the slot to its left.
pub fn slot_at(x: u32) -> u8 {
    ((x / SLOT_PITCH) as u8).min(SLOTS - 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Placement {
    pub index: usize,
    pub slot: u8,
    pub slots: u8,
    pub x0: u32,
    /// Exclusive.
    pub x1: u32,
}

impl Placement {
    pub fn width(&self) -> u32 {
        self.x1 - self.x0
    }

    pub fn contains(&self, x: u32) -> bool {
        (self.x0..self.x1).contains(&x)
    }
}

/// Sizes are clamped to the space left; elements that no longer fit are dropped.
pub fn place(sizes: impl IntoIterator<Item = u8>) -> Vec<Placement> {
    place_at(sizes.into_iter().map(|s| (None, s)))
}

/// Like [`place`], with an optional start slot each. One that is already taken falls back to
/// the next free slot.
pub fn place_at(items: impl IntoIterator<Item = (Option<u8>, u8)>) -> Vec<Placement> {
    let mut out = Vec::new();
    let mut slot = 0u8;
    for (index, (want, size)) in items.into_iter().enumerate() {
        if let Some(w) = want {
            slot = slot.max(w.min(SLOTS));
        }
        if slot >= SLOTS {
            break;
        }
        let n = size.clamp(1, SLOTS - slot);
        let x0 = slot_x(slot);
        let x1 = x0 + span_width(n);
        out.push(Placement {
            index,
            slot,
            slots: n,
            x0,
            x1,
        });
        slot += n;
    }
    out
}

pub fn hit(placements: &[Placement], x: u32) -> Option<&Placement> {
    placements.iter().find(|p| p.contains(x))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_icue_geometry() {
        let p = place([1, 1, 1, 1, 2]);
        let spans: Vec<_> = p.iter().map(|p| (p.x0, p.x1)).collect();
        assert_eq!(spans, [(0, 100), (108, 208), (216, 316), (324, 424), (432, 640)]);
        assert_eq!(place([6])[0].x1, 640);
    }

    #[test]
    fn clamps_and_drops_overflow() {
        let p = place([4, 4, 1]);
        assert_eq!(p.len(), 2);
        assert_eq!((p[1].slot, p[1].slots), (4, 2));
        assert!(place([0])[0].slots == 1);
    }

    #[test]
    fn explicit_slots_leave_gaps() {
        let p = place_at([(None, 1), (None, 1), (None, 1), (Some(4), 2)]);
        assert_eq!(
            p.iter().map(|p| (p.slot, p.slots)).collect::<Vec<_>>(),
            [(0, 1), (1, 1), (2, 1), (4, 2)]
        );
        let p = place_at([(None, 3), (Some(1), 1)]);
        assert_eq!((p[1].slot, p[1].slots), (3, 1));
    }

    #[test]
    fn gaps_hit_nothing() {
        let p = place([1, 1]);
        assert_eq!(hit(&p, 50).map(|p| p.index), Some(0));
        assert!(hit(&p, 104).is_none());
        assert_eq!(hit(&p, 108).map(|p| p.index), Some(1));
    }

    #[test]
    fn geometry_helpers() {
        assert_eq!((slot_x(0), slot_x(5)), (0, 540));
        assert_eq!((span_width(1), span_width(2), span_width(6)), (100, 208, 640));
        assert_eq!(span_width(0), 100, "a zero size counts as one slot");
        assert_eq!(
            (slot_at(0), slot_at(99), slot_at(104), slot_at(108)),
            (0, 0, 0, 1)
        );
        assert_eq!(slot_at(10_000), 5, "clamped to the last slot");
    }
}
