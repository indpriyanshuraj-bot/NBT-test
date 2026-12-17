//! The borrowed, zero-copy reader and the views it hands back.
//!
//! Nothing here allocates. A compound is just the byte range of its payload; a
//! string is a slice into the caller's buffer; an int array is the raw bytes.
//! Iteration re-walks those bytes, which is the price of not building a tree.
//!
//! The trade is explicit: `Compound::get` is a linear scan, and `List::get(i)`
//! is O(i). Building an index or an owned tree is the caller's decision, made
//! by calling [`crate::arena`] or [`crate::owned`].

use crate::encoding::{Encoding, Source};
use crate::error::{Error, Result};
use crate::limits::Limits;
use crate::tag::Tag;
use std::marker::PhantomData;

/// A cursor over one NBT byte stream.
///
/// The lifetime `'a` is the input buffer's, and every value handed out borrows
/// from it, so a view can never outlive its bytes.
#[derive(Debug)]
pub struct Reader<'a, E: Encoding> {
	buf: &'a [u8],
	pos: usize,
	depth: u32,
	limits: Limits,
	_e: PhantomData<E>,
}

impl<'a, E: Encoding> Source for Reader<'a, E> {
	#[inline]
	fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
		let slice = self.take(N)?;
		let mut out = [0u8; N];
		// Lengths are equal by construction: take returned exactly N bytes.
		out.copy_from_slice(slice);
		Ok(out)
	}

	#[inline]
	fn byte(&mut self) -> Result<u8> {
		Ok(Source::fixed::<1>(self)?[0])
	}

	#[inline]
	fn offset(&self) -> usize {
		self.pos
	}
}

impl<'a, E: Encoding> Reader<'a, E> {
	/// Checked limits, the default for untrusted input.
	pub fn new(buf: &'a [u8]) -> Reader<'a, E> {
		Reader::with_limits(buf, Limits::CHECKED)
	}

	/// Trusted limits: no caps, no UTF-8 checks. For files you produced.
	pub fn trusted(buf: &'a [u8]) -> Reader<'a, E> {
		Reader::with_limits(buf, Limits::TRUSTED)
	}

	pub fn with_limits(buf: &'a [u8], limits: Limits) -> Reader<'a, E> {
		Reader { buf, pos: 0, depth: 0, limits: limits.clamped_to(buf.len()), _e: PhantomData }
	}

	/// A reader over an already-validated payload range.
	pub(crate) fn over(data: &'a [u8]) -> Reader<'a, E> {
		Reader::with_limits(data, Limits::CHECKED)
	}

	/// Byte offset of the cursor.
	#[inline]
	pub fn position(&self) -> usize {
		self.pos
	}

	#[inline]
	pub fn remaining(&self) -> usize {
		self.buf.len() - self.pos
	}

	#[inline]
	pub fn limits(&self) -> Limits {
		self.limits
	}

	#[inline]
	pub fn encoding() -> &'static str {
		E::NAME
	}

	// ---- primitives -------------------------------------------------------

	#[inline]
	pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8]> {
		let end = match self.pos.checked_add(n) {
			Some(end) => end,
			None => {
				return Err(Error::LengthOverflow {
					what: "byte range",
					value: -1,
					offset: self.pos,
				})
			}
		};
		if end > self.buf.len() {
			return Err(Error::UnexpectedEof {
				offset: self.pos,
				needed: n,
				available: self.buf.len() - self.pos,
			});
		}
		let slice = &self.buf[self.pos..end];
		self.pos = end;
		Ok(slice)
	}

	#[inline]
	pub(crate) fn string(&mut self) -> Result<&'a [u8]> {
		let len = E::read_str_len(self)?;
		if len > self.limits.max_string as u64 {
			return Err(Error::LimitExceeded {
				what: "string length",
				limit: self.limits.max_string,
				found: len.min(u32::MAX as u64) as u32,
				offset: self.pos,
			});
		}
		let len = len as usize;
		let bytes = self.take(len)?;
		if self.limits.require_utf8 && std::str::from_utf8(bytes).is_err() {
			return Err(Error::InvalidUtf8 { offset: self.pos - len });
		}
		Ok(bytes)
	}

	/// Reads a count, rejecting negatives and anything above `limit`.
	#[inline]
	pub(crate) fn count(&mut self, what: &'static str, limit: u32) -> Result<u32> {
		let offset = self.pos;
		let raw = E::read_count(self)?;
		if raw < 0 {
			return Err(Error::NegativeLength { what, value: raw, offset });
		}
		let value = raw as u32;
		if value > limit {
			return Err(Error::LimitExceeded { what, limit, found: value, offset });
		}
		Ok(value)
	}

	/// Reads a count and converts it to a byte length, refusing overflow.
	#[inline]
	fn count_bytes(&mut self, what: &'static str, limit: u32, width: usize) -> Result<usize> {
		let n = self.count(what, limit)? as usize;
		match n.checked_mul(width) {
			Some(bytes) => Ok(bytes),
			None => Err(Error::LengthOverflow { what, value: n as i32, offset: self.pos }),
		}
	}

	#[inline]
	fn enter(&mut self) -> Result<()> {
		self.depth += 1;
		if self.depth > self.limits.max_depth {
			return Err(Error::DepthLimit { limit: self.limits.max_depth, offset: self.pos });
		}
		Ok(())
	}

	#[inline]
	fn leave(&mut self) {
		self.depth -= 1;
	}

	// ---- structure --------------------------------------------------------

	/// Parses the root tag. Bedrock allows a list at the root as well as a
	/// compound; anything else is rejected.
	pub fn read_root(&mut self) -> Result<Named<'a, E>> {
		let offset = self.pos;
		let id = Source::byte(self)?;
		let tag = Tag::from_u8(id, offset)?;
		if !matches!(tag, Tag::Compound | Tag::List) {
			return Err(Error::BadRoot { found: tag, offset });
		}
		let name = self.string()?;
		let value = self.value(tag)?;
		let consumed = self.pos;
		Ok(Named { name, value, consumed })
	}

