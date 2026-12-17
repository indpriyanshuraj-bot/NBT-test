//! The arena tree: the fast owned representation.
//!
//! Nodes live in one `Vec`, laid out in preorder. A node stores how many nodes
//! its whole subtree contains, so its children are found by walking forward:
//! `child = first; next = child + subtree(child)`. Two consequences:
//!
//! * A whole subtree is contiguous memory, so walking it is sequential.
//! * Skipping a subtree is one subtraction, not a traversal.
//!
//! A node is 16 bytes, and a tree of 13k nodes is three allocations total
//! instead of one per node — which is the entire reason this exists. Parsing the
//! 84 KB fixture takes 30 µs; building the naive owned tree took 418 µs, and
//! almost all of that was allocator traffic.

use crate::borrowed::{Reader, Value};
use crate::encoding::{Encoding, Source};
use crate::error::{Error, Result};
use crate::limits::Limits;
use crate::owned::Owned;
use crate::tag::Tag;

/// A node in the arena. `a` and `b` are interpreted per tag:
///
/// | tag | a | b |
/// |---|---|---|
/// | byte/short/int/float | value bits | — |
/// | long/double | low 32 bits | high 32 bits |
/// | string/byte array | offset into `blobs` | length |
/// | int array | offset into `ints` | length |
/// | long array | offset into `longs` | length |
/// | list | element tag | element count |
/// | compound | — | entry count |
#[derive(Clone, Copy, Debug)]
pub struct Node {
	tag: Tag,
	subtree: u32,
	a: u32,
	b: u32,
	/// Offset and length of this node's key in the key arena. Zero-length for
	/// the root and for list elements. Carrying it here rather than per parent
	/// is what lets a compound be built in one walk.
	key_off: u32,
	key_len: u16,
}

/// An owned NBT document with arena storage.
#[derive(Clone, Debug, Default)]
pub struct Tree {
	nodes: Vec<Node>,
	keys: Vec<u8>,
	blobs: Vec<u8>,
	ints: Vec<i32>,
	longs: Vec<i64>,
}

impl Tree {
	/// Deep copy of a borrowed view, in one pass, into three buffers.
	pub fn from_value<E: Encoding>(v: &Value<'_, E>) -> Tree {
		let mut b = Builder::default();
		b.value(v, None);
		b.finish()
	}

	pub fn from_owned(v: &Owned) -> Tree {
		let mut b = Builder::default();
		b.owned(v, None);
		b.finish()
	}

	/// Empties the tree but keeps the four buffers, so parsing file after file
	/// reuses the same pages instead of asking the allocator for them again.
	/// On a cold `Tree` the fresh path costs 311 us for the 84 KB fixture; into
	/// a warm one it is a fraction of that.
	pub fn rebuild_from_value<E: Encoding>(&mut self, v: &Value<'_, E>) {
		let mut b = Builder {
			nodes: std::mem::take(&mut self.nodes),
			keys: std::mem::take(&mut self.keys),
			blobs: std::mem::take(&mut self.blobs),
			ints: std::mem::take(&mut self.ints),
			longs: std::mem::take(&mut self.longs),
			last_list_count: 0,
		};
		b.clear();
		b.value(v, None);
		*self = b.finish();
	}

	pub fn rebuild_from_owned(&mut self, v: &Owned) {
		let mut b = Builder {
			nodes: std::mem::take(&mut self.nodes),
			keys: std::mem::take(&mut self.keys),
			blobs: std::mem::take(&mut self.blobs),
			ints: std::mem::take(&mut self.ints),
			longs: std::mem::take(&mut self.longs),
			last_list_count: 0,
		};
		b.clear();
		b.owned(v, None);
		*self = b.finish();
	}

	/// Drops the contents, keeping capacity.
	pub fn clear(&mut self) {
		self.nodes.clear();
		self.keys.clear();
		self.blobs.clear();
		self.ints.clear();
		self.longs.clear();
	}

	pub fn node_count(&self) -> usize {
		self.nodes.len()
	}

	/// Bytes held by the four arenas.
	pub fn heap_bytes(&self) -> usize {
		self.nodes.len() * std::mem::size_of::<Node>()
			+ self.keys.len()
			+ self.blobs.len()
			+ self.ints.len() * 4
			+ self.longs.len() * 8
	}

