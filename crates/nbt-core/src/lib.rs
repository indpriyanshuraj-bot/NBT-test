//! NBT for Minecraft: Bedrock Edition, zero-copy, with Java Edition as a second
//! encoding.
//!
//! # Layers
//!
//! * [`borrowed`] — a parser that hands back views into your buffer and never
//!   allocates. `Compound` and `List` are byte ranges; iteration re-walks them.
//! * [`arena`] — the fast owned tree: nodes in one vector, preorder, with
//!   subtree sizes so a child walk is sequential memory.
//! * [`owned`] — a plain tree, for when you need to keep or mutate the data.
//! * [`write`] — encodes an owned tree back to bytes.
//! * [`mcstructure`] — the structure file format, typed.
//!
//! # Encoding is a type parameter
//!
//! [`encoding::Le`] is Bedrock's on-disk encoding, [`encoding::Be`] is Java's,
//! [`encoding::LeVarint`] is Bedrock's network dialect. All three are
//! monomorphised, so there is no per-field branch on endianness.
//!
//! ```
//! use nbt_core::{encoding::Le, borrowed::parse};
//!
//! let bytes = [0x0a, 0x00, 0x00, 0x03, 0x01, 0x00, b'x', 0x07, 0x00, 0x00, 0x00, 0x00];
//! let root = parse::<Le>(&bytes).unwrap();
//! let compound = root.as_compound().unwrap();
//! assert_eq!(compound.get("x").unwrap().as_i32(), Some(7));
//! ```
//!
//! # Safety
//!
//! No `unsafe`, no panics on any input, and every error carries a byte offset.
//! The parser never trusts a length field: every read is bounded by the input.

#![forbid(unsafe_code)]
#![deny(missing_debug_implementations)]

pub mod arena;
pub mod borrowed;
pub mod encoding;
pub mod error;
pub mod limits;
pub mod mcstructure;
pub mod owned;
pub mod tag;
pub mod write;

pub use borrowed::{
	parse, parse_with, Compound, IntArray, List, LongArray, Named, Reader, Value,
};
pub use encoding::{Be, Encoding, Le, LeVarint, Source};
pub use error::{Error, Result};
pub use limits::Limits;
pub use mcstructure::Structure;
pub use owned::Owned;
pub use tag::Tag;

/// A Bedrock on-disk document.
pub type LeValue<'a> = Value<'a, Le>;
/// A Bedrock on-disk compound.
pub type LeCompound<'a> = Compound<'a, Le>;
/// A Java Edition document.
pub type BeValue<'a> = Value<'a, Be>;