	/// Walks the root tag without building any value.
	pub fn skip_root(&mut self) -> Result<usize> {
		let offset = self.pos;
		let id = Source::byte(self)?;
		let tag = Tag::from_u8(id, offset)?;
		self.string()?;
		self.skip_value(tag)?;
		Ok(self.pos)
	}

	fn value(&mut self, tag: Tag) -> Result<Value<'a, E>> {
		match tag {
			Tag::End => Err(Error::InvalidTag { id: 0, offset: self.pos }),
			Tag::Byte => Ok(Value::Byte(Source::byte(self)? as i8)),
			Tag::Short => Ok(Value::Short(E::read_i16(self)?)),
			Tag::Int => Ok(Value::Int(E::read_i32(self)?)),
			Tag::Long => Ok(Value::Long(E::read_i64(self)?)),
			Tag::Float => Ok(Value::Float(E::read_f32(self)?)),
			Tag::Double => Ok(Value::Double(E::read_f64(self)?)),
			Tag::ByteArray => {
				let n = self.count("byte array length", self.limits.max_string)? as usize;
				Ok(Value::ByteArray(self.take(n)?))
			}
			Tag::String => Ok(Value::String(self.string()?)),
			Tag::List => {
				let (elem, count, data) = self.list_body()?;
				Ok(Value::List(List { elem, count, data, _e: PhantomData }))
			}
			Tag::Compound => {
				let data = self.compound_body()?;
				Ok(Value::Compound(Compound { data, _e: PhantomData }))
			}
			Tag::IntArray => {
				let (count, data) = self.array_body("int array length", self.limits.max_array, E::INT_WIDTH, false)?;
				Ok(Value::IntArray(IntArray { data, count, _e: PhantomData }))
			}
			Tag::LongArray => {
				let (count, data) = self.array_body("long array length", self.limits.max_array, E::LONG_WIDTH, true)?;
				Ok(Value::LongArray(LongArray { data, count, _e: PhantomData }))
			}
		}
	}

	fn skip_value(&mut self, tag: Tag) -> Result<()> {
		match tag {
			Tag::End => Err(Error::InvalidTag { id: 0, offset: self.pos }),
			Tag::Byte => {
				Source::byte(self)?;
				Ok(())
			}
			Tag::Short => {
				E::read_i16(self)?;
				Ok(())
			}
			Tag::Int => {
				E::read_i32(self)?;
				Ok(())
			}
			Tag::Long => {
				E::read_i64(self)?;
				Ok(())
			}
			Tag::Float => {
				E::read_f32(self)?;
				Ok(())
			}
			Tag::Double => {
				E::read_f64(self)?;
				Ok(())
			}
			Tag::ByteArray => {
				let n = self.count("byte array length", self.limits.max_string)? as usize;
				self.take(n).map(drop)
			}
			Tag::String => self.string().map(drop),
			Tag::List => self.list_body().map(drop),
			Tag::Compound => self.compound_body().map(drop),
			Tag::IntArray => self
				.array_body("int array length", self.limits.max_array, E::INT_WIDTH, false)
				.map(drop),
			Tag::LongArray => self
				.array_body("long array length", self.limits.max_array, E::LONG_WIDTH, true)
				.map(drop),
		}
	}

	/// Array payload. When the element width is known at compile time the whole
	/// array is one slice; for varint elements it has to be walked, because the
	/// width depends on the bits.
	pub(crate) fn array_body(
		&mut self,
		what: &'static str,
		limit: u32,
		width: usize,
		long: bool,
	) -> Result<(u32, &'a [u8])> {
		if width != 0 {
			let bytes = self.count_bytes(what, limit, width)?;
			let count = (bytes / width) as u32;
			let data = self.take(bytes)?;
			return Ok((count, data));
		}
		let count = self.count(what, limit)?;
		let start = self.pos;
		for _ in 0..count {
			if long {
				E::read_i64(self)?;
			} else {
				E::read_i32(self)?;
			}
		}
		Ok((count, &self.buf[start..self.pos]))
	}

	/// Returns `(element type, count, payload bytes)`.
	fn list_body(&mut self) -> Result<(Tag, u32, &'a [u8])> {
		let offset = self.pos;
		let elem_id = Source::byte(self)?;
		let elem = Tag::from_u8(elem_id, offset)?;
		let count = self.count("list length", self.limits.max_list)?;
		if elem == Tag::End {
			if count != 0 {
				return Err(Error::EmptyListType { len: count as i32, offset });
			}
			return Ok((elem, 0, &[]));
		}
		let start = self.pos;
		self.enter()?;
		match width_of::<E>(elem) {
			// A list of scalars is one block: skip it with a single bounds
			// check instead of one per element. This is the difference between
			// 4,864 int reads and one 19 KB jump.
			Some(width) => {
				let bytes = (count as u64)
					.checked_mul(width as u64)
					.and_then(|n| usize::try_from(n).ok())
					.ok_or(Error::LengthOverflow {
						what: "list payload",
						value: count as i32,
						offset: start,
					})?;
				self.take(bytes)?;
			}
			None => {
				for _ in 0..count {
					self.skip_value(elem)?;
				}
			}
		}
		self.leave();
		Ok((elem, count, &self.buf[start..self.pos]))
	}

	/// Returns the payload bytes, including the trailing end marker.
	fn compound_body(&mut self) -> Result<&'a [u8]> {
		let start = self.pos;
		self.enter()?;
		let mut entries: u32 = 0;
		loop {
			let offset = self.pos;
			let id = Source::byte(self)?;
			if id == 0 {
				break;
			}
			let tag = Tag::from_u8(id, offset)?;
			self.string()?;
			self.skip_value(tag)?;
			entries += 1;
			if entries > self.limits.max_compound {
				return Err(Error::LimitExceeded {
					what: "compound entries",
					limit: self.limits.max_compound,
					found: entries,
					offset,
				});
			}
		}
		self.leave();
		Ok(&self.buf[start..self.pos])
	}
}