	pub fn root(&self) -> Option<NodeRef<'_>> {
		if self.nodes.is_empty() {
			None
		} else {
			Some(NodeRef { tree: self, index: 0 })
		}
	}

	#[inline]
	fn node(&self, index: usize) -> Node {
		self.nodes[index]
	}

	/// First child and one-past-last child of `index`.
	#[inline]
	fn child_span(&self, index: usize) -> (usize, usize) {
		(index + 1, index + self.nodes[index].subtree as usize)
	}

	/// Rebuild the mutable representation. Allocates per node — use it when you
	/// actually intend to edit, not to read.
	pub fn to_owned(&self) -> Owned {
		match self.root() {
			Some(r) => r.into_owned(),
			None => Owned::Compound(Vec::new()),
		}
	}

	pub fn to_le_bytes(&self, name: &str) -> Result<Vec<u8>> {
		crate::write::tree_to_bytes::<crate::encoding::Le>(name.as_bytes(), self)
	}

	pub fn to_be_bytes(&self, name: &str) -> Result<Vec<u8>> {
		crate::write::tree_to_bytes::<crate::encoding::Be>(name.as_bytes(), self)
	}
}

/// A borrowed handle to one node in a [`Tree`].
#[derive(Clone, Copy, Debug)]
pub struct NodeRef<'t> {
	tree: &'t Tree,
	index: usize,
}

impl<'t> NodeRef<'t> {
	pub fn tag(&self) -> Tag {
		self.tree.node(self.index).tag
	}

	/// Number of nodes in this subtree, including this one.
	pub fn subtree_len(&self) -> usize {
		self.tree.node(self.index).subtree as usize
	}

	pub fn as_i32(&self) -> Option<i32> {
		let n = self.tree.node(self.index);
		match n.tag {
			Tag::Int => Some(n.a as i32),
			Tag::Short => Some(n.a as u16 as i16 as i32),
			Tag::Byte => Some(n.a as u8 as i8 as i32),
			_ => None,
		}
	}

	pub fn as_i64(&self) -> Option<i64> {
		let n = self.tree.node(self.index);
		match n.tag {
			Tag::Long => Some((n.a as u64 | ((n.b as u64) << 32)) as i64),
			Tag::Int => Some(n.a as i32 as i64),
			_ => None,
		}
	}

	pub fn as_f64(&self) -> Option<f64> {
		let n = self.tree.node(self.index);
		match n.tag {
			Tag::Double => Some(f64::from_bits(n.a as u64 | ((n.b as u64) << 32))),
			Tag::Float => Some(f32::from_bits(n.a) as f64),
			_ => None,
		}
	}

