//! Byte order, as a compile-time parameter.
//!
//! Three wire formats, all monomorphised, so a `Reader<Le>` has no per-field
//! branch on endianness:
//!
//! * [`Le`] — Bedrock on disk: `.mcstructure`, LevelDB values, `level.dat`.
//! * [`Be`] — Java Edition.
//! * [`LeVarint`] — Bedrock's network dialect: zigzag varints for ints, longs,
//!   counts and array elements, unsigned varints for string lengths, everything
//!   else little endian.
//!
//! # Why the trait looks like this
//!
//! A fixed-width encoding can hand back a slice; a varint cannot, because a
//! value's width depends on its bits. So the trait reads through a [`Source`]
//! rather than taking a slice, and it declares `INT_WIDTH` / `LONG_WIDTH` so
//! callers can take a bulk-copy path when the width is known at compile time.

use crate::error::{Error, Result};

/// A cursor that an encoding reads from.
pub trait Source {
	/// Exactly `N` bytes.
	fn fixed<const N: usize>(&mut self) -> Result<[u8; N]>;
	/// One byte.
	fn byte(&mut self) -> Result<u8>;
	/// Current position, for error messages.
	fn offset(&self) -> usize;
}

/// A wire format.
pub trait Encoding: Copy + 'static + Send + Sync {
	const NAME: &'static str;
	/// Bytes per int array element, or 0 when elements are variable width.
	const INT_WIDTH: usize;
	/// Bytes per long array element, or 0 when elements are variable width.
	const LONG_WIDTH: usize;

	fn read_i16<R: Source>(r: &mut R) -> Result<i16>;
	fn read_i32<R: Source>(r: &mut R) -> Result<i32>;
	fn read_i64<R: Source>(r: &mut R) -> Result<i64>;
	fn read_f32<R: Source>(r: &mut R) -> Result<f32>;
	fn read_f64<R: Source>(r: &mut R) -> Result<f64>;
	/// Length prefix of a string or byte array.
	fn read_str_len<R: Source>(r: &mut R) -> Result<u64>;
	/// Count prefix of a list or array. Signed: the reader rejects negatives.
	fn read_count<R: Source>(r: &mut R) -> Result<i32>;

	fn write_i16(out: &mut Vec<u8>, v: i16);
	fn write_i32(out: &mut Vec<u8>, v: i32);
	fn write_i64(out: &mut Vec<u8>, v: i64);
	fn write_f32(out: &mut Vec<u8>, v: f32);
	fn write_f64(out: &mut Vec<u8>, v: f64);
	fn write_str_len(out: &mut Vec<u8>, n: u64) -> Result<()>;
	fn write_count(out: &mut Vec<u8>, n: i32) -> Result<()>;
}

// ---------------------------------------------------------------------------
// Varint primitives
// ---------------------------------------------------------------------------

/// Unsigned LEB128. `max_bytes` bounds the loop so a stream of 0x80 cannot spin.
fn read_uvarint<R: Source>(r: &mut R, max_bytes: u32) -> Result<u64> {
	let mut out = 0u64;
	let mut shift = 0u32;
	for _ in 0..max_bytes {
		let b = r.byte()?;
		out |= ((b & 0x7f) as u64) << shift;
		if b & 0x80 == 0 {
			return Ok(out);
		}
		shift += 7;
	}
	Err(Error::VarIntTooLong { offset: r.offset() })
}

#[inline]
fn zigzag_decode32(u: u32) -> i32 {
	((u >> 1) as i32) ^ -((u & 1) as i32)
}

#[inline]
fn zigzag_decode64(u: u64) -> i64 {
	((u >> 1) as i64) ^ -((u & 1) as i64)
}

#[inline]
fn zigzag_encode32(v: i32) -> u32 {
	((v << 1) ^ (v >> 31)) as u32
}

#[inline]
fn zigzag_encode64(v: i64) -> u64 {
	((v << 1) ^ (v >> 63)) as u64
}

fn write_uvarint(out: &mut Vec<u8>, mut v: u64) {
	loop {
		let b = (v & 0x7f) as u8;
		v >>= 7;
		if v == 0 {
			out.push(b);
			return;
		}
		out.push(b | 0x80);
	}
}

// ---------------------------------------------------------------------------
// Little endian
// ---------------------------------------------------------------------------

/// Little endian. Bedrock's on-disk encoding.
#[derive(Clone, Copy, Debug, Default)]
pub struct Le;