/// A root tag: its name, its value, and how many bytes it occupied.
#[derive(Clone, Copy, Debug)]
pub struct Named<'a, E: Encoding> {
	pub name: &'a [u8],
	pub value: Value<'a, E>,
	pub consumed: usize,
}

impl<'a, E: Encoding> Named<'a, E> {
	pub fn as_compound(&self) -> Option<Compound<'a, E>> {
		match self.value {
			Value::Compound(c) => Some(c),
			_ => None,
		}
	}

	/// The name as text. Bedrock names are UTF-8; an invalid name is an error
	/// rather than a lossy conversion, because callers match on it.
	pub fn name_str(&self) -> Result<&'a str> {
		std::str::from_utf8(self.name).map_err(|_| Error::InvalidUtf8 { offset: 0 })
	}
}

/// One NBT value, borrowed from the input.
#[derive(Clone, Copy, Debug)]
pub enum Value<'a, E: Encoding> {
	Byte(i8),
	Short(i16),
	Int(i32),
	Long(i64),
	Float(f32),
	Double(f64),
	ByteArray(&'a [u8]),
	String(&'a [u8]),
	List(List<'a, E>),
	Compound(Compound<'a, E>),
	IntArray(IntArray<'a, E>),
	LongArray(LongArray<'a, E>),
}

impl<'a, E: Encoding> Value<'a, E> {
	pub fn tag(&self) -> Tag {
		match self {
			Value::Byte(_) => Tag::Byte,
			Value::Short(_) => Tag::Short,
			Value::Int(_) => Tag::Int,
			Value::Long(_) => Tag::Long,
			Value::Float(_) => Tag::Float,
			Value::Double(_) => Tag::Double,
			Value::ByteArray(_) => Tag::ByteArray,
			Value::String(_) => Tag::String,
			Value::List(_) => Tag::List,
			Value::Compound(_) => Tag::Compound,
			Value::IntArray(_) => Tag::IntArray,
			Value::LongArray(_) => Tag::LongArray,
		}
	}

	pub fn as_compound(&self) -> Option<Compound<'a, E>> {
		match self {
			Value::Compound(c) => Some(*c),
			_ => None,
		}
	}

	pub fn as_list(&self) -> Option<List<'a, E>> {
		match self {
			Value::List(l) => Some(*l),
			_ => None,
		}
	}

	pub fn as_bytes(&self) -> Option<&'a [u8]> {
		match self {
			Value::String(s) => Some(s),
			Value::ByteArray(b) => Some(b),
			_ => None,
		}
	}

	pub fn as_str(&self) -> Result<&'a str> {
		match self {
			Value::String(s) => std::str::from_utf8(s).map_err(|_| Error::InvalidUtf8 { offset: 0 }),
			other => Err(Error::WrongType { key: "value", expected: "string", found: other.tag() }),
		}
	}

	pub fn as_i32(&self) -> Option<i32> {
		match self {
			Value::Int(v) => Some(*v),
			Value::Short(v) => Some(*v as i32),
			Value::Byte(v) => Some(*v as i32),
			_ => None,
		}
	}

	pub fn as_i64(&self) -> Option<i64> {
		match self {
			Value::Long(v) => Some(*v),
			Value::Int(v) => Some(*v as i64),
			Value::Short(v) => Some(*v as i64),
			Value::Byte(v) => Some(*v as i64),
			_ => None,
		}
	}

	pub fn as_f64(&self) -> Option<f64> {
		match self {
			Value::Double(v) => Some(*v),
			Value::Float(v) => Some(*v as f64),
			_ => None,
		}
	}
}

/// A compound, held as the byte range of its payload.
#[derive(Clone, Copy, Debug)]
pub struct Compound<'a, E: Encoding> {
	data: &'a [u8],
	_e: PhantomData<E>,
}

