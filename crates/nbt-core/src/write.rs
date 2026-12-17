//! The writer. Encodes an owned document into a byte stream in the requested
//! encoding.
//!
//! Two entry points, one per owned representation: [`to_bytes`] for the plain
//! [`Owned`] tree and [`tree_to_bytes`] for the [`crate::arena::Tree`]. Both
//! produce byte-identical output for the same document, which is what the
//! round-trip tests assert.

use crate::arena::{NodeRef, Tree};
use crate::encoding::Encoding;
use crate::error::{Error, Result};
use crate::owned::Owned;
use crate::tag::Tag;

/// Encodes an [`Owned`] root tag: `[type][name][payload]`.
pub fn to_bytes<E: Encoding>(name: &[u8], value: &Owned) -> Result<Vec<u8>> {
	let mut out = Vec::with_capacity(estimate(value));
	write_root::<E>(&mut out, name, value)?;
	Ok(out)
}

/// Encodes an arena [`Tree`] root tag.
pub fn tree_to_bytes<E: Encoding>(name: &[u8], tree: &Tree) -> Result<Vec<u8>> {
	let root = match tree.root() {
		Some(r) => r,
		None => return Err(Error::MissingKey { key: "root" }),
	};
	let mut out = Vec::with_capacity(tree.heap_bytes() / 2);
	out.push(root.tag() as u8);
	E::write_str_len(&mut out, name.len() as u64)?;
	out.extend_from_slice(name);
	root.emit::<E>(&mut out, 0)?;
	Ok(out)
}

/// Appends an [`Owned`] root tag to `out`.
pub fn write_root<E: Encoding>(out: &mut Vec<u8>, name: &[u8], value: &Owned) -> Result<()> {
	out.push(value.tag() as u8);
	E::write_str_len(out, name.len() as u64)?;
	out.extend_from_slice(name);
	write_value::<E>(out, value)
}

/// Appends a tag's payload (no type byte, no name).
pub fn write_value<E: Encoding>(out: &mut Vec<u8>, value: &Owned) -> Result<()> {
	match value {
		Owned::Byte(v) => out.push(*v as u8),
		Owned::Short(v) => E::write_i16(out, *v),
		Owned::Int(v) => E::write_i32(out, *v),
		Owned::Long(v) => E::write_i64(out, *v),
		Owned::Float(v) => E::write_f32(out, *v),
		Owned::Double(v) => E::write_f64(out, *v),
		Owned::ByteArray(b) => {
			E::write_count(out, b.len() as i32)?;
			out.extend_from_slice(b);
		}
		Owned::String(s) => {
			E::write_str_len(out, s.len() as u64)?;
			out.extend_from_slice(s);
		}
		Owned::IntArray(a) => {
			E::write_count(out, a.len() as i32)?;
			out.reserve(a.len() * 4);
			for v in a {
				E::write_i32(out, *v);
			}
		}
		Owned::LongArray(a) => {
			E::write_count(out, a.len() as i32)?;
			out.reserve(a.len() * 8);
			for v in a {
				E::write_i64(out, *v);
			}
		}
		Owned::List { elem, items } => {
			let elem = if items.is_empty() { Tag::End } else { *elem };
			out.push(elem as u8);
			E::write_count(out, items.len() as i32)?;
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
				E::write_str_len(out, key.len() as u64)?;
				out.extend_from_slice(key);
				write_value::<E>(out, v)?;
			}
			out.push(0);
		}
	}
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

/// Kept so `NodeRef` can be named from outside this module in tests.
pub type TreeRoot<'t> = NodeRef<'t>;