	pub fn as_str(&self) -> Option<&'t str> {
		let n = self.tree.node(self.index);
		if n.tag != Tag::String {
			return None;
		}
		let start = n.a as usize;
		let end = start + n.b as usize;
		std::str::from_utf8(&self.tree.blobs[start..end]).ok()
	}

	pub fn as_bytes(&self) -> Option<&'t [u8]> {
		let n = self.tree.node(self.index);
		match n.tag {
			Tag::String | Tag::ByteArray => {
				let start = n.a as usize;
				Some(&self.tree.blobs[start..start + n.b as usize])
			}
			_ => None,
		}
	}

	pub fn int_array(&self) -> Option<&'t [i32]> {
		let n = self.tree.node(self.index);
		if n.tag != Tag::IntArray {
			return None;
		}
		let start = n.a as usize;
		Some(&self.tree.ints[start..start + n.b as usize])
	}

	pub fn long_array(&self) -> Option<&'t [i64]> {
		let n = self.tree.node(self.index);
		if n.tag != Tag::LongArray {
			return None;
		}
		let start = n.a as usize;
		Some(&self.tree.longs[start..start + n.b as usize])
	}

	/// Declared element type of a list.
	pub fn elem_type(&self) -> Option<Tag> {
		let n = self.tree.node(self.index);
		if n.tag != Tag::List {
			return None;
		}
		Some(Tag::from_u8_lossy(n.a as u8))
	}

	pub fn len(&self) -> usize {
		let n = self.tree.node(self.index);
		match n.tag {
			Tag::Compound | Tag::List | Tag::IntArray | Tag::LongArray | Tag::String
			| Tag::ByteArray => n.b as usize,
			_ => 1,
		}
	}

	pub fn is_empty(&self) -> bool {
		self.len() == 0
	}

	/// Children of a compound or list, in file order. Sequential memory. List
	/// elements carry an empty key slice; only compound children are named.
	pub fn children(&self) -> Children<'t> {
		let n = self.tree.node(self.index);
		let (first, end) = self.tree.child_span(self.index);
		Children {
			tree: self.tree,
			next: first,
			end: if matches!(n.tag, Tag::Compound | Tag::List) { end } else { first },
		}
	}

	/// First child with this key. Linear, like the borrowed reader.
	pub fn get(&self, key: &str) -> Option<NodeRef<'t>> {
		self.children().find(|(k, _)| *k == key.as_bytes()).map(|(_, child)| child)
	}

	/// Walk a `a.b.c` path.
	pub fn path(&self, path: &str) -> Option<NodeRef<'t>> {
		let mut cur = *self;
		for part in path.split('.') {
			if part.is_empty() {
				continue;
			}
			cur = cur.get(part)?;
		}
		Some(cur)
	}

	/// Index of this node within its tree, for diagnostics.
	pub fn index(&self) -> usize {
		self.index
	}

	fn into_owned(self) -> Owned {
		let n = self.tree.node(self.index);
		match n.tag {
			Tag::Byte => Owned::Byte(n.a as u8 as i8),
			Tag::Short => Owned::Short(n.a as u16 as i16),
			Tag::Int => Owned::Int(n.a as i32),
			Tag::Long => Owned::Long((n.a as u64 | ((n.b as u64) << 32)) as i64),
			Tag::Float => Owned::Float(f32::from_bits(n.a)),
			Tag::Double => Owned::Double(f64::from_bits(n.a as u64 | ((n.b as u64) << 32))),
			Tag::ByteArray => Owned::ByteArray(self.as_bytes().unwrap_or(&[]).to_vec()),
			Tag::String => Owned::String(self.as_bytes().unwrap_or(&[]).to_vec()),
			Tag::IntArray => Owned::IntArray(self.int_array().unwrap_or(&[]).to_vec()),
			Tag::LongArray => Owned::LongArray(self.long_array().unwrap_or(&[]).to_vec()),
			Tag::List => {
				let items: Vec<Owned> = self.children().map(|(_, c)| c.into_owned()).collect();
				Owned::List { elem: self.elem_type().unwrap_or(Tag::End), items }
			}
			Tag::Compound => {
				let entries = self
					.children()
					.map(|(k, c)| (k.to_vec(), c.into_owned()))
					.collect();
				Owned::Compound(entries)
			}
			Tag::End => Owned::Compound(Vec::new()),
		}
	}
}

/// Iterator over a compound's or list's children.
#[derive(Debug)]
pub struct Children<'t> {
	tree: &'t Tree,
	next: usize,
	end: usize,
}

impl<'t> Iterator for Children<'t> {
	type Item = (&'t [u8], NodeRef<'t>);

	fn next(&mut self) -> Option<Self::Item> {
		if self.next >= self.end {
			return None;
		}
		let index = self.next;
		let node = self.tree.node(index);
		self.next = index + node.subtree.max(1) as usize;

		let start = node.key_off as usize;
		let end = start + node.key_len as usize;
		let key = self.tree.keys.get(start..end).unwrap_or(&[]);
		Some((key, NodeRef { tree: self.tree, index }))
	}
}

/// A tree parsed straight from bytes.
#[derive(Debug)]
pub struct Parsed {
	pub tree: Tree,
	/// Root tag name. Bedrock files use an empty name.
	pub name: Vec<u8>,
	/// Bytes consumed from the input.
	pub consumed: usize,
}

enum Frame {
	Compound { index: u32 },
	List { index: u32, left: u32 },
}

impl Tree {
	/// Parses a root tag directly into arena storage, in one linear pass.
	///
	/// The recursive path ([`Tree::from_value`]) has to discover every
	/// compound's extent by scanning its subtree, and then recurse into that
	/// subtree and do it again for the level below, which makes it
	/// O(n x depth). Walking the byte stream once with an explicit stack is
	/// O(n): each tag is read exactly once.
	pub fn parse<E: Encoding>(buf: &[u8]) -> Result<Parsed> {
		Tree::parse_with::<E>(buf, Limits::CHECKED)
	}