impl<'a, E: Encoding> Compound<'a, E> {
	/// Raw payload bytes, including the trailing end marker.
	pub fn as_bytes(&self) -> &'a [u8] {
		self.data
	}

	pub fn iter(&self) -> Iter<'a, E> {
		Iter { r: Some(Reader::over(self.data)), done: false }
	}

	/// Linear lookup. Small compounds are the common case; a compound with tens
	/// of thousands of keys wants an index, which is the arena's job.
	pub fn get(&self, key: &str) -> Option<Value<'a, E>> {
		self.get_bytes(key.as_bytes())
	}

	pub fn get_bytes(&self, key: &[u8]) -> Option<Value<'a, E>> {
		let mut r = Reader::over(self.data);
		loop {
			let offset = r.pos;
			let id = Source::byte(&mut r).ok()?;
			if id == 0 {
				return None;
			}
			let tag = Tag::from_u8(id, offset).ok()?;
			let name = r.string().ok()?;
			if name == key {
				return r.value(tag).ok();
			}
			r.skip_value(tag).ok()?;
		}
	}

	/// Number of entries. O(n): the count is not stored in the format.
	pub fn len(&self) -> usize {
		self.iter().count()
	}

	pub fn is_empty(&self) -> bool {
		self.len() == 0
	}

	/// Required key with a required shape, for format layers that know what
	/// they expect.
	pub fn require(&self, key: &'static str) -> Result<Value<'a, E>> {
		self.get(key).ok_or(Error::MissingKey { key })
	}

	pub fn require_compound(&self, key: &'static str) -> Result<Compound<'a, E>> {
		let v = self.require(key)?;
		v.as_compound().ok_or(Error::WrongType { key, expected: "compound", found: v.tag() })
	}

	pub fn require_list(&self, key: &'static str) -> Result<List<'a, E>> {
		let v = self.require(key)?;
		v.as_list().ok_or(Error::WrongType { key, expected: "list", found: v.tag() })
	}

	pub fn require_i32(&self, key: &'static str) -> Result<i32> {
		let v = self.require(key)?;
		v.as_i32().ok_or(Error::WrongType { key, expected: "int", found: v.tag() })
	}

	pub fn require_str(&self, key: &'static str) -> Result<&'a str> {
		let v = self.require(key)?;
		match v {
			Value::String(s) => std::str::from_utf8(s).map_err(|_| Error::InvalidUtf8 { offset: 0 }),
			other => Err(Error::WrongType { key, expected: "string", found: other.tag() }),
		}
	}
}

#[derive(Debug)]
pub struct Iter<'a, E: Encoding> {
	r: Option<Reader<'a, E>>,
	done: bool,
}

impl<'a, E: Encoding> Iterator for Iter<'a, E> {
	type Item = (&'a [u8], Value<'a, E>);

	fn next(&mut self) -> Option<Self::Item> {
		if self.done {
			return None;
		}
		let r = self.r.as_mut()?;
		let offset = r.pos;
		let id = match Source::byte(r) {
			Ok(id) => id,
			Err(_) => {
				self.done = true;
				return None;
			}
		};
		if id == 0 {
			self.done = true;
			return None;
		}
		let tag = match Tag::from_u8(id, offset) {
			Ok(t) => t,
			Err(_) => {
				self.done = true;
				return None;
			}
		};
		let name = match r.string() {
			Ok(n) => n,
			Err(_) => {
				self.done = true;
				return None;
			}
		};
		match r.value(tag) {
			Ok(v) => Some((name, v)),
			Err(_) => {
				self.done = true;
				None
			}
		}
	}
}

/// A list, held as the byte range of its payload plus its element type.
#[derive(Clone, Copy, Debug)]
pub struct List<'a, E: Encoding> {
	elem: Tag,
	count: u32,
	data: &'a [u8],
	_e: PhantomData<E>,
}

impl<'a, E: Encoding> List<'a, E> {
	pub fn elem_type(&self) -> Tag {
		self.elem
	}

	#[inline]
	pub fn len(&self) -> usize {
		self.count as usize
	}

	#[inline]
	pub fn is_empty(&self) -> bool {
		self.count == 0
	}

	pub fn as_bytes(&self) -> &'a [u8] {
		self.data
	}

	pub fn iter(&self) -> ListIter<'a, E> {
		ListIter {
			r: if self.count == 0 { None } else { Some(Reader::over(self.data)) },
			elem: self.elem,
			left: self.count,
		}
	}

	/// O(i): walks the first `i` elements to reach the one you asked for.
	pub fn get(&self, index: usize) -> Option<Value<'a, E>> {
		if index >= self.count as usize {
			return None;
		}
		self.iter().nth(index)
	}
}

