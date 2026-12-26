#![forbid(unsafe_code)]

/// Bound clipboard decoding and subsequent ranking work on the UI thread.
pub const MAX_QUERY_UTF16: usize = 4096;

pub mod calculator;
pub mod catalog;
pub mod command;
pub mod controller;
mod model;
pub mod scene;
pub mod usage;
