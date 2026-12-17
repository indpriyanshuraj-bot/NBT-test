//! Byte order, as a compile-time parameter.
//!
//! Every read and write is monomorphised on the encoding, so a `Reader<Le>` has
//! no per-field branch on endianness. Bedrock's network dialect (varints) will
//! land as a third implementation of this trait.

/// A wire format: how multi-byte scalars and length prefixes are laid out.
pub trait Encoding: Copy + 'static + Send + Sync {
	const NAME: &'static str;

	fn u16(b: [u8; 2]) -> u16;
	fn i16(b: [u8; 2]) -> i16;
	fn u32(b: [u8; 4]) -> u32;
	fn i32(b: [u8; 4]) -> i32;
	fn i64(b: [u8; 8]) -> i64;
	fn f32(b: [u8; 4]) -> f32;
	fn f64(b: [u8; 8]) -> f64;

	fn enc_u16(v: u16) -> [u8; 2];
	fn enc_i16(v: i16) -> [u8; 2];
	fn enc_u32(v: u32) -> [u8; 4];
	fn enc_i32(v: i32) -> [u8; 4];
	fn enc_i64(v: i64) -> [u8; 8];
	fn enc_f32(v: f32) -> [u8; 4];
	fn enc_f64(v: f64) -> [u8; 8];
}

/// Little endian. Bedrock's on-disk encoding: `.mcstructure`, LevelDB values,
/// `level.dat` (behind its 8-byte header), player records.
#[derive(Clone, Copy, Debug, Default)]
pub struct Le;

/// Big endian. Java Edition: `level.dat`, region chunk payloads, schematics.
#[derive(Clone, Copy, Debug, Default)]
pub struct Be;

impl Encoding for Le {
	const NAME: &'static str = "little-endian";

	#[inline]
	fn u16(b: [u8; 2]) -> u16 {
		u16::from_le_bytes(b)
	}
	#[inline]
	fn i16(b: [u8; 2]) -> i16 {
		i16::from_le_bytes(b)
	}
	#[inline]
	fn u32(b: [u8; 4]) -> u32 {
		u32::from_le_bytes(b)
	}
	#[inline]
	fn i32(b: [u8; 4]) -> i32 {
		i32::from_le_bytes(b)
	}
	#[inline]
	fn i64(b: [u8; 8]) -> i64 {
		i64::from_le_bytes(b)
	}
	#[inline]
	fn f32(b: [u8; 4]) -> f32 {
		// Through the bit pattern, never arithmetic: keeps NaN payloads and -0.0.
		f32::from_bits(u32::from_le_bytes(b))
	}
	#[inline]
	fn f64(b: [u8; 8]) -> f64 {
		f64::from_bits(u64::from_le_bytes(b))
	}

	#[inline]
	fn enc_u16(v: u16) -> [u8; 2] {
		v.to_le_bytes()
	}
	#[inline]
	fn enc_i16(v: i16) -> [u8; 2] {
		v.to_le_bytes()
	}
	#[inline]
	fn enc_u32(v: u32) -> [u8; 4] {
		v.to_le_bytes()
	}
	#[inline]
	fn enc_i32(v: i32) -> [u8; 4] {
		v.to_le_bytes()
	}
	#[inline]
	fn enc_i64(v: i64) -> [u8; 8] {
		v.to_le_bytes()
	}
	#[inline]
	fn enc_f32(v: f32) -> [u8; 4] {
		v.to_bits().to_le_bytes()
	}
	#[inline]
	fn enc_f64(v: f64) -> [u8; 8] {
		v.to_bits().to_le_bytes()
	}
}

impl Encoding for Be {
	const NAME: &'static str = "big-endian";

	#[inline]
	fn u16(b: [u8; 2]) -> u16 {
		u16::from_be_bytes(b)
	}
	#[inline]
	fn i16(b: [u8; 2]) -> i16 {
		i16::from_be_bytes(b)
	}
	#[inline]
	fn u32(b: [u8; 4]) -> u32 {
		u32::from_be_bytes(b)
	}
	#[inline]
	fn i32(b: [u8; 4]) -> i32 {
		i32::from_be_bytes(b)
	}
	#[inline]
	fn i64(b: [u8; 8]) -> i64 {
		i64::from_be_bytes(b)
	}
	#[inline]
	fn f32(b: [u8; 4]) -> f32 {
		f32::from_bits(u32::from_be_bytes(b))
	}
	#[inline]
	fn f64(b: [u8; 8]) -> f64 {
		f64::from_bits(u64::from_be_bytes(b))
	}

	#[inline]
	fn enc_u16(v: u16) -> [u8; 2] {
		v.to_be_bytes()
	}
	#[inline]
	fn enc_i16(v: i16) -> [u8; 2] {
		v.to_be_bytes()
	}
	#[inline]
	fn enc_u32(v: u32) -> [u8; 4] {
		v.to_be_bytes()
	}
	#[inline]
	fn enc_i32(v: i32) -> [u8; 4] {
		v.to_be_bytes()
	}
	#[inline]
	fn enc_i64(v: i64) -> [u8; 8] {
		v.to_be_bytes()
	}
	#[inline]
	fn enc_f32(v: f32) -> [u8; 4] {
		v.to_bits().to_be_bytes()
	}
	#[inline]
	fn enc_f64(v: f64) -> [u8; 8] {
		v.to_bits().to_be_bytes()
	}
}
