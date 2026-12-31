//! Book order, narrative order and acts.
//!
//! `book_order` and `narrative_order` are authored real coordinates with gaps,
//! as in the old client (`book-node.ts`, `book-act.ts`, `chapter-insert.ts`):
//! new chapters are spaced by [`CHAPTER_ORDER_STRIDE`], a timeline tile is 4
//! units wide, and acts are boundaries on the book-order axis, not member
//! lists. Equal coordinates are ordered by id (UTF-8 bytes), so every device
//! sorts the same way even when two of them inserted into the same gap.

pub use crate::order::cmp_order;

/// Spacing of freshly created chapters and of the spread (打散) command.
pub const CHAPTER_ORDER_STRIDE: f64 = 5.0;

/// An act boundary: its id and `start_order` (`None` is the book-head anchor).
pub trait ActBoundary {
    type Id: Ord;
    fn act_id(&self) -> &Self::Id;
    fn start_order(&self) -> Option<f64>;
}

impl ActBoundary for crate::import_v1::Act {
    type Id = crate::import_v1::ActId;
    fn act_id(&self) -> &Self::Id {
        &self.id
    }
    fn start_order(&self) -> Option<f64> {
        self.start_order
    }
}

fn effective_start<A: ActBoundary>(a: &A) -> f64 {
    a.start_order()
        .filter(|v| !v.is_nan())
        .unwrap_or(f64::NEG_INFINITY)
}

/// Acts in reading order: the head anchor first, then by `start_order`,
/// ties by id.
pub fn sort_acts<A: ActBoundary>(acts: &mut [A]) {
    acts.sort_by(|a, b| {
        effective_start(a)
            .total_cmp(&effective_start(b))
            .then_with(|| a.act_id().cmp(b.act_id()))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_orders_sort_last_ties_by_id() {
        let mut v = vec![
            (None, "a"),
            (Some(5.0), "b"),
            (Some(5.0), "a"),
            (Some(1.0), "z"),
        ];
        v.sort_by(|x, y| cmp_order((x.0, x.1), (y.0, y.1)));
        assert_eq!(
            v,
            vec![
                (Some(1.0), "z"),
                (Some(5.0), "a"),
                (Some(5.0), "b"),
                (None, "a")
            ]
        );
    }
}