	pub fn parse_with<E: Encoding>(buf: &[u8], limits: Limits) -> Result<Parsed> {
		let mut b = Builder::default();
		b.reserve_for(buf.len());
		let (name, consumed) = parse_into_builder::<E>(&mut b, buf, limits)?;
		Ok(Parsed { tree: b.finish(), name, consumed })
	}

	/// Parses into this tree, reusing its buffers. Returns bytes consumed.
	pub fn rebuild_from_bytes<E: Encoding>(&mut self, buf: &[u8]) -> Result<usize> {
		self.rebuild_from_bytes_with::<E>(buf, Limits::CHECKED)
	}

	pub fn rebuild_from_bytes_with<E: Encoding>(
		&mut self,
		buf: &[u8],
		limits: Limits,
	) -> Result<usize> {
		let mut b = Builder {
			nodes: std::mem::take(&mut self.nodes),
			keys: std::mem::take(&mut self.keys),
			blobs: std::mem::take(&mut self.blobs),
			ints: std::mem::take(&mut self.ints),
			longs: std::mem::take(&mut self.longs),
			last_list_count: 0,
		};
		b.clear();
		let (_, consumed) = parse_into_builder::<E>(&mut b, buf, limits)?;
		*self = b.finish();
		Ok(consumed)
	}
}

fn parse_into_builder<E: Encoding>(
	b: &mut Builder,
	buf: &[u8],
	limits: Limits,
) -> Result<(Vec<u8>, usize)> {
	{
		let mut r = Reader::<E>::with_limits(buf, limits);
		let mut stack: Vec<Frame> = Vec::new();

		let offset = r.position();
		let id = Source::byte(&mut r)?;
		let root_tag = Tag::from_u8(id, offset)?;
		if !matches!(root_tag, Tag::Compound | Tag::List) {
			return Err(Error::BadRoot { found: root_tag, offset });
		}
		let name = r.string()?.to_vec();
		let root = b.node(&mut r, root_tag, None)?;
		match root_tag {
			Tag::Compound => stack.push(Frame::Compound { index: root }),
			Tag::List => {
				let count = b.last_list_count;
				stack.push(Frame::List { index: root, left: count });
			}
			_ => unreachable!(),
		}

		while let Some(frame) = stack.last_mut() {
			match frame {
				Frame::Compound { index } => {
					let index = *index;
					let offset = r.position();
					let id = Source::byte(&mut r)?;
					if id == 0 {
						b.close(index);
						stack.pop();
						continue;
					}
					let tag = Tag::from_u8(id, offset)?;
					let key = r.string()?;
					let child = b.node(&mut r, tag, Some(key))?;
					b.nodes[index as usize].b += 1;
					if matches!(tag, Tag::Compound | Tag::List)
						&& stack.len() as u32 > limits.max_depth
					{
						return Err(Error::DepthLimit {
							limit: limits.max_depth,
							offset: r.position(),
						});
					}
					match tag {
						Tag::Compound => stack.push(Frame::Compound { index: child }),
						Tag::List => {
							let count = b.last_list_count;
							stack.push(Frame::List { index: child, left: count });
						}
						_ => {}
					}
				}
				Frame::List { index, left } => {
					let index = *index;
					if *left == 0 {
						b.close(index);
						stack.pop();
						continue;
					}
					*left -= 1;
					let elem = Tag::from_u8_lossy(b.nodes[index as usize].a as u8);
					// Scalar elements are the overwhelming majority in real
					// data (every block index, every coordinate). Push their
					// nodes directly instead of going through the general
					// dispatch and its depth check.
					match elem {
						Tag::Byte => {
							let v = Source::byte(&mut r)?;
							b.scalar(Tag::Byte, v as i8 as u8 as u32, 0, None);
							continue;
						}
						Tag::Short => {
							let v = E::read_i16(&mut r)?;
							b.scalar(Tag::Short, v as u16 as u32, 0, None);
							continue;
						}
						Tag::Int => {
							let v = E::read_i32(&mut r)?;
							b.scalar(Tag::Int, v as u32, 0, None);
							continue;
						}
						Tag::Long => {
							let v = E::read_i64(&mut r)? as u64;
							b.scalar(Tag::Long, v as u32, (v >> 32) as u32, None);
							continue;
						}
						Tag::Float => {
							let v = E::read_f32(&mut r)?;
							b.scalar(Tag::Float, v.to_bits(), 0, None);
							continue;
						}
						Tag::Double => {
							let v = E::read_f64(&mut r)?;
							let bits = v.to_bits();
							b.scalar(Tag::Double, bits as u32, (bits >> 32) as u32, None);
							continue;
						}
						_ => {}
					}
					let child = b.node(&mut r, elem, None)?;
					if matches!(elem, Tag::Compound | Tag::List)
						&& stack.len() as u32 > limits.max_depth
					{
						return Err(Error::DepthLimit {
							limit: limits.max_depth,
							offset: r.position(),
						});
					}
					match elem {
						Tag::Compound => stack.push(Frame::Compound { index: child }),
						Tag::List => {
							let count = b.last_list_count;
							stack.push(Frame::List { index: child, left: count });
						}
						_ => {}
					}
				}
			}
		}

		let consumed = r.position();
		if limits.exact_root && consumed != buf.len() {
			return Err(Error::TrailingBytes { consumed, total: buf.len() });
		}
		Ok((name, consumed))
	}
}