impl Encoding for Le {
	const NAME: &'static str = "little-endian";
	const INT_WIDTH: usize = 4;
	const LONG_WIDTH: usize = 8;

	#[inline]
	fn read_i16<R: Source>(r: &mut R) -> Result<i16> {
		Ok(i16::from_le_bytes(r.fixed::<2>()?))
	}
	#[inline]
	fn read_i32<R: Source>(r: &mut R) -> Result<i32> {
		Ok(i32::from_le_bytes(r.fixed::<4>()?))
	}
	#[inline]
	fn read_i64<R: Source>(r: &mut R) -> Result<i64> {
		Ok(i64::from_le_bytes(r.fixed::<8>()?))
	}
	#[inline]
	fn read_f32<R: Source>(r: &mut R) -> Result<f32> {
		// Through the bit pattern, never arithmetic: keeps NaN payloads and -0.0.
		Ok(f32::from_bits(u32::from_le_bytes(r.fixed::<4>()?)))
	}
	#[inline]
	fn read_f64<R: Source>(r: &mut R) -> Result<f64> {
		Ok(f64::from_bits(u64::from_le_bytes(r.fixed::<8>()?)))
	}
	#[inline]
	fn read_str_len<R: Source>(r: &mut R) -> Result<u64> {
		Ok(u16::from_le_bytes(r.fixed::<2>()?) as u64)
	}
	#[inline]
	fn read_count<R: Source>(r: &mut R) -> Result<i32> {
		Ok(i32::from_le_bytes(r.fixed::<4>()?))
	}

	#[inline]
	fn write_i16(out: &mut Vec<u8>, v: i16) {
		out.extend_from_slice(&v.to_le_bytes());
	}
	#[inline]
	fn write_i32(out: &mut Vec<u8>, v: i32) {
		out.extend_from_slice(&v.to_le_bytes());
	}
	#[inline]
	fn write_i64(out: &mut Vec<u8>, v: i64) {
		out.extend_from_slice(&v.to_le_bytes());
	}
	#[inline]
	fn write_f32(out: &mut Vec<u8>, v: f32) {
		out.extend_from_slice(&v.to_bits().to_le_bytes());
	}
	#[inline]
	fn write_f64(out: &mut Vec<u8>, v: f64) {
		out.extend_from_slice(&v.to_bits().to_le_bytes());
	}
	#[inline]
	fn write_str_len(out: &mut Vec<u8>, n: u64) -> Result<()> {
		if n > u16::MAX as u64 {
			return Err(Error::LimitExceeded {
				what: "string length",
				limit: u16::MAX as u32,
				found: n.min(u32::MAX as u64) as u32,
				offset: out.len(),
			});
		}
		out.extend_from_slice(&(n as u16).to_le_bytes());
		Ok(())
	}
	#[inline]
	fn write_count(out: &mut Vec<u8>, n: i32) -> Result<()> {
		out.extend_from_slice(&n.to_le_bytes());
		Ok(())
	}
}

// ---------------------------------------------------------------------------
// Big endian
// ---------------------------------------------------------------------------

/// Big endian. Java Edition.
#[derive(Clone, Copy, Debug, Default)]
pub struct Be;

impl Encoding for Be {
	const NAME: &'static str = "big-endian";
	const INT_WIDTH: usize = 4;
	const LONG_WIDTH: usize = 8;

	#[inline]
	fn read_i16<R: Source>(r: &mut R) -> Result<i16> {
		Ok(i16::from_be_bytes(r.fixed::<2>()?))
	}
	#[inline]
	fn read_i32<R: Source>(r: &mut R) -> Result<i32> {
		Ok(i32::from_be_bytes(r.fixed::<4>()?))
	}
	#[inline]
	fn read_i64<R: Source>(r: &mut R) -> Result<i64> {
		Ok(i64::from_be_bytes(r.fixed::<8>()?))
	}
	#[inline]
	fn read_f32<R: Source>(r: &mut R) -> Result<f32> {
		Ok(f32::from_bits(u32::from_be_bytes(r.fixed::<4>()?)))
	}
	#[inline]
	fn read_f64<R: Source>(r: &mut R) -> Result<f64> {
		Ok(f64::from_bits(u64::from_be_bytes(r.fixed::<8>()?)))
	}
	#[inline]
	fn read_str_len<R: Source>(r: &mut R) -> Result<u64> {
		Ok(u16::from_be_bytes(r.fixed::<2>()?) as u64)
	}
	#[inline]
	fn read_count<R: Source>(r: &mut R) -> Result<i32> {
		Ok(i32::from_be_bytes(r.fixed::<4>()?))
	}

