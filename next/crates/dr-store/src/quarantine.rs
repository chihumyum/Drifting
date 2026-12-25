//! Sync records this device could not use, set aside so they hold up
//! nothing else.

use loro::LoroError;

use crate::error::StoreError;

/// Why a sync record is set aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum QuarantineReason {
    /// Its bytes are not what they should be: the hash is wrong, they do not
    /// decompress, or Loro cannot read them.
    Damaged,
    /// It builds on operations this device does not have, or the service no
    /// longer has its bytes.
    MissingBase,
    /// Of a type, format or encoding this version does not know. Worth
    /// another try with another version.
    Unsupported,
    /// It contradicts what this device knows the document to be.
    Identity,
}

impl QuarantineReason {
    pub const ALL: [Self; 4] = [
        Self::Damaged,
        Self::MissingBase,
        Self::Unsupported,
        Self::Identity,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Damaged => "damaged",
            Self::MissingBase => "missing-base",
            Self::Unsupported => "unsupported",
            Self::Identity => "identity",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }

    /// The class of an error an update was refused with. What Loro cannot
    /// read is damaged, unless it says a later version wrote it. What reads
    /// fine and an import guard turns away is a kind of content this version
    /// does not take; asking for the same bytes again would not help.
    pub fn of(error: &StoreError) -> Self {
        match error {
            StoreError::Loro(
                LoroError::IncompatibleFutureEncodingError(_)
                | LoroError::ImportUnsupportedEncodingMode,
            ) => Self::Unsupported,
            StoreError::Loro(_) => Self::Damaged,
            StoreError::MissingDependencies(_) => Self::MissingBase,
            StoreError::OtherDocument(_) => Self::Identity,
            _ => Self::Unsupported,
        }
    }
}