#[derive(Default)]
struct Builder {
	nodes: Vec<Node>,
	keys: Vec<u8>,
	blobs: Vec<u8>,
	ints: Vec<i32>,
	longs: Vec<i64>,
	/// Count read from the last list header, picked up by the caller.
	last_list_count: u32,
}

impl Builder {
	/// Nodes are never smaller than a tag byte plus a name, so input length
	/// divided by eight is a decent guess. Capped so a huge file cannot ask for
	/// a huge up-front allocation on a lie.
	fn reserve_for(&mut self, input_len: usize) {
		let guess = (input_len / 6).min(1 << 22);
		self.nodes.reserve(guess);
		self.keys.reserve(guess / 4);
		self.blobs.reserve(guess / 4);
		self.ints.reserve(guess / 4);
	}

	fn clear(&mut self) {
		self.nodes.clear();
		self.keys.clear();
		self.blobs.clear();
		self.ints.clear();
		self.longs.clear();
	}

	fn finish(self) -> Tree {
		Tree {
			nodes: self.nodes,
			keys: self.keys,
			blobs: self.blobs,
			ints: self.ints,
			longs: self.longs,
		}
	}

	fn scalar(&mut self, tag: Tag, a: u32, b: u32, key: Option<&[u8]>) -> u32 {
		let index = self.nodes.len() as u32;
		let (key_off, key_len) = match key {
			Some(k) => {
				let off = self.keys.len() as u32;
				self.keys.extend_from_slice(k);
				(off, k.len().min(u16::MAX as usize) as u16)
			}
			None => (0, 0),
		};
		self.nodes.push(Node { tag, subtree: 1, a, b, key_off, key_len });
		index
	}

	fn blob(&mut self, tag: Tag, bytes: &[u8], key: Option<&[u8]>) -> u32 {
		let start = self.blobs.len() as u32;
		self.blobs.extend_from_slice(bytes);
		self.scalar(tag, start, bytes.len() as u32, key)
	}

