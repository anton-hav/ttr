//! The tasks and running them: the data directory, scripts and collections, the processes and
//! their output.

pub mod collections;
pub mod output;
pub mod place;
pub mod runner;
pub mod scripts;
pub mod store;
pub mod taskfile;

pub use collections::{CollectionDef, Collections, ItemDef};
pub use output::Output;
pub use place::{Place, Source};
pub use runner::{Exit, RunEvent, Spec};
pub use scripts::ScriptDir;
pub use store::{Error, Settings, Store, is_cmd, name_problem, on_path, resolve_dir};
