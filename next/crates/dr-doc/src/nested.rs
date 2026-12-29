//! The maps inside a record (an entry's fields, a scale's pins).
//!
//! Such a map is found again under its key after a deletion, with what it
//! held: a deletion only takes the key away. What was deleted must not come
//! back with the next write beside it, so a map that is not there is brought
//! up empty.

use loro::LoroMap;

use crate::error::Result;

pub(crate) trait Nested {
    /// The map under `key`, brought up empty when it is not there.
    fn nested(&self, key: &str) -> Result<LoroMap>;
}

impl Nested for LoroMap {
    fn nested(&self, key: &str) -> Result<LoroMap> {
        let gone = self.get(key).is_none();
        let map = self.ensure_mergeable_map(key)?;
        if gone {
            empty(&map)?;
        }
        Ok(map)
    }
}

/// Takes everything out of `map`, which stays where it is: what another
/// device puts in it at the same time is not hidden with it.
pub(crate) fn empty(map: &LoroMap) -> Result<()> {
    let keys: Vec<String> = map.keys().map(|k| k.to_string()).collect();
    for key in keys {
        map.delete(&key)?;
    }
    Ok(())
}
