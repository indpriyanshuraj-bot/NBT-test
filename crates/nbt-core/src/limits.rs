//! Resource limits: the safety dial.
//!
//! Three presets, picked at the call site, never guessed by the parser:
//!
//! * [`Limits::TRUSTED`] — files we produced or the game produced. No semantic
//!   verification, no caps worth speaking of. Fastest.
//! * [`Limits::CHECKED`] — the default. Caps on every attacker-controlled
//!   length, no panics, exact consumption enforced at the root.
//! * [`Limits::STRICT`] — `CHECKED` plus UTF-8 validation of names and strings.
//!
//! Memory safety (bounds checks) is not optional at any level; these knobs
//! control *semantic* verification and resource caps only.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
	/// Maximum nesting of compounds and lists.
	pub max_depth: u32,
	/// Maximum byte length of a single string or byte array.
	pub max_string: u32,
	/// Maximum element count of a list.
	pub max_list: u32,
	/// Maximum element count of an int or long array.
	pub max_array: u32,
	/// Maximum entry count of a single compound.
	pub max_compound: u32,
	/// Reject names and string payloads that are not UTF-8.
	pub require_utf8: bool,
	/// Reject input that leaves bytes after the root tag.
	pub exact_root: bool,
}

impl Limits {
	pub const TRUSTED: Limits = Limits {
		max_depth: 10_000,
		max_string: u32::MAX,
		max_list: u32::MAX,
		max_array: u32::MAX,
		max_compound: u32::MAX,
		require_utf8: false,
		exact_root: false,
	};

	pub const CHECKED: Limits = Limits {
		max_depth: 512,
		max_string: 16 * 1024 * 1024,
		max_list: 64 * 1024 * 1024,
		max_array: 64 * 1024 * 1024,
		max_compound: 16 * 1024 * 1024,
		require_utf8: false,
		exact_root: true,
	};

	pub const STRICT: Limits = Limits {
		max_depth: 128,
		max_string: 1024 * 1024,
		max_list: 16 * 1024 * 1024,
		max_array: 16 * 1024 * 1024,
		max_compound: 1024 * 1024,
		require_utf8: true,
		exact_root: true,
	};

	/// Caps derived from the input length: nothing can legitimately be longer
	/// than the buffer it came from, so a length field larger than the input is
	/// a lie regardless of what the format allows.
	pub fn clamped_to(self, input_len: usize) -> Limits {
		let n = u32::try_from(input_len).unwrap_or(u32::MAX);
		Limits {
			max_string: self.max_string.min(n),
			max_list: self.max_list.min(n),
			max_array: self.max_array.min(n),
			max_compound: self.max_compound.min(n),
			..self
		}
	}
}

impl Default for Limits {
	fn default() -> Self {
		Limits::CHECKED
	}
}
