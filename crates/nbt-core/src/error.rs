//! Errors. Every variant carries the byte offset where it was detected, because
//! "invalid NBT" without a location is useless when you are staring at a
//! 300 MB world file.

use crate::tag::Tag;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
	/// Ran out of input.
	UnexpectedEof { offset: usize, needed: usize, available: usize },
	/// Tag id outside 0..=12.
	InvalidTag { id: u8, offset: usize },
	/// A list declared a length but no element type.
	EmptyListType { len: i32, offset: usize },
	/// A length field was negative.
	NegativeLength { what: &'static str, value: i32, offset: usize },
	/// A length field times element size overflowed `usize`.
	LengthOverflow { what: &'static str, value: i32, offset: usize },
	/// A configured limit was exceeded.
	LimitExceeded { what: &'static str, limit: u32, found: u32, offset: usize },
	/// Nesting deeper than the configured limit.
	DepthLimit { limit: u32, offset: usize },
	/// Duplicate key inside a compound, only reported under strict limits.
	DuplicateKey { offset: usize },
	/// Text that must be UTF-8 was not.
	InvalidUtf8 { offset: usize },
	/// Bytes left over after the root tag.
	TrailingBytes { consumed: usize, total: usize },
	/// The root tag was neither a compound nor a list.
	BadRoot { found: Tag, offset: usize },
	/// A value had a different type than the caller required.
	WrongType { key: &'static str, expected: &'static str, found: Tag },
	/// A required key was absent.
	MissingKey { key: &'static str },
	/// A file-level container was malformed (mcstructure, level.dat).
	Container { what: &'static str, offset: usize },
	/// A varint that never terminated within the width of its type.
	VarIntTooLong { offset: usize },
	/// A feature that is recognised but not implemented.
	Unsupported { what: &'static str },
}

impl Error {
	pub fn offset(&self) -> Option<usize> {
		match self {
			Error::UnexpectedEof { offset, .. }
			| Error::InvalidTag { offset, .. }
			| Error::EmptyListType { offset, .. }
			| Error::NegativeLength { offset, .. }
			| Error::LengthOverflow { offset, .. }
			| Error::LimitExceeded { offset, .. }
			| Error::DepthLimit { offset, .. }
			| Error::DuplicateKey { offset }
			| Error::InvalidUtf8 { offset }
			| Error::BadRoot { offset, .. }
			| Error::Container { offset, .. }
			| Error::VarIntTooLong { offset } => Some(*offset),
			_ => None,
		}
	}
}

impl fmt::Display for Error {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Error::UnexpectedEof { offset, needed, available } => write!(
				f,
				"unexpected end of input at byte {offset}: needed {needed} bytes, {available} available"
			),
			Error::InvalidTag { id, offset } => {
				write!(f, "invalid tag id {id} at byte {offset}")
			}
			Error::EmptyListType { len, offset } => write!(
				f,
				"list at byte {offset} declares {len} elements of type 0 (end)"
			),
			Error::NegativeLength { what, value, offset } => {
				write!(f, "negative {what} length {value} at byte {offset}")
			}
			Error::LengthOverflow { what, value, offset } => {
				write!(f, "{what} length {value} at byte {offset} overflows a pointer")
			}
			Error::LimitExceeded { what, limit, found, offset } => {
				write!(f, "{what} of {found} at byte {offset} exceeds limit {limit}")
			}
			Error::DepthLimit { limit, offset } => {
				write!(f, "nesting deeper than {limit} at byte {offset}")
			}
			Error::DuplicateKey { offset } => write!(f, "duplicate compound key at byte {offset}"),
			Error::InvalidUtf8 { offset } => write!(f, "invalid UTF-8 at byte {offset}"),
			Error::TrailingBytes { consumed, total } => {
				write!(f, "{total} bytes of input, root tag ended at {consumed}")
			}
			Error::BadRoot { found, offset } => write!(
				f,
				"root tag is {} at byte {offset}; expected compound or list",
				found.name()
			),
			Error::WrongType { key, expected, found } => {
				write!(f, "key {key:?} is {}, expected {expected}", found.name())
			}
			Error::MissingKey { key } => write!(f, "missing required key {key:?}"),
			Error::Container { what, offset } => {
				write!(f, "malformed container ({what}) at byte {offset}")
			}
			Error::VarIntTooLong { offset } => {
				write!(f, "varint at byte {offset} is longer than its type allows")
			}
			Error::Unsupported { what } => write!(f, "unsupported: {what}"),
		}
	}
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
