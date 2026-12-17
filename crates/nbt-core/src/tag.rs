//! Tag ids and their names.

use crate::error::{Error, Result};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum Tag {
	End = 0,
	Byte = 1,
	Short = 2,
	Int = 3,
	Long = 4,
	Float = 5,
	Double = 6,
	ByteArray = 7,
	String = 8,
	List = 9,
	Compound = 10,
	IntArray = 11,
	LongArray = 12,
}

impl Tag {
	pub fn from_u8(id: u8, offset: usize) -> Result<Tag> {
		Ok(match id {
			0 => Tag::End,
			1 => Tag::Byte,
			2 => Tag::Short,
			3 => Tag::Int,
			4 => Tag::Long,
			5 => Tag::Float,
			6 => Tag::Double,
			7 => Tag::ByteArray,
			8 => Tag::String,
			9 => Tag::List,
			10 => Tag::Compound,
			11 => Tag::IntArray,
			12 => Tag::LongArray,
			other => return Err(Error::InvalidTag { id: other, offset }),
		})
	}

	pub fn name(self) -> &'static str {
		match self {
			Tag::End => "end",
			Tag::Byte => "byte",
			Tag::Short => "short",
			Tag::Int => "int",
			Tag::Long => "long",
			Tag::Float => "float",
			Tag::Double => "double",
			Tag::ByteArray => "byte array",
			Tag::String => "string",
			Tag::List => "list",
			Tag::Compound => "compound",
			Tag::IntArray => "int array",
			Tag::LongArray => "long array",
		}
	}

	/// True for tags whose payload length is implied by the tag itself.
	pub fn is_scalar(self) -> bool {
		matches!(
			self,
			Tag::Byte | Tag::Short | Tag::Int | Tag::Long | Tag::Float | Tag::Double
		)
	}
}
