//! Hosted's storage quota, asked before the author adds an asset: the
//! library's [`dr_store::asset::AssetGate`] while it syncs with Hosted
//! (2026-12-17 作者定, 0.1's `assertHostedQuotaAllows`).
//!
//! The service refuses attachments past the quota, and the author should
//! hear of it while adding one, not later: what Hosted stores, plus what
//! waits to upload, plus the new asset must stay within the quota. A book
//! kept on this device uploads nothing and is not asked. Usage that cannot
//! be read (offline, the service down) lets the asset in; the service still
//! has the last word.
//!
//! A reading answers for a minute, and what came in since is counted on top:
//! uploaded already, it waits no more, and the reading does not know it yet.
//! Before an asset is turned away the service is asked anew.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use dr_store::asset::{AssetGate, MAX_SYNC_BYTES};
use dr_store::{Library, StoreError};

use crate::client::SyncHttpClient;
use crate::protocol::{HostedUsage, SyncError};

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
    reading: Mutex<Option<Reading>>,
}

/// What Hosted said it stores, and the bytes on top of it: those that waited
/// to upload then, and those let in since.
#[derive(Clone, Copy)]
struct Reading {
    at: Instant,
    usage: HostedUsage,
    on_top: u64,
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

    fn reading(&self) -> MutexGuard<'_, Option<Reading>> {
        self.reading.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Hosted's usage, asked anew with `pending` bytes waiting to upload; a
    /// failed request falls back to the last reading, or `None`.
    fn ask(&self, pending: u64) -> Option<Reading> {
        let token = self
            .access_token
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        match self.client.fetch_usage(&token) {
            Ok(usage) => {
                let reading = Reading {
                    at: Instant::now(),
                    usage,
                    on_top: pending,
                };
                *self.reading() = Some(reading);
                Some(reading)
            }
            Err(e) => {
                log::warn!("sync: Hosted usage could not be read: {e}");
                let last = *self.reading();
                last.map(|r| Reading {
                    on_top: pending,
                    ..r
                })
            }
        }
    }

    /// Whether `bytes` more of `book_id` fit in Hosted's quota.
    pub fn check(&self, library: &Library, book_id: &str, bytes: u64) -> dr_store::Result<()> {
        if library.local_book(book_id)?.is_some() {
            return Ok(());
        }
        let mut pending: u64 = library
            .assets_pending_upload()?
            .iter()
            .map(|a| a.size)
            .sum();
        // A book still being written waits for its last document; what is in
        // already goes up with the rest of it.
        if library.is_unfinished_book(book_id)? {
            pending += library
                .assets_of_book(book_id)?
                .iter()
                .filter(|a| a.size <= MAX_SYNC_BYTES)
                .map(|a| a.size)
                .sum::<u64>();
        }
        let used = |r: &Reading| r.usage.used_bytes.saturating_add(r.on_top.max(pending));
        let fits = |r: &Reading| used(r).saturating_add(bytes) <= r.usage.quota_bytes;
        let kept = (*self.reading()).filter(|r| r.at.elapsed() <= USAGE_MAX_AGE && fits(r));
        let Some(reading) = kept.or_else(|| self.ask(pending)) else {
            return Ok(());
        };
        if !fits(&reading) {
            return Err(StoreError::QuotaExceeded {
                used: used(&reading),
                quota: reading.usage.quota_bytes,
            });
        }
        if let Some(r) = self.reading().as_mut() {
            r.on_top = r.on_top.max(pending).saturating_add(bytes);
        }
        Ok(())
    }

    /// The library's gate: [`Self::check`], telling `on_refused` when an
    /// asset is turned away. A whole book on its way in is not told of here:
    /// none of it comes in, and its import says so.
    pub fn gate(self: &Arc<Self>, on_refused: Option<AssetRefusedCallback>) -> AssetGate {
        let gate = Arc::clone(self);
        Arc::new(move |library: &Library, book_id: &str, bytes: u64| {
            let checked = gate.check(library, book_id, bytes);
            if let (Err(StoreError::QuotaExceeded { used, quota }), Some(cb)) =
                (&checked, on_refused.as_ref())
                && !library.is_unfinished_book(book_id).unwrap_or_default()
            {
                cb(*used, *quota);
            }
            checked
        })
    }
}