#[derive(Debug)]
pub struct ListIter<'a, E: Encoding> {
	r: Option<Reader<'a, E>>,
	elem: Tag,
	left: u32,
}

impl<'a, E: Encoding> Iterator for ListIter<'a, E> {
	type Item = Value<'a, E>;

	fn next(&mut self) -> Option<Self::Item> {
		if self.left == 0 {
			return None;
		}
		let r = self.r.as_mut()?;
		let v = r.value(self.elem).ok()?;
		self.left -= 1;
		Some(v)
	}

	fn size_hint(&self) -> (usize, Option<usize>) {
		let n = self.left as usize;
		(n, Some(n))
	}
}

impl<'a, E: Encoding> ExactSizeIterator for ListIter<'a, E> {}

/// An int array. Fixed-width encodings keep the raw bytes and index straight
/// into them; varint encodings walk from the start, because element width
/// depends on the value.
#[derive(Clone, Copy, Debug)]
pub struct IntArray<'a, E: Encoding> {
	data: &'a [u8],
	count: u32,
	_e: PhantomData<E>,
}

impl<'a, E: Encoding> IntArray<'a, E> {
	#[inline]
	pub fn len(&self) -> usize {
		self.count as usize
	}

	#[inline]
	pub fn is_empty(&self) -> bool {
		self.count == 0
	}

