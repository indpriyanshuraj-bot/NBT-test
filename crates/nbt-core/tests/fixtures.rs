//! Tests against the real game files in `fixtures/`, plus the malformed inputs
//! that a byte parser has to survive.
//!
//! The fixture assertions are not guesses: they were established by an
//! independent Python walk of the same bytes, so a disagreement here means the
//! Rust parser is wrong.

use nbt_core::borrowed::{parse, parse_with, Reader, Value};
use nbt_core::encoding::{Be, Le};
use nbt_core::error::Error;
use nbt_core::limits::Limits;
use nbt_core::mcstructure::{Layout, Structure};
use nbt_core::owned::Owned;
use nbt_core::write;
use std::alloc::{GlobalAlloc, Layout as AllocLayout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

// ---------------------------------------------------------------------------
// Allocation counting, so "zero-copy" is a measurement and not a claim.
// ---------------------------------------------------------------------------

static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
	unsafe fn alloc(&self, layout: AllocLayout) -> *mut u8 {
		ALLOCS.fetch_add(1, Ordering::Relaxed);
		BYTES.fetch_add(layout.size(), Ordering::Relaxed);
		unsafe { System.alloc(layout) }
	}

	unsafe fn dealloc(&self, ptr: *mut u8, layout: AllocLayout) {
		unsafe { System.dealloc(ptr, layout) }
	}

	unsafe fn realloc(&self, ptr: *mut u8, layout: AllocLayout, new_size: usize) -> *mut u8 {
		ALLOCS.fetch_add(1, Ordering::Relaxed);
		BYTES.fetch_add(new_size.saturating_sub(layout.size()), Ordering::Relaxed);
		unsafe { System.realloc(ptr, layout, new_size) }
	}
}

#[global_allocator]
static GLOBAL: Counting = Counting;

fn reset_counters() {
	ALLOCS.store(0, Ordering::Relaxed);
	BYTES.store(0, Ordering::Relaxed);
}

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

const ILLAGER: &[u8] = include_bytes!("../../../fixtures/illager_supplypost.mcstructure");
const PLAINS: &[u8] = include_bytes!("../../../fixtures/plains_outpost2.mcstructure");
const REFINERY: &[u8] = include_bytes!("../../../fixtures/refinery_exteriorfail.mcstructure");

fn fixtures() -> Vec<(&'static str, &'static [u8])> {
	vec![
		("illager_supplypost", ILLAGER),
		("plains_outpost2", PLAINS),
		("refinery_exteriorfail", REFINERY),
	]
}