	/// Reads one tag's payload and pushes its node. Compounds and lists are
	/// pushed as branches; the caller drives the frames.
	fn node<E: Encoding>(
		&mut self,
		r: &mut Reader<'_, E>,
		tag: Tag,
		key: Option<&[u8]>,
	) -> Result<u32> {
		let index = match tag {
			Tag::End => return Err(Error::InvalidTag { id: 0, offset: r.position() }),
			Tag::Byte => {
				let v = Source::byte(r)? as i8;
				self.scalar(Tag::Byte, v as u8 as u32, 0, key)
			}
			Tag::Short => {
				let v = E::read_i16(r)?;
				self.scalar(Tag::Short, v as u16 as u32, 0, key)
			}
			Tag::Int => {
				let v = E::read_i32(r)?;
				self.scalar(Tag::Int, v as u32, 0, key)
			}
			Tag::Long => {
				let v = E::read_i64(r)? as u64;
				self.scalar(Tag::Long, v as u32, (v >> 32) as u32, key)
			}
			Tag::Float => {
				let v = E::read_f32(r)?;
				self.scalar(Tag::Float, v.to_bits(), 0, key)
			}
			Tag::Double => {
				let v = E::read_f64(r)?;
				let bits = v.to_bits();
				self.scalar(Tag::Double, bits as u32, (bits >> 32) as u32, key)
			}
			Tag::ByteArray => {
				let n = r.count("byte array length", r.limits().max_string)? as usize;
				let data = r.take(n)?;
				self.blob(Tag::ByteArray, data, key)
			}
			Tag::String => {
				let data = r.string()?;
				self.blob(Tag::String, data, key)
			}
			Tag::IntArray => {
				let (count, data) =
					r.array_body("int array length", r.limits().max_array, E::INT_WIDTH, false)?;
				let start = self.ints.len() as u32;
				self.ints.reserve(count as usize);
				let mut rr = Reader::<E>::over(data);
				for _ in 0..count {
					self.ints.push(E::read_i32(&mut rr)?);
				}
				self.scalar(Tag::IntArray, start, count, key)
			}
			Tag::LongArray => {
				let (count, data) =
					r.array_body("long array length", r.limits().max_array, E::LONG_WIDTH, true)?;
				let start = self.longs.len() as u32;
				self.longs.reserve(count as usize);
				let mut rr = Reader::<E>::over(data);
				for _ in 0..count {
					self.longs.push(E::read_i64(&mut rr)?);
				}
				self.scalar(Tag::LongArray, start, count, key)
			}
			Tag::List => {
				let elem_id = Source::byte(r)?;
				let elem = Tag::from_u8(elem_id, r.position())?;
				let count = r.count("list length", r.limits().max_list)?;
				if elem == Tag::End && count != 0 {
					return Err(Error::EmptyListType { len: count as i32, offset: r.position() });
				}
				self.last_list_count = count;
				self.branch(Tag::List, elem as u32, count, key)
			}
			Tag::Compound => self.branch(Tag::Compound, 0, 0, key),
		};
		Ok(index)
	}

	fn branch(&mut self, tag: Tag, a: u32, b: u32, key: Option<&[u8]>) -> u32 {
		let index = self.nodes.len() as u32;
		let (key_off, key_len) = match key {
			Some(k) => {
				let off = self.keys.len() as u32;
				self.keys.extend_from_slice(k);
				(off, k.len().min(u16::MAX as usize) as u16)
			}
			None => (0, 0),
		};
		self.nodes.push(Node { tag, subtree: 0, a, b, key_off, key_len });
		index
	}

	fn close(&mut self, index: u32) {
		let span = (self.nodes.len() as u32) - index;
		self.nodes[index as usize].subtree = span;
	}

	fn value<E: Encoding>(&mut self, v: &Value<'_, E>, key: Option<&[u8]>) -> u32 {
		match v {
			Value::Byte(x) => self.scalar(Tag::Byte, *x as u8 as u32, 0, key),
			Value::Short(x) => self.scalar(Tag::Short, *x as u16 as u32, 0, key),
			Value::Int(x) => self.scalar(Tag::Int, *x as u32, 0, key),
			Value::Long(x) => {
				let bits = *x as u64;
				self.scalar(Tag::Long, bits as u32, (bits >> 32) as u32, key)
			}
			Value::Float(x) => self.scalar(Tag::Float, x.to_bits(), 0, key),
			Value::Double(x) => {
				let bits = x.to_bits();
				self.scalar(Tag::Double, bits as u32, (bits >> 32) as u32, key)
			}
			Value::ByteArray(d) => self.blob(Tag::ByteArray, d, key),
			Value::String(d) => self.blob(Tag::String, d, key),
			Value::IntArray(a) => {
				let start = self.ints.len() as u32;
				self.ints.extend(a.iter());
				self.scalar(Tag::IntArray, start, a.len() as u32, key)
			}
			Value::LongArray(a) => {
				let start = self.longs.len() as u32;
				self.longs.extend(a.iter());
				self.scalar(Tag::LongArray, start, a.len() as u32, key)
			}
			Value::List(l) => {
				let elem = l.elem_type();
				let index = self.branch(Tag::List, elem as u32, l.len() as u32, key);
				for item in l.iter() {
					self.value(&item, None);
				}
				self.close(index);
				index
			}
			Value::Compound(c) => {
				let index = self.branch(Tag::Compound, 0, 0, key);
				// Count as we go: `c.len()` on a borrowed compound is a full
				// walk, and this loop already visits every entry.
				let mut entries = 0u32;
				for (k, item) in c.iter() {
					self.value(&item, Some(k));
					entries += 1;
				}
				self.nodes[index as usize].b = entries;
				self.close(index);
				index
			}
		}
	}

