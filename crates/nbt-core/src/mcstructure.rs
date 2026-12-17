//! `.mcstructure`: the Bedrock structure block file format.
//!
//! A thin typed layer over the borrowed reader. It knows the layout of the file
//! and the index order; it does not know about worlds, chunks or block states
//! beyond the names in the palette.
//!
//! Two versions exist. Version 1 stores `block_indices` as a list of two lists
//! of ints and always writes both layers. Version 2 stores them as int arrays
//! and omits an empty secondary layer. Version 2 files may additionally have
//! their `structure` tag zlib-compressed, which this layer reports rather than
//! hides.

use crate::borrowed::{Compound, IntArray, List, Value};
use crate::encoding::Encoding;
use crate::error::{Error, Result};
use crate::limits::Limits;
use crate::tag::Tag;

/// Where the NBT payload starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
	/// Root tag at offset 0. What a structure block writes today.
	Bare,
	/// 8-byte header: `u32` version, `u32` payload length. `level.dat`.
	LevelDat { version: u32, length: u32 },
}

/// A parsed file: layout plus root compound.
#[derive(Clone, Copy, Debug)]
pub struct File<'a, E: Encoding> {
	pub layout: Layout,
	pub root: Compound<'a, E>,
	/// Bytes consumed, including any header.
	pub consumed: usize,
}

/// Detects the container layout and parses the root tag.
///
/// The detection order matters. A `.mcstructure` from a structure block starts
/// `0a 00 00 03` — compound, empty name, then the tag id of the first entry.
/// It is tempting to read that fourth byte as an endianness marker; doing so
/// corrupts the file, so the bare form is tried first and must consume the
/// whole input exactly.
pub fn open<E: Encoding>(buf: &[u8]) -> Result<File<'_, E>> {
	open_with::<E>(buf, Limits::CHECKED)
}

pub fn open_with<'a, E: Encoding>(buf: &'a [u8], limits: Limits) -> Result<File<'a, E>> {
	if let Ok(file) = try_bare::<E>(buf, limits) {
		return Ok(file);
	}
	try_level_dat::<E>(buf, limits)
}

fn try_bare<'a, E: Encoding>(buf: &'a [u8], limits: Limits) -> Result<File<'a, E>> {
	let named = crate::borrowed::parse_with::<E>(buf, limits)?;
	let root = named.as_compound().ok_or(Error::BadRoot {
		found: named.value.tag(),
		offset: 0,
	})?;
	Ok(File { layout: Layout::Bare, root, consumed: named.consumed })
}

fn try_level_dat<'a, E: Encoding>(buf: &'a [u8], limits: Limits) -> Result<File<'a, E>> {
	if buf.len() < 8 {
		return Err(Error::Container { what: "shorter than the 8-byte header", offset: 0 });
	}
	let version = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
	let length = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
	let payload = &buf[8..];
	if length as usize > payload.len() {
		return Err(Error::Container { what: "declared length exceeds input", offset: 4 });
	}
	let payload = &payload[..length as usize];
	let named = crate::borrowed::parse_with::<E>(payload, limits)?;
	if named.consumed != payload.len() {
		return Err(Error::TrailingBytes { consumed: named.consumed, total: payload.len() });
	}
	let root = named.as_compound().ok_or(Error::BadRoot {
		found: named.value.tag(),
		offset: 8,
	})?;
	Ok(File { layout: Layout::LevelDat { version, length }, root, consumed: 8 + named.consumed })
}

/// A block permutation from the palette.
#[derive(Clone, Copy, Debug)]
pub struct BlockPermutation<'a, E: Encoding> {
	pub name: &'a str,
	pub states: Option<Compound<'a, E>>,
	pub version: Option<i32>,
}

/// One layer of block indices, whatever the file version stores it as.
#[derive(Clone, Copy, Debug)]
pub enum Layer<'a, E: Encoding> {
	/// Version 1: a list of int tags.
	IntList(List<'a, E>),
	/// Version 2: an int array.
	IntArray(IntArray<'a, E>),
}

impl<'a, E: Encoding> Layer<'a, E> {
	#[inline]
	pub fn len(&self) -> usize {
		match self {
			Layer::IntList(l) => l.len(),
			Layer::IntArray(a) => a.len(),
		}
	}

	#[inline]
	pub fn is_empty(&self) -> bool {
		self.len() == 0
	}

	#[inline]
	pub fn get(&self, index: usize) -> Option<i32> {
		match self {
			Layer::IntList(l) => l.get(index).and_then(|v| v.as_i32()),
			Layer::IntArray(a) => a.get(index),
		}
	}

	/// Materialises the layer. Allocates `len()` ints; call `get` instead when
	/// you are streaming.
	pub fn to_vec(&self) -> Vec<i32> {
		let mut out = Vec::with_capacity(self.len());
		match self {
			Layer::IntList(l) => {
				for v in l.iter() {
					out.push(v.as_i32().unwrap_or(-1));
				}
			}
			Layer::IntArray(a) => {
				out.extend(a.iter());
			}
		}
		out
	}
}

/// Typed accessors for a structure file.
#[derive(Debug)]
pub struct Structure<'a, E: Encoding> {
	pub file: File<'a, E>,
}

