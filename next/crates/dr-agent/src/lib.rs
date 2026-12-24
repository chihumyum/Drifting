//! M27: one in-process runtime. The local append-only journal is the event
//! authority; the synchronized conversation is its replayable projection.
//! Model adapters implement [`Driver`]; M29 implements [`ToolExecutor`].
//! No provider, interface, network, permission tier, or alternate transport.

pub mod branch;
mod config;
pub mod context;
mod control;
pub mod drafts;
pub mod driver;
pub mod evidence;
pub mod guidance;
pub mod images;
mod journal;
pub mod long_task;
pub mod look;
pub mod memory;
pub mod proactive;
pub mod protocol;
pub mod rewind;
mod runtime;
pub mod skills;
pub mod title;
pub mod tools;

pub use config::{LocalRoute, ModelCapabilities, ModelRoute, Provider, RunConfig, ThinkingLevel};
pub use control::{Cancellation, Control, RunHandle};
pub use driver::{Driver, DriverEvent, DriverRequest, FinishReason, RequestPurpose};
pub use images::{ImageAttachments, ImageError, ImageRef, RequestImages};
pub use journal::{JournalEvent, conversation, events, events_with_timestamps};
pub use protocol::*;
pub use runtime::{ContinuationStart, Options, RecoveredRun, ResumeStart, Runtime, Start};
pub use runtime::{
    DEFAULT_EVENT_PAGE, DEFAULT_SESSION_PAGE, ExternalCall, ExternalCallHandle, ExternalEventPage,
    ExternalEventRecord, ExternalScope, ExternalSessionPage, ExternalSessionRecord, ExternalStart,
    ExternalState, MAX_EVENT_PAGE, MAX_SESSION_PAGE, RecoveredExternal, external_events,
    external_sessions,
};
pub use skills::NamedSkill;
pub use tools::{ToolContext, ToolExecutor};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] dr_store::StoreError),
    #[error(transparent)]
    Document(#[from] dr_doc::DocError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("runtime protocol: {0}")]
    Protocol(String),
    #[error("model driver: {0}")]
    Driver(String),
    #[error("model provider: {0}")]
    Provider(#[from] ModelFailure),
    #[error("tool: {0}")]
    Tool(String),
    #[error("the run is closed")]
    Closed,
    #[error("stale or mismatched request")]
    StaleRequest,
}
