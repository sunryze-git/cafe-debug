//! Records what the receiver gets into sessions, one for each boot of the console, reads them back, and keeps
//! the console's own fatal log archive (`docs/toolkit.md`)

mod archive;
mod layout;
mod record;
mod recorder;
mod session;
mod stamp;
mod store;

pub use archive::{ArchiveCrash, is_archive_name, write_file as write_archive_file};
pub use layout::{config_home, data_home, default_root, product_directory};
pub use record::{CrashRecord, ProgramRecord, SessionInfo, StoredCrash};
pub use recorder::Recorder;
pub use stamp::Stamp;
pub use store::Store;