impl<'a, E: Encoding> Structure<'a, E> {
	pub fn open(buf: &'a [u8]) -> Result<Structure<'a, E>> {
		Ok(Structure { file: open::<E>(buf)? })
	}

	pub fn open_with(buf: &'a [u8], limits: Limits) -> Result<Structure<'a, E>> {
		Ok(Structure { file: open_with::<E>(buf, limits)? })
	}

	pub fn root(&self) -> Compound<'a, E> {
		self.file.root
	}

	pub fn format_version(&self) -> Result<i32> {
		self.root().require_i32("format_version")
	}

	/// `[x, y, z]`.
	pub fn size(&self) -> Result<[i32; 3]> {
		let list = self.root().require_list("size")?;
		if list.len() != 3 {
			return Err(Error::Container { what: "size is not three ints", offset: 0 });
		}
		let mut out = [0i32; 3];
		for (i, v) in list.iter().enumerate() {
			out[i] = v
				.as_i32()
				.ok_or(Error::Container { what: "size element is not an int", offset: 0 })?;
		}
		Ok(out)
	}

	pub fn origin(&self) -> Result<[i32; 3]> {
		let list = self.root().require_list("structure_world_origin")?;
		if list.len() != 3 {
			return Err(Error::Container { what: "origin is not three ints", offset: 0 });
		}
		let mut out = [0i32; 3];
		for (i, v) in list.iter().enumerate() {
			out[i] = v
				.as_i32()
				.ok_or(Error::Container { what: "origin element is not an int", offset: 0 })?;
		}
		Ok(out)
	}

	/// `Some(1)` means the `structure` tag is a zlib-compressed byte array.
	pub fn compression(&self) -> Option<i32> {
		self.root().get("compression").and_then(|v| v.as_i32())
	}

	fn structure(&self) -> Result<Compound<'a, E>> {
		if self.compression().unwrap_or(0) != 0 {
			return Err(Error::Unsupported { what: "zlib-compressed structure tag" });
		}
		self.root().require_compound("structure")
	}

	pub fn palette(&self) -> Result<Vec<BlockPermutation<'a, E>>> {
		let palette = self.structure()?.require_compound("palette")?;
		let default = palette.require_compound("default")?;
		let entries = default.require_list("block_palette")?;
		let mut out = Vec::with_capacity(entries.len());
		for entry in entries.iter() {
			let c = entry.as_compound().ok_or(Error::Container {
				what: "palette entry is not a compound",
				offset: 0,
			})?;
			out.push(BlockPermutation {
				name: c.require_str("name")?,
				states: c.get("states").and_then(|v| v.as_compound()),
				version: c.get("version").and_then(|v| v.as_i32()),
			});
		}
		Ok(out)
	}

	/// Primary and, when present, secondary block layers.
	pub fn block_indices(&self) -> Result<Vec<Layer<'a, E>>> {
		let list = self.structure()?.require_list("block_indices")?;
		let mut out = Vec::with_capacity(list.len());
		for layer in list.iter() {
			match layer {
				Value::List(l) => {
					if l.elem_type() != Tag::Int && !l.is_empty() {
						return Err(Error::Container {
							what: "block_indices layer is not a list of ints",
							offset: 0,
						});
					}
					out.push(Layer::IntList(l));
				}
				Value::IntArray(a) => out.push(Layer::IntArray(a)),
				other => {
					return Err(Error::WrongType {
						key: "block_indices",
						expected: "list of ints or int array",
						found: other.tag(),
					})
				}
			}
		}
		Ok(out)
	}

	pub fn entities(&self) -> Result<List<'a, E>> {
		self.structure()?.require_list("entities")
	}

	pub fn block_position_data(&self) -> Result<Compound<'a, E>> {
		let palette = self.structure()?.require_compound("palette")?;
		let default = palette.require_compound("default")?;
		default.require_compound("block_position_data")
	}

	/// Flat index of a block position. The structure format runs z fastest,
	/// then y, then x — the opposite of LevelDB subchunks, which run y fastest.
	/// Do not share an index helper between the two.
	#[inline]
	pub fn flat_index(size: [i32; 3], x: usize, y: usize, z: usize) -> Option<usize> {
		let (sx, sy, sz) = (size[0] as usize, size[1] as usize, size[2] as usize);
		if x >= sx || y >= sy || z >= sz {
			return None;
		}
		Some(x * sy * sz + y * sz + z)
	}

	/// Inverse of [`Structure::flat_index`].
	#[inline]
	pub fn position_of(size: [i32; 3], index: usize) -> Option<(usize, usize, usize)> {
		let (sx, sy, sz) = (size[0] as usize, size[1] as usize, size[2] as usize);
		if index >= sx * sy * sz {
			return None;
		}
		let z = index % sz;
		let y = (index / sz) % sy;
		let x = index / (sy * sz);
		Some((x, y, z))
	}
}
