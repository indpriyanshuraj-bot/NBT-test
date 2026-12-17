//! The owned tree: what you build when you need to keep the data, mutate it, or
//! hand it to another thread.
//!
//! Deliberately a plain enum with `Vec`s for now. An arena layout (nodes in one
//! flat vector, children as index ranges) is the next optimisation step, and it
//! has to land behind this same API with these same round-trip tests.

use crate::borrowed::{Value, LongArray};
use crate::encoding::Encoding;
use crate::error::Result;
use crate::tag::Tag;

#[derive(Clone, Debug, PartialEq)]
pub enum Owned {
	Byte(i8),
	Short(i16),
	Int(i32),
	Long(i64),
	Float(f32),
	Double(f64),
	ByteArray(Vec<u8>),
	/// Kept as bytes, not `String`: Bedrock does not guarantee UTF-8 and a
	/// lossy conversion would break byte-identical round-trips.
	String(Vec<u8>),
	List { elem: Tag, items: Vec<Owned> },
	/// Insertion order is preserved, duplicates included.
	Compound(Vec<(Vec<u8>, Owned)>),
	IntArray(Vec<i32>),
	LongArray(Vec<i64>),
}

impl Owned {
	pub fn tag(&self) -> Tag {
		match self {
			Owned::Byte(_) => Tag::Byte,
			Owned::Short(_) => Tag::Short,
			Owned::Int(_) => Tag::Int,
			Owned::Long(_) => Tag::Long,
			Owned::Float(_) => Tag::Float,
			Owned::Double(_) => Tag::Double,
			Owned::ByteArray(_) => Tag::ByteArray,
			Owned::String(_) => Tag::String,
			Owned::List { .. } => Tag::List,
			Owned::Compound(_) => Tag::Compound,
			Owned::IntArray(_) => Tag::IntArray,
			Owned::LongArray(_) => Tag::LongArray,
		}
	}

	/// Deep copy of a borrowed view into owned storage.
	pub fn from_value<E: Encoding>(v: &Value<'_, E>) -> Owned {
		match v {
			Value::Byte(b) => Owned::Byte(*b),
			Value::Short(s) => Owned::Short(*s),
			Value::Int(i) => Owned::Int(*i),
			Value::Long(l) => Owned::Long(*l),
			Value::Float(f) => Owned::Float(*f),
			Value::Double(d) => Owned::Double(*d),
			Value::ByteArray(b) => Owned::ByteArray(b.to_vec()),
			Value::String(s) => Owned::String(s.to_vec()),
			Value::IntArray(a) => Owned::IntArray(a.iter().collect()),
			Value::LongArray(a) => Owned::LongArray(long_array_to_vec(a)),
			Value::List(l) => {
				let items: Vec<Owned> = l.iter().map(|v| Owned::from_value::<E>(&v)).collect();
				Owned::List { elem: l.elem_type(), items }
			}
			Value::Compound(c) => {
				let entries = c
					.iter()
					.map(|(k, v)| (k.to_vec(), Owned::from_value::<E>(&v)))
					.collect();
				Owned::Compound(entries)
			}
		}
	}

	pub fn as_compound(&self) -> Option<&Vec<(Vec<u8>, Owned)>> {
		match self {
			Owned::Compound(c) => Some(c),
			_ => None,
		}
	}

	pub fn get(&self, key: &str) -> Option<&Owned> {
		match self {
			Owned::Compound(entries) => {
				entries.iter().find(|(k, _)| k.as_slice() == key.as_bytes()).map(|(_, v)| v)
			}
			_ => None,
		}
	}

	pub fn get_mut(&mut self, key: &str) -> Option<&mut Owned> {
		match self {
			Owned::Compound(entries) => entries
				.iter_mut()
				.find(|(k, _)| k.as_slice() == key.as_bytes())
				.map(|(_, v)| v),
			_ => None,
		}
	}

	pub fn as_i32(&self) -> Option<i32> {
		match self {
			Owned::Int(v) => Some(*v),
			Owned::Short(v) => Some(*v as i32),
			Owned::Byte(v) => Some(*v as i32),
			_ => None,
		}
	}

	pub fn as_str(&self) -> Option<&str> {
		match self {
			Owned::String(s) => std::str::from_utf8(s).ok(),
			_ => None,
		}
	}

	/// Number of nodes in the subtree, for tests and diagnostics.
	pub fn node_count(&self) -> usize {
		match self {
			Owned::Compound(entries) => {
				1 + entries.iter().map(|(_, v)| v.node_count()).sum::<usize>()
			}
			Owned::List { items, .. } => 1 + items.iter().map(|v| v.node_count()).sum::<usize>(),
			_ => 1,
		}
	}
}

fn long_array_to_vec<E: Encoding>(a: &LongArray<'_, E>) -> Vec<i64> {
	a.iter().collect()
}

/// Converts a whole root into owned storage.
pub fn to_owned<E: Encoding>(v: &Value<'_, E>) -> Owned {
	Owned::from_value(v)
}

impl Owned {
	/// Serialise as a root tag with this name, in little endian.
	pub fn to_le_bytes(&self, name: &str) -> Result<Vec<u8>> {
		crate::write::to_bytes::<crate::encoding::Le>(name.as_bytes(), self)
	}

	/// Serialise as a root tag with this name, in big endian.
	pub fn to_be_bytes(&self, name: &str) -> Result<Vec<u8>> {
		crate::write::to_bytes::<crate::encoding::Be>(name.as_bytes(), self)
	}
}