#[test]
fn every_fixture_parses_and_reports_the_bare_layout() {
	for (name, bytes) in fixtures() {
		let s = Structure::<Le>::open(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
		assert_eq!(s.file.layout, Layout::Bare, "{name}");
		assert_eq!(s.file.consumed, bytes.len(), "{name}");
		assert_eq!(s.format_version().unwrap(), 1, "{name}");
		assert_eq!(s.compression(), None, "{name}");
	}
}

#[test]
fn every_fixture_round_trips_byte_identically() {
	for (name, bytes) in fixtures() {
		let named = parse::<Le>(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
		let owned = Owned::from_value(&named.value);
		let rewritten = write::to_bytes::<Le>(named.name, &owned).unwrap();
		assert_eq!(rewritten.len(), bytes.len(), "{name}: length changed");
		assert!(rewritten == bytes, "{name}: bytes differ after round-trip");
	}
}

#[test]
fn fixture_facts_match_an_independent_parse() {
	// illager_supplypost: 16x16x19, origin -88 -1 -58, 41 permutations, 18 entities.
	let s = Structure::<Le>::open(ILLAGER).unwrap();
	assert_eq!(s.size().unwrap(), [16, 16, 19]);
	assert_eq!(s.origin().unwrap(), [-88, -1, -58]);
	assert_eq!(s.palette().unwrap().len(), 41);
	assert_eq!(s.entities().unwrap().len(), 18);
	assert_eq!(s.block_position_data().unwrap().len(), 3);

	let layers = s.block_indices().unwrap();
	assert_eq!(layers.len(), 2);
	assert_eq!(layers[0].len(), 16 * 16 * 19);
	assert_eq!(layers[1].len(), 16 * 16 * 19);
	// The secondary layer of a structure with no waterlogged blocks is all void.
	for i in 0..layers[1].len() {
		assert_eq!(layers[1].get(i), Some(-1), "layer 1 index {i}");
	}

	// plains_outpost2: 7x6x9, origin -160 0 -53, 20 permutations, 4 entities.
	let s = Structure::<Le>::open(PLAINS).unwrap();
	assert_eq!(s.size().unwrap(), [7, 6, 9]);
	assert_eq!(s.origin().unwrap(), [-160, 0, -53]);
	assert_eq!(s.palette().unwrap().len(), 20);
	assert_eq!(s.entities().unwrap().len(), 4);
	assert_eq!(s.block_position_data().unwrap().len(), 2);

	// refinery_exteriorfail: 1x8x9, origin 31 0 -18, 9 permutations, no entities.
	let s = Structure::<Le>::open(REFINERY).unwrap();
	assert_eq!(s.size().unwrap(), [1, 8, 9]);
	assert_eq!(s.origin().unwrap(), [31, 0, -18]);
	assert_eq!(s.palette().unwrap().len(), 9);
	assert_eq!(s.entities().unwrap().len(), 0);
	assert_eq!(s.block_position_data().unwrap().len(), 1);
}

#[test]
fn palette_names_are_readable_and_versions_are_the_expected_build() {
	let s = Structure::<Le>::open(ILLAGER).unwrap();
	let palette = s.palette().unwrap();
	assert_eq!(palette[0].name, "minecraft:air");
	assert_eq!(palette[1].name, "minecraft:grass_block");
	// 18168865 == 0x01_15_3C_21 == 1.21.60.33
	for entry in &palette {
		assert_eq!(entry.version, Some(18_168_865), "{}", entry.name);
	}
}

#[test]
fn entities_carry_custom_namespaces() {
	// The fixture contains redstone:marauder and redstone:illager_miner, so
	// nothing in the library may assume a "minecraft:" prefix.
	let s = Structure::<Le>::open(ILLAGER).unwrap();
	let mut ids: Vec<&str> = s
		.entities()
		.unwrap()
		.iter()
		.filter_map(|e| e.as_compound())
		.filter_map(|c| c.get("identifier"))
		.filter_map(|v| match v {
			Value::String(s) => std::str::from_utf8(s).ok(),
			_ => None,
		})
		.collect();
	ids.sort_unstable();
	ids.dedup();
	assert!(ids.iter().any(|id| id.starts_with("redstone:")), "{ids:?}");
	assert!(ids.contains(&"minecraft:pillager"), "{ids:?}");
}

// ---------------------------------------------------------------------------
// The header trap
// ---------------------------------------------------------------------------

#[test]
fn structure_files_have_no_endianness_byte_after_the_root_name() {
	// 0a 00 00 -> compound, empty name. The next byte is 0x03, which is the tag
	// id of the first entry (TAG_Int for format_version), not a format marker.
	// A reader that consumes it as one corrupts the whole file.
	for (name, bytes) in fixtures() {
		assert_eq!(&bytes[..4], &[0x0a, 0x00, 0x00, 0x03], "{name}");
		assert!(parse::<Le>(bytes).is_ok(), "{name}");
	}
}

#[test]
fn a_level_dat_header_is_detected_and_stripped() {
	let body = plain_le_doc();
	let mut file = Vec::new();
	file.extend_from_slice(&9u32.to_le_bytes()); // storage version
	file.extend_from_slice(&(body.len() as u32).to_le_bytes());
	file.extend_from_slice(&body);

	let s = Structure::<Le>::open(&file).unwrap();
	assert_eq!(
		s.file.layout,
		Layout::LevelDat { version: 9, length: body.len() as u32 }
	);
	assert_eq!(s.root().get("x").unwrap().as_i32(), Some(7));
}

// ---------------------------------------------------------------------------
// Zero allocation on the borrowed path
// ---------------------------------------------------------------------------

#[test]
fn borrowed_parse_does_not_allocate() {
	for (name, bytes) in fixtures() {
		reset_counters();
		let named = parse::<Le>(bytes).unwrap();
		let allocs = ALLOCS.load(Ordering::Relaxed);
		let bytes_allocated = BYTES.load(Ordering::Relaxed);
		std::hint::black_box(named.consumed);
		assert_eq!(allocs, 0, "{name}: parse allocated {bytes_allocated} bytes");
	}
}

#[test]
fn targeted_queries_do_not_allocate() {
	let named = parse::<Le>(ILLAGER).unwrap();
	let root = named.as_compound().unwrap();
	reset_counters();
	let v = root.get("size");
	let allocs = ALLOCS.load(Ordering::Relaxed);
	assert!(v.is_some());
	assert_eq!(allocs, 0, "get() allocated");
}

// ---------------------------------------------------------------------------
// Truncation: every prefix must be an error, never a panic
// ---------------------------------------------------------------------------

#[test]
fn truncating_a_fixture_anywhere_is_an_error() {
	for (name, bytes) in fixtures() {
		let mut lengths: Vec<usize> = (0..bytes.len().min(2048)).collect();
		lengths.extend((2048..bytes.len()).step_by(97));
		for len in lengths {
			let prefix = &bytes[..len];
			match parse::<Le>(prefix) {
				Ok(_) => panic!("{name}: {len}-byte prefix parsed as valid"),
				Err(e) => assert!(
					e.offset().is_some() || matches!(e, Error::TrailingBytes { .. }),
					"{name}: {len}-byte prefix gave an error with no offset: {e}"
				),
			}
		}
	}
}

// ---------------------------------------------------------------------------
// Hand-built malformed input
// ---------------------------------------------------------------------------

/// A minimal valid little-endian document: `{x: 7}`.
fn plain_le_doc() -> Vec<u8> {
	vec![0x0a, 0x00, 0x00, 0x03, 0x01, 0x00, b'x', 0x07, 0x00, 0x00, 0x00, 0x00]
}

#[test]
fn minimal_document_parses_in_both_encodings() {
	let le = plain_le_doc();
	let named = parse::<Le>(&le).unwrap();
	assert_eq!(named.as_compound().unwrap().get("x").unwrap().as_i32(), Some(7));

	// Same document, big endian: the int is 00 00 00 07.
	let mut be = vec![0x0a, 0x00, 0x00, 0x03, 0x00, 0x01, b'x', 0x00, 0x00, 0x00, 0x07, 0x00];
	let named = parse::<Be>(&be).unwrap();
	assert_eq!(named.as_compound().unwrap().get("x").unwrap().as_i32(), Some(7));

	// And the encodings must not accept each other's bytes as the same value.
	be[7] = 0x07;
	let named = parse::<Be>(&be).unwrap();
	assert_ne!(named.as_compound().unwrap().get("x").unwrap().as_i32(), Some(7));
}

#[test]
fn root_must_be_compound_or_list() {
	let doc = vec![0x03, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00];
	match parse::<Le>(&doc) {
		Err(Error::BadRoot { found, .. }) => assert_eq!(found, nbt_core::Tag::Int),
		other => panic!("expected BadRoot, got {other:?}"),
	}
}

#[test]
fn invalid_tag_id_is_rejected() {
	let doc = vec![0x0a, 0x00, 0x00, 0x0d, 0x01, 0x00, b'x'];
	match parse::<Le>(&doc) {
		Err(Error::InvalidTag { id, .. }) => assert_eq!(id, 13),
		other => panic!("expected InvalidTag, got {other:?}"),
	}
}

#[test]
fn a_list_of_nothing_with_a_length_is_rejected() {
	// compound { l: list of type 0, length 3 }
	let doc = vec![
		0x0a, 0x00, 0x00, // root compound
		0x09, 0x01, 0x00, b'l', // list named "l"
		0x00, // element type 0
		0x03, 0x00, 0x00, 0x00, // length 3
		0x00, // end of root
	];
	match parse::<Le>(&doc) {
		Err(Error::EmptyListType { len, .. }) => assert_eq!(len, 3),
		other => panic!("expected EmptyListType, got {other:?}"),
	}
}

#[test]
fn a_negative_length_is_rejected() {
	let doc = vec![
		0x0a, 0x00, 0x00, 0x0b, 0x01, 0x00, b'a', // int array "a"
		0xff, 0xff, 0xff, 0xff, // length -1
	];
	match parse::<Le>(&doc) {
		Err(Error::NegativeLength { value, .. }) => assert_eq!(value, -1),
		other => panic!("expected NegativeLength, got {other:?}"),
	}
}

#[test]
fn a_length_larger_than_the_input_is_rejected_without_allocating() {
	// Int array claiming i32::MAX elements in a 16-byte file.
	let doc = vec![
		0x0a, 0x00, 0x00, 0x0b, 0x01, 0x00, b'a', 0xff, 0xff, 0xff, 0x7f, 0x00,
	];
	reset_counters();
	let err = parse::<Le>(&doc).unwrap_err();
	let allocs = ALLOCS.load(Ordering::Relaxed);
	assert!(matches!(err, Error::UnexpectedEof { .. } | Error::LimitExceeded { .. }), "{err}");
	assert_eq!(allocs, 0, "rejected input still allocated");
}

#[test]
fn trailing_bytes_are_rejected_under_checked_limits() {
	let mut doc = plain_le_doc();
	doc.push(0xff);
	match parse::<Le>(&doc) {
		Err(Error::TrailingBytes { consumed, total }) => {
			assert_eq!(consumed, 12);
			assert_eq!(total, 13);
		}
		other => panic!("expected TrailingBytes, got {other:?}"),
	}

	// Trusted limits do not care, which is the point of the dial.
	let named = parse_with::<Le>(&doc, Limits::TRUSTED).unwrap();
	assert_eq!(named.consumed, 12);
}

#[test]
fn deep_nesting_hits_the_depth_limit_instead_of_the_stack() {
	let mut doc = Vec::new();
	doc.extend_from_slice(&[0x0a, 0x00, 0x00]); // root compound
	let levels = 600;
	for _ in 0..levels {
		doc.extend_from_slice(&[0x0a, 0x00, 0x00]); // nested compound, empty name
	}
	doc.extend(std::iter::repeat_n(0u8, levels + 1)); // close them all

	match parse::<Le>(&doc) {
		Err(Error::DepthLimit { limit, .. }) => assert_eq!(limit, Limits::CHECKED.max_depth),
		other => panic!("expected DepthLimit, got {other:?}"),
	}
}

#[test]
fn strict_limits_reject_non_utf8_strings() {
	let mut doc = vec![0x0a, 0x00, 0x00, 0x08, 0x01, 0x00, b's'];
	doc.extend_from_slice(&[0x02, 0x00, 0xff, 0xfe, 0x00]); // string len 2, invalid bytes

	assert!(parse::<Le>(&doc).is_ok(), "checked limits allow raw bytes");
	match parse_with::<Le>(&doc, Limits::STRICT) {
		Err(Error::InvalidUtf8 { .. }) => {}
		other => panic!("expected InvalidUtf8, got {other:?}"),
	}
}

#[test]
fn an_empty_list_round_trips_as_type_end() {
	let doc = vec![
		0x0a, 0x00, 0x00, // root
		0x09, 0x01, 0x00, b'l', 0x00, 0x00, 0x00, 0x00, 0x00, // empty list, type 0
		0x00,
	];
	let named = parse::<Le>(&doc).unwrap();
	let owned = Owned::from_value(&named.value);
	assert!(write::to_bytes::<Le>(b"", &owned).unwrap() == doc);
}

// ---------------------------------------------------------------------------
// Index order
// ---------------------------------------------------------------------------

#[test]
fn flat_index_runs_z_fastest() {
	let size = [2, 3, 4];
	assert_eq!(Structure::<Le>::flat_index(size, 0, 0, 0), Some(0));
	assert_eq!(Structure::<Le>::flat_index(size, 0, 0, 1), Some(1));
	assert_eq!(Structure::<Le>::flat_index(size, 0, 1, 0), Some(4));
	assert_eq!(Structure::<Le>::flat_index(size, 1, 0, 0), Some(12));
	assert_eq!(Structure::<Le>::flat_index(size, 2, 0, 0), None);

	for x in 0..2 {
		for y in 0..3 {
			for z in 0..4 {
				let i = Structure::<Le>::flat_index(size, x, y, z).unwrap();
				assert_eq!(Structure::<Le>::position_of(size, i), Some((x, y, z)));
			}
		}
	}
}

// ---------------------------------------------------------------------------
// Owned tree
// ---------------------------------------------------------------------------

#[test]
fn owned_tree_supports_mutation_and_reserialises() {
	let named = parse::<Le>(PLAINS).unwrap();
	let mut owned = Owned::from_value(&named.value);

	let origin = owned.get("structure_world_origin").unwrap();
	assert!(matches!(origin, Owned::List { .. }));

	*owned.get_mut("format_version").unwrap() = Owned::Int(2);
	let bytes = write::to_bytes::<Le>(b"", &owned).unwrap();
	let reparsed = parse::<Le>(&bytes).unwrap();
	assert_eq!(
		reparsed.as_compound().unwrap().get("format_version").unwrap().as_i32(),
		Some(2)
	);
}

#[test]
fn writer_rejects_a_heterogeneous_list() {
	let bad = Owned::List {
		elem: nbt_core::Tag::Int,
		items: vec![Owned::Int(1), Owned::Byte(2)],
	};
	let doc = Owned::Compound(vec![(b"l".to_vec(), bad)]);
	match write::to_bytes::<Le>(b"", &doc) {
		Err(Error::WrongType { .. }) => {}
		other => panic!("expected WrongType, got {other:?}"),
	}
}

#[test]
fn writer_rejects_an_over_long_string() {
	let long = vec![b'a'; u16::MAX as usize + 1];
	let doc = Owned::Compound(vec![(b"s".to_vec(), Owned::String(long))]);
	match write::to_bytes::<Le>(b"", &doc) {
		Err(Error::LimitExceeded { what, .. }) => assert_eq!(what, "string length"),
		other => panic!("expected LimitExceeded, got {other:?}"),
	}
}

// ---------------------------------------------------------------------------
// Skip path
// ---------------------------------------------------------------------------

#[test]
fn skip_root_consumes_exactly_what_parse_consumes() {
	for (name, bytes) in fixtures() {
		let mut r = Reader::<Le>::new(bytes);
		let skipped = r.skip_root().unwrap();
		let named = parse::<Le>(bytes).unwrap();
		assert_eq!(skipped, named.consumed, "{name}");
	}
}