	#[inline]
	fn write_i16(out: &mut Vec<u8>, v: i16) {
		out.extend_from_slice(&v.to_be_bytes());
	}
	#[inline]
	fn write_i32(out: &mut Vec<u8>, v: i32) {
		out.extend_from_slice(&v.to_be_bytes());
	}
	#[inline]
	fn write_i64(out: &mut Vec<u8>, v: i64) {
		out.extend_from_slice(&v.to_be_bytes());
	}
	#[inline]
	fn write_f32(out: &mut Vec<u8>, v: f32) {
		out.extend_from_slice(&v.to_bits().to_be_bytes());
	}
	#[inline]
	fn write_f64(out: &mut Vec<u8>, v: f64) {
		out.extend_from_slice(&v.to_bits().to_be_bytes());
	}
	#[inline]
	fn write_str_len(out: &mut Vec<u8>, n: u64) -> Result<()> {
		if n > u16::MAX as u64 {
			return Err(Error::LimitExceeded {
				what: "string length",
				limit: u16::MAX as u32,
				found: n.min(u32::MAX as u64) as u32,
				offset: out.len(),
			});
		}
		out.extend_from_slice(&(n as u16).to_be_bytes());
		Ok(())
	}
	#[inline]
	fn write_count(out: &mut Vec<u8>, n: i32) -> Result<()> {
		out.extend_from_slice(&n.to_be_bytes());
		Ok(())
	}
}

// ---------------------------------------------------------------------------
// Little endian, varints
// ---------------------------------------------------------------------------

/// Bedrock's network dialect.
///
/// Ints, longs, counts and array elements are zigzag varints; string lengths are
/// unsigned varints; shorts, floats and doubles stay fixed little endian. Tag ids
/// and names are unchanged.
#[derive(Clone, Copy, Debug, Default)]
pub struct LeVarint;

impl Encoding for LeVarint {
	const NAME: &'static str = "little-endian varint";
	const INT_WIDTH: usize = 0;
	const LONG_WIDTH: usize = 0;

	#[inline]
	fn read_i16<R: Source>(r: &mut R) -> Result<i16> {
		Ok(i16::from_le_bytes(r.fixed::<2>()?))
	}
	#[inline]
	fn read_i32<R: Source>(r: &mut R) -> Result<i32> {
		Ok(zigzag_decode32(read_uvarint(r, 5)? as u32))
	}
	#[inline]
	fn read_i64<R: Source>(r: &mut R) -> Result<i64> {
		Ok(zigzag_decode64(read_uvarint(r, 10)?))
	}
	#[inline]
	fn read_f32<R: Source>(r: &mut R) -> Result<f32> {
		Ok(f32::from_bits(u32::from_le_bytes(r.fixed::<4>()?)))
	}
	#[inline]
	fn read_f64<R: Source>(r: &mut R) -> Result<f64> {
		Ok(f64::from_bits(u64::from_le_bytes(r.fixed::<8>()?)))
	}
	#[inline]
	fn read_str_len<R: Source>(r: &mut R) -> Result<u64> {
		read_uvarint(r, 5)
	}
	#[inline]
	fn read_count<R: Source>(r: &mut R) -> Result<i32> {
		Ok(zigzag_decode32(read_uvarint(r, 5)? as u32))
	}

	#[inline]
	fn write_i16(out: &mut Vec<u8>, v: i16) {
		out.extend_from_slice(&v.to_le_bytes());
	}
	#[inline]
	fn write_i32(out: &mut Vec<u8>, v: i32) {
		write_uvarint(out, zigzag_encode32(v) as u64);
	}
	#[inline]
	fn write_i64(out: &mut Vec<u8>, v: i64) {
		write_uvarint(out, zigzag_encode64(v));
	}
	#[inline]
	fn write_f32(out: &mut Vec<u8>, v: f32) {
		out.extend_from_slice(&v.to_bits().to_le_bytes());
	}
	#[inline]
	fn write_f64(out: &mut Vec<u8>, v: f64) {
		out.extend_from_slice(&v.to_bits().to_le_bytes());
	}
	#[inline]
	fn write_str_len(out: &mut Vec<u8>, n: u64) -> Result<()> {
		write_uvarint(out, n);
		Ok(())
	}
	#[inline]
	fn write_count(out: &mut Vec<u8>, n: i32) -> Result<()> {
		write_uvarint(out, zigzag_encode32(n) as u64);
		Ok(())
	}
}
