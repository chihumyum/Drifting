//! Hosted's storage quota, asked before the author adds an asset: the
//! library's [`dr_store::asset::AssetGate`] while it syncs with Hosted
//! (2026-12-17 作者定, 0.1's `assertHostedQuotaAllows`).
//!
//! The service refuses objects only at its hard limit, and one refused
//! object holds back every later change, so the quota speaks when the asset
//! comes in: what Hosted stores, plus what waits to upload, plus the new
//! asset must stay within the quota. A book kept on this device uploads
//! nothing and is not asked. Usage that cannot be read (offline, the service
//! down) lets the asset in; the service's hard limit stays the backstop.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dr_store::asset::AssetGate;
use dr_store::{Library, StoreError};

use crate::protocol::{HostedUsage, SyncError, SyncHttpClient};

/// How long a usage reading answers before it is asked again (0.1's
/// `USAGE_MAX_AGE_MS`).
pub const USAGE_MAX_AGE: Duration = Duration::from_secs(60);

/// Told the bytes used (stored plus waiting) and the quota when an asset is
/// turned away.
pub type AssetRefusedCallback = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// One connected account's quota check.
pub struct QuotaGate {
    client: SyncHttpClient,
    access_token: Mutex<String>,
    reading: Mutex<Option<(Instant, HostedUsage)>>,
}

impl QuotaGate {
    pub fn new(base_url: &str, access_token: &str) -> Result<Self, SyncError> {
        Ok(Self {
            client: SyncHttpClient::new(base_url)?,
            access_token: Mutex::new(access_token.to_owned()),
            reading: Mutex::new(None),
        })
    }

    /// The same account's renewed token.
    pub fn set_access_token(&self, access_token: &str) {
        access_token.clone_into(&mut self.access_token.lock().unwrap_or_else(|e| e.into_inner()));
    }

    /// Hosted's usage: a reading younger than [`USAGE_MAX_AGE`], else asked
    /// anew; a failed request falls back to the last reading, or `None`.
    fn usage(&self) -> Option<HostedUsage> {
        let cached = *self.reading.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, usage)) = cached
            && at.elapsed() <= USAGE_MAX_AGE
        {
            return Some(usage);
        }
        let token = self
            .access_token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        match self.client.fetch_usage(&token) {
            Ok(usage) => {
                *self.reading.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((Instant::now(), usage));
                Some(usage)
            }
            Err(e) => {
                log::warn!("sync: Hosted usage could not be read: {e}");
                cached.map(|(_, usage)| usage)
            }
        }
    }

    /// Whether `bytes` more of `book_id` fit in Hosted's quota.
    pub fn check(&self, library: &Library, book_id: &str, bytes: u64) -> dr_store::Result<()> {
        if library.local_book(book_id)?.is_some() {
            return Ok(());
        }
        let Some(usage) = self.usage() else {
            return Ok(());
        };
        let pending: u64 = library
            .assets_pending_upload()?
            .iter()
            .map(|a| a.size)
            .sum();
        let used = usage.used_bytes.saturating_add(pending);
        if used.saturating_add(bytes) > usage.quota_bytes {
            return Err(StoreError::QuotaExceeded {
                used,
                quota: usage.quota_bytes,
            });
        }
        Ok(())
    }

    /// The library's gate: [`Self::check`], telling `on_refused` when an
    /// asset is turned away.
    pub fn gate(self: &Arc<Self>, on_refused: Option<AssetRefusedCallback>) -> AssetGate {
        let gate = Arc::clone(self);
        Arc::new(move |library: &Library, book_id: &str, bytes: u64| {
            let checked = gate.check(library, book_id, bytes);
            if let (Err(StoreError::QuotaExceeded { used, quota }), Some(cb)) =
                (&checked, on_refused.as_ref())
            {
                cb(*used, *quota);
            }
            checked
        })
    }
}
