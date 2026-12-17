//! The writer. Encodes an owned tree into a byte stream in the requested
//! encoding.
//!
//! Writes go into a caller-supplied buffer: no intermediate `Vec`, no sizing
//! pass. Capacity is reserved up front from the tree's node count so the common
//! case does not reallocate.

use crate::encoding::Encoding;
use crate::error::{Error, Result};
use crate::owned::Owned;
use crate::tag::Tag;

/// Encodes a root tag: `[type][name][payload]`.
pub fn to_bytes<E: Encoding>(name: &[u8], value: &Owned) -> Result<Vec<u8>> {
	let mut out = Vec::with_capacity(estimate(value));
	write_root::<E>(&mut out, name, value)?;
	Ok(out)
}

/// Appends a root tag to `out`.
pub fn write_root<E: Encoding>(out: &mut Vec<u8>, name: &[u8], value: &Owned) -> Result<()> {
	out.push(value.tag() as u8);
	put_string::<E>(out, name)?;
	write_value::<E>(out, value)
}

/// Appends a tag's payload (no type byte, no name).
pub fn write_value<E: Encoding>(out: &mut Vec<u8>, value: &Owned) -> Result<()> {
	match value {
		Owned::Byte(v) => out.push(*v as u8),
		Owned::Short(v) => out.extend_from_slice(&E::enc_i16(*v)),
		Owned::Int(v) => out.extend_from_slice(&E::enc_i32(*v)),
		Owned::Long(v) => out.extend_from_slice(&E::enc_i64(*v)),
		Owned::Float(v) => out.extend_from_slice(&E::enc_f32(*v)),
		Owned::Double(v) => out.extend_from_slice(&E::enc_f64(*v)),
		Owned::ByteArray(b) => {
			put_len::<E>(out, b.len(), "byte array length")?;
			out.extend_from_slice(b);
		}
		Owned::String(s) => put_string::<E>(out, s)?,
		Owned::IntArray(a) => {
			put_len::<E>(out, a.len(), "int array length")?;
			out.reserve(a.len() * 4);
			for v in a {
				out.extend_from_slice(&E::enc_i32(*v));
			}
		}
		Owned::LongArray(a) => {
			put_len::<E>(out, a.len(), "long array length")?;
			out.reserve(a.len() * 8);
			for v in a {
				out.extend_from_slice(&E::enc_i64(*v));
			}
		}
		Owned::List { elem, items } => {
			let elem = if items.is_empty() { Tag::End } else { *elem };
			out.push(elem as u8);
			put_len::<E>(out, items.len(), "list length")?;
			for item in items {
				if item.tag() != elem {
					return Err(Error::WrongType {
						key: "list element",
						expected: elem.name(),
						found: item.tag(),
					});
				}
				write_value::<E>(out, item)?;
			}
		}
		Owned::Compound(entries) => {
			for (key, v) in entries {
				out.push(v.tag() as u8);
				put_string::<E>(out, key)?;
				write_value::<E>(out, v)?;
			}
			out.push(0);
		}
	}
	Ok(())
}

fn put_string<E: Encoding>(out: &mut Vec<u8>, s: &[u8]) -> Result<()> {
	if s.len() > u16::MAX as usize {
		return Err(Error::LimitExceeded {
			what: "string length",
			limit: u16::MAX as u32,
			found: s.len() as u32,
			offset: out.len(),
		});
	}
	out.extend_from_slice(&E::enc_u16(s.len() as u16));
	out.extend_from_slice(s);
	Ok(())
}

fn put_len<E: Encoding>(out: &mut Vec<u8>, n: usize, what: &'static str) -> Result<()> {
	if n > i32::MAX as usize {
		return Err(Error::LimitExceeded {
			what,
			limit: i32::MAX as u32,
			found: n as u32,
			offset: out.len(),
		});
	}
	out.extend_from_slice(&E::enc_i32(n as i32));
	Ok(())
}

/// A deliberately rough upper bound, used only to size the first allocation.
fn estimate(v: &Owned) -> usize {
	match v {
		Owned::Byte(_) => 1,
		Owned::Short(_) => 2,
		Owned::Int(_) | Owned::Float(_) => 4,
		Owned::Long(_) | Owned::Double(_) => 8,
		Owned::ByteArray(b) => 4 + b.len(),
		Owned::String(s) => 2 + s.len(),
		Owned::IntArray(a) => 4 + a.len() * 4,
		Owned::LongArray(a) => 4 + a.len() * 8,
		Owned::List { items, .. } => 5 + items.iter().map(estimate).sum::<usize>(),
		Owned::Compound(entries) => {
			1 + entries.iter().map(|(k, v)| 1 + 2 + k.len() + estimate(v)).sum::<usize>()
		}
	}
}