	pub fn as_bytes(&self) -> &'a [u8] {
		self.data
	}

	#[inline]
	pub fn get(&self, index: usize) -> Option<i32> {
		if index >= self.count as usize {
			return None;
		}
		if E::INT_WIDTH != 0 {
			let start = index * E::INT_WIDTH;
			let mut r = Reader::<'_, E>::over(&self.data[start..]);
			return E::read_i32(&mut r).ok();
		}
		let mut r = Reader::<'_, E>::over(self.data);
		for _ in 0..index {
			E::read_i32(&mut r).ok()?;
		}
		E::read_i32(&mut r).ok()
	}

	pub fn iter(&self) -> IntIter<'a, E> {
		IntIter { r: Reader::over(self.data), left: self.count }
	}

	pub fn to_vec(&self) -> Vec<i32> {
		self.iter().collect()
	}
}

#[derive(Debug)]
pub struct IntIter<'a, E: Encoding> {
	r: Reader<'a, E>,
	left: u32,
}

impl<'a, E: Encoding> Iterator for IntIter<'a, E> {
	type Item = i32;

	fn next(&mut self) -> Option<i32> {
		if self.left == 0 {
			return None;
		}
		let v = E::read_i32(&mut self.r).ok()?;
		self.left -= 1;
		Some(v)
	}

	fn size_hint(&self) -> (usize, Option<usize>) {
		let n = self.left as usize;
		(n, Some(n))
	}
}

impl<'a, E: Encoding> ExactSizeIterator for IntIter<'a, E> {}

/// A long array.
#[derive(Clone, Copy, Debug)]
pub struct LongArray<'a, E: Encoding> {
	data: &'a [u8],
	count: u32,
	_e: PhantomData<E>,
}

impl<'a, E: Encoding> LongArray<'a, E> {
	#[inline]
	pub fn len(&self) -> usize {
		self.count as usize
	}

	#[inline]
	pub fn is_empty(&self) -> bool {
		self.count == 0
	}

	pub fn as_bytes(&self) -> &'a [u8] {
		self.data
	}

	#[inline]
	pub fn get(&self, index: usize) -> Option<i64> {
		if index >= self.count as usize {
			return None;
		}
		if E::LONG_WIDTH != 0 {
			let start = index * E::LONG_WIDTH;
			let mut r = Reader::<'_, E>::over(&self.data[start..]);
			return E::read_i64(&mut r).ok();
		}
		let mut r = Reader::<'_, E>::over(self.data);
		for _ in 0..index {
			E::read_i64(&mut r).ok()?;
		}
		E::read_i64(&mut r).ok()
	}

	pub fn iter(&self) -> LongIter<'a, E> {
		LongIter { r: Reader::over(self.data), left: self.count }
	}

	pub fn to_vec(&self) -> Vec<i64> {
		self.iter().collect()
	}
}

#[derive(Debug)]
pub struct LongIter<'a, E: Encoding> {
	r: Reader<'a, E>,
	left: u32,
}

impl<'a, E: Encoding> Iterator for LongIter<'a, E> {
	type Item = i64;

	fn next(&mut self) -> Option<i64> {
		if self.left == 0 {
			return None;
		}
		let v = E::read_i64(&mut self.r).ok()?;
		self.left -= 1;
		Some(v)
	}

	fn size_hint(&self) -> (usize, Option<usize>) {
		let n = self.left as usize;
		(n, Some(n))
	}
}

impl<'a, E: Encoding> ExactSizeIterator for LongIter<'a, E> {}

/// Payload width of a list element, when it is the same for every element.
///
/// Ints and longs are fixed width on disk but varint on the wire, so this has to
/// know the encoding as well as the tag.
#[inline]
fn width_of<E: Encoding>(tag: Tag) -> Option<usize> {
	match tag {
		Tag::Int => (E::INT_WIDTH != 0).then_some(E::INT_WIDTH),
		Tag::Long => (E::LONG_WIDTH != 0).then_some(E::LONG_WIDTH),
		_ => tag.fixed_width(),
	}
}

/// Parse a root tag with checked limits, requiring that the root consumes the
/// whole input.
pub fn parse<'a, E: Encoding>(buf: &'a [u8]) -> Result<Named<'a, E>> {
	parse_with::<E>(buf, Limits::CHECKED)
}

pub fn parse_with<'a, E: Encoding>(buf: &'a [u8], limits: Limits) -> Result<Named<'a, E>> {
	let mut r = Reader::with_limits(buf, limits);
	let named = r.read_root()?;
	if limits.exact_root && named.consumed != buf.len() {
		return Err(Error::TrailingBytes { consumed: named.consumed, total: buf.len() });
	}
	Ok(named)
}
