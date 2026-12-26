//! Domain model of Ochag: the shared memory, its standard and the librarian rules.
//!
//! The crate is deliberately free of I/O: it validates and normalises memory
//! records so the HTTP/MCP server, the archive job and the CLI all speak the
//! exact same standard.

pub mod memory;

/// The one small neural model used for semantic search and duplicate hints.
pub const EMBED_MODEL: &str = "multilingual-e5-small-int8-256";
pub const EMBED_DIM: usize = 384;

pub use memory::{
    Category, MemoryCheck, MemoryInput, NormalizedMemory, Severity, Violation, clean_title,
    validate_memory,
};
