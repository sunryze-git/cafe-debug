//! Records what the receiver gets into sessions, one for each boot of the console, and reads them back
//! (`docs/app.md`)

mod layout;
mod record;
mod recorder;
mod session;
mod stamp;
mod store;

pub use layout::default_root;
pub use record::{CrashRecord, ProgramRecord, SessionInfo, StoredCrash};
pub use recorder::Recorder;
pub use stamp::Stamp;
pub use store::Store;
