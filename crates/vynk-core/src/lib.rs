//! The VynK Files engine: everything that touches the disk or Windows. It knows nothing about the interface.
//! Functions here block, so call them from a worker thread.
pub mod archive;
pub mod ask;
pub mod brain;
pub mod clipboard;
pub mod convert;
pub mod details;
pub mod disk;
pub mod entry;
pub mod extract;
pub mod index;
mod kinds;
pub mod library;
pub mod listing;
pub mod ops;
pub mod packed;
pub mod paths;
pub mod places;
pub mod preview;
pub mod recent;
pub mod renames;
pub mod search;
pub mod session;
pub mod shell;
pub mod tags;
pub mod takeover;
pub mod undo;
pub mod view;
