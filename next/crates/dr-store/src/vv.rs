//! Version vectors as the sync service sees them: one canonical encoding,
//! and the few operations both sides need.
//!
//! Loro's own `VersionVector::encode` writes the entries in hash-table order,
//! so two equal vectors encode to different bytes (measured: one in five to
//! one in twenty). The service compares vectors as bytes and implements this
//! format itself; `docs/rust-rewrite/version-vector-format.md` specifies it
//! and `tests/fixtures/vv-vectors.json` holds the shared test vectors.
//!
//! ```text
//! u32 LE   number of entries
//! per entry, strictly ascending by unsigned peer id:
//!   u64 LE   peer id
//!   i32 LE   counter: operations 0..counter of that peer are included; > 0
//! ```

use loro::{PeerID, VersionVector};

use crate::error::{Result, StoreError};

const COUNT_BYTES: usize = 4;
const ENTRY_BYTES: usize = 12;

/// The operations `from..to` of one peer, which one vector has and another
/// lacks ([`gaps`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    pub peer: PeerID,
    pub from: i32,
    pub to: i32,
}

fn end(vv: &VersionVector, peer: PeerID) -> i32 {
    vv.get(&peer).copied().unwrap_or(0).max(0)
}

/// The entries that say something (a peer at 0 has no operations), by peer.
fn entries(vv: &VersionVector) -> Vec<(PeerID, i32)> {
    let mut out: Vec<(PeerID, i32)> = vv
        .iter()
        .map(|(peer, counter)| (*peer, *counter))
        .filter(|(_, counter)| *counter > 0)
        .collect();
    out.sort_unstable_by_key(|(peer, _)| *peer);
    out
}

/// The canonical bytes of `vv`: equal vectors give equal bytes.
pub fn encode(vv: &VersionVector) -> Vec<u8> {
    let entries = entries(vv);
    let mut out = Vec::with_capacity(COUNT_BYTES + entries.len() * ENTRY_BYTES);
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for (peer, counter) in entries {
        out.extend_from_slice(&peer.to_le_bytes());
        out.extend_from_slice(&counter.to_le_bytes());
    }
    out
}

/// Read canonical bytes. Anything [`encode`] would not have written is
/// refused: a wrong length, peers out of order or repeated, a counter that
/// is not positive.
pub fn decode(bytes: &[u8]) -> Result<VersionVector> {
    let bad = |why: &str| StoreError::invalid("version vector", why);
    let Some((count, rest)) = bytes.split_first_chunk::<COUNT_BYTES>() else {
        return Err(bad("shorter than its entry count"));
    };
    let count = u32::from_le_bytes(*count) as usize;
    let (records, tail) = rest.as_chunks::<ENTRY_BYTES>();
    if records.len() != count || !tail.is_empty() {
        return Err(bad("its length does not match its entry count"));
    }
    let mut vv = VersionVector::new();
    let mut previous: Option<PeerID> = None;
    for record in records {
        let (peer, counter) = record.split_at(8);
        let peer = u64::from_le_bytes(peer.try_into().expect("eight bytes"));
        let counter = i32::from_le_bytes(counter.try_into().expect("four bytes"));
        if previous.is_some_and(|p| p >= peer) {
            return Err(bad("peers are not strictly ascending"));
        }
        if counter <= 0 {
            return Err(bad("a counter is not positive"));
        }
        previous = Some(peer);
        vv.insert(peer, counter);
    }
    Ok(vv)
}

/// Everything either vector has.
pub fn union(a: &VersionVector, b: &VersionVector) -> VersionVector {
    let mut out = VersionVector::new();
    for (peer, counter) in entries(a).into_iter().chain(entries(b)) {
        let counter = end(&out, peer).max(counter);
        out.insert(peer, counter);
    }
    out
}

/// Whether `a` has every operation `b` has.
pub fn covers(a: &VersionVector, b: &VersionVector) -> bool {
    b.iter().all(|(peer, counter)| end(a, *peer) >= *counter)
}

/// The operations of `want` that `have` lacks, by peer. Empty exactly when
/// `have` covers `want`.
pub fn gaps(have: &VersionVector, want: &VersionVector) -> Vec<Gap> {
    entries(want)
        .into_iter()
        .map(|(peer, to)| Gap {
            peer,
            from: end(have, peer),
            to,
        })
        .filter(|gap| gap.from < gap.to)
        .collect()
}