	fn owned(&mut self, v: &Owned, key: Option<&[u8]>) -> u32 {
		match v {
			Owned::Byte(x) => self.scalar(Tag::Byte, *x as u8 as u32, 0, key),
			Owned::Short(x) => self.scalar(Tag::Short, *x as u16 as u32, 0, key),
			Owned::Int(x) => self.scalar(Tag::Int, *x as u32, 0, key),
			Owned::Long(x) => {
				let bits = *x as u64;
				self.scalar(Tag::Long, bits as u32, (bits >> 32) as u32, key)
			}
			Owned::Float(x) => self.scalar(Tag::Float, x.to_bits(), 0, key),
			Owned::Double(x) => {
				let bits = x.to_bits();
				self.scalar(Tag::Double, bits as u32, (bits >> 32) as u32, key)
			}
			Owned::ByteArray(d) => self.blob(Tag::ByteArray, d, key),
			Owned::String(d) => self.blob(Tag::String, d, key),
			Owned::IntArray(a) => {
				let start = self.ints.len() as u32;
				self.ints.extend_from_slice(a);
				self.scalar(Tag::IntArray, start, a.len() as u32, key)
			}
			Owned::LongArray(a) => {
				let start = self.longs.len() as u32;
				self.longs.extend_from_slice(a);
				self.scalar(Tag::LongArray, start, a.len() as u32, key)
			}
			Owned::List { elem, items } => {
				let elem = if items.is_empty() { Tag::End } else { *elem };
				let index = self.branch(Tag::List, elem as u32, items.len() as u32, key);
				for item in items {
					self.owned(item, None);
				}
				self.close(index);
				index
			}
			Owned::Compound(entries) => {
				let index = self.branch(Tag::Compound, 0, entries.len() as u32, key);
				for (k, item) in entries {
					self.owned(item, Some(k));
				}
				self.close(index);
				index
			}
		}
	}
}

impl NodeRef<'_> {
	/// Depth-first walk, used by the writer and by tests.
	pub(crate) fn emit<E: Encoding>(&self, out: &mut Vec<u8>, depth: u32) -> Result<()> {
		if depth > 10_000 {
			return Err(Error::DepthLimit { limit: 10_000, offset: out.len() });
		}
		let n = self.tree.node(self.index);
		match n.tag {
			Tag::End => return Err(Error::InvalidTag { id: 0, offset: out.len() }),
			Tag::Byte => out.push(n.a as u8),
			Tag::Short => E::write_i16(out, n.a as u16 as i16),
			Tag::Int => E::write_i32(out, n.a as i32),
			Tag::Long => E::write_i64(out, (n.a as u64 | ((n.b as u64) << 32)) as i64),
			Tag::Float => E::write_f32(out, f32::from_bits(n.a)),
			Tag::Double => E::write_f64(out, f64::from_bits(n.a as u64 | ((n.b as u64) << 32))),
			Tag::ByteArray => {
				E::write_count(out, n.b as i32)?;
				out.extend_from_slice(self.as_bytes().unwrap_or(&[]));
			}
			Tag::String => {
				E::write_str_len(out, n.b as u64)?;
				out.extend_from_slice(self.as_bytes().unwrap_or(&[]));
			}
			Tag::IntArray => {
				E::write_count(out, n.b as i32)?;
				for v in self.int_array().unwrap_or(&[]) {
					E::write_i32(out, *v);
				}
			}
			Tag::LongArray => {
				E::write_count(out, n.b as i32)?;
				for v in self.long_array().unwrap_or(&[]) {
					E::write_i64(out, *v);
				}
			}
			Tag::List => {
				let elem = self.elem_type().unwrap_or(Tag::End);
				out.push(elem as u8);
				E::write_count(out, self.len() as i32)?;
				for (_, child) in self.children() {
					if child.tag() != elem {
						return Err(Error::WrongType {
							key: "list element",
							expected: elem.name(),
							found: child.tag(),
						});
					}
					child.emit::<E>(out, depth + 1)?;
				}
			}
			Tag::Compound => {
				for (key, child) in self.children() {
					out.push(child.tag() as u8);
					E::write_str_len(out, key.len() as u64)?;
					out.extend_from_slice(key);
					child.emit::<E>(out, depth + 1)?;
				}
				out.push(0);
			}
		}
		Ok(())
	}
}
