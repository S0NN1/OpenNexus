//! Drag-and-drop rules for the strip editor. New elements shrink to the room they find; moved
//! ones keep their size and swap only with an element of the same size.

use opennexus_core::Placement;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    /// A widget comes in at its minimum width.
    New { size: u8 },
    /// Grabbed `grab` slots from its start.
    Move { index: usize, grab: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Drop {
    Place { slot: u8, size: u8 },
    Replace { slot: u8, size: u8 },
    Move { from: u8, to: u8, size: u8 },
    Swap { a: u8, b: u8, size: u8 },
}

impl Drop {
    /// (first slot, width).
    pub fn target(self) -> (u8, u8) {
        match self {
            Drop::Place { slot, size } | Drop::Replace { slot, size } => (slot, size),
            Drop::Move { to, size, .. } => (to, size),
            Drop::Swap { b, size, .. } => (b, size),
        }
    }
}

fn owner(placements: &[Placement], slot: u8, ignore: Option<usize>) -> Option<&Placement> {
    placements
        .iter()
        .find(|p| Some(p.index) != ignore && (p.slot..p.slot + p.slots).contains(&slot))
}

fn free_run(placements: &[Placement], slot: u8, ignore: Option<usize>) -> u8 {
    (slot..6)
        .take_while(|&s| owner(placements, s, ignore).is_none())
        .count() as u8
}

pub fn plan(placements: &[Placement], item: Item, hover: u8) -> Option<Drop> {
    let hover = hover.min(5);
    match item {
        Item::New { size } => match owner(placements, hover, None) {
            None => Some(Drop::Place {
                slot: hover,
                size: size.clamp(1, free_run(placements, hover, None)),
            }),
            Some(other) => Some(Drop::Replace {
                slot: other.slot,
                size: size.clamp(1, free_run(placements, other.slot, Some(other.index))),
            }),
        },
        Item::Move { index, grab } => {
            let me = placements.iter().find(|p| p.index == index)?;
            let size = me.slots;
            let to = hover.saturating_sub(grab).min(6 - size);
            if free_run(placements, to, Some(index)) >= size {
                return (to != me.slot).then_some(Drop::Move {
                    from: me.slot,
                    to,
                    size,
                });
            }
            match owner(placements, hover, Some(index)) {
                Some(other) if other.slots == size => Some(Drop::Swap {
                    a: me.slot,
                    b: other.slot,
                    size,
                }),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(index: usize, slot: u8, slots: u8) -> Placement {
        use opennexus_core::layout::{slot_x, span_width};
        Placement {
            index,
            slot,
            slots,
            x0: slot_x(slot),
            x1: slot_x(slot) + span_width(slots),
        }
    }

    // Strip: [A A][ ][B][ ][ ]  (A = 2 slots at 0, B = 1 slot at 3)
    fn strip() -> Vec<Placement> {
        vec![p(0, 0, 2), p(1, 3, 1)]
    }

    #[test]
    fn new_items_fill_free_slots_and_shrink_to_fit() {
        let s = strip();
        assert_eq!(
            plan(&s, Item::New { size: 1 }, 2),
            Some(Drop::Place { slot: 2, size: 1 })
        );
        assert_eq!(
            plan(&s, Item::New { size: 3 }, 2),
            Some(Drop::Place { slot: 2, size: 1 })
        );
        assert_eq!(
            plan(&s, Item::New { size: 2 }, 4),
            Some(Drop::Place { slot: 4, size: 2 })
        );
    }

    #[test]
    fn new_items_replace_the_element_under_the_pointer() {
        let s = strip();
        assert_eq!(
            plan(&s, Item::New { size: 1 }, 1),
            Some(Drop::Replace { slot: 0, size: 1 })
        );
        assert_eq!(
            plan(&s, Item::New { size: 2 }, 1),
            Some(Drop::Replace { slot: 0, size: 2 })
        );
        assert_eq!(
            plan(&s, Item::New { size: 3 }, 3),
            Some(Drop::Replace { slot: 3, size: 3 })
        );
        // A's two cells and the free one after it: 4 slots shrink to 3.
        assert_eq!(
            plan(&s, Item::New { size: 4 }, 0),
            Some(Drop::Replace { slot: 0, size: 3 })
        );
    }

    #[test]
    fn moves_keep_size_and_grab_offset() {
        let s = strip();
        assert_eq!(
            plan(&s, Item::Move { index: 0, grab: 1 }, 5),
            Some(Drop::Move {
                from: 0,
                to: 4,
                size: 2
            })
        );
        assert_eq!(
            plan(&s, Item::Move { index: 0, grab: 0 }, 1),
            Some(Drop::Move {
                from: 0,
                to: 1,
                size: 2
            })
        );
        assert_eq!(plan(&s, Item::Move { index: 0, grab: 0 }, 0), None);
        assert_eq!(
            plan(&s, Item::Move { index: 1, grab: 0 }, 2),
            Some(Drop::Move {
                from: 3,
                to: 2,
                size: 1
            })
        );
    }

    #[test]
    fn same_size_elements_swap_and_others_refuse() {
        let s = vec![p(0, 0, 1), p(1, 1, 1), p(2, 2, 3)];
        assert_eq!(
            plan(&s, Item::Move { index: 0, grab: 0 }, 1),
            Some(Drop::Swap { a: 0, b: 1, size: 1 })
        );
        assert_eq!(plan(&s, Item::Move { index: 0, grab: 0 }, 3), None);
    }
}
