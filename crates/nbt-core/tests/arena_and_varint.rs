//! The arena tree and the network (varint) dialect.

use nbt_core::arena::Tree;
use nbt_core::borrowed::parse;
use nbt_core::encoding::{Le, LeVarint};
use nbt_core::error::Error;
use nbt_core::owned::Owned;
use nbt_core::tag::Tag;
use nbt_core::write;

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

// ---------------------------------------------------------------------------
// Arena
// ---------------------------------------------------------------------------

#[test]
fn arena_round_trips_every_fixture_byte_identically() {
	for (name, bytes) in fixtures() {
		let named = parse::<Le>(bytes).unwrap();
		let tree = Tree::from_value(&named.value);
		let out = write::tree_to_bytes::<Le>(named.name, &tree).unwrap();
		assert!(out == bytes, "{name}: arena round-trip differs");
	}
}

#[test]
fn arena_and_plain_tree_agree_on_node_counts_and_bytes() {
	for (name, bytes) in fixtures() {
		let named = parse::<Le>(bytes).unwrap();
		let owned = Owned::from_value(&named.value);
		let tree = Tree::from_value(&named.value);

		assert_eq!(tree.node_count(), owned.node_count(), "{name}: node count");
		let from_owned = Tree::from_owned(&owned);
		assert_eq!(from_owned.node_count(), tree.node_count(), "{name}: from_owned");
		assert_eq!(
			write::tree_to_bytes::<Le>(named.name, &tree).unwrap(),
			write::to_bytes::<Le>(named.name, &owned).unwrap(),
			"{name}: the two representations disagree"
		);
	}
}

#[test]
fn arena_preserves_child_order() {
	let named = parse::<Le>(ILLAGER).unwrap();
	let tree = Tree::from_value(&named.value);
	let root = tree.root().unwrap();
	let keys: Vec<&str> = root
		.children()
		.map(|(k, _)| std::str::from_utf8(k).unwrap())
		.collect();
	assert_eq!(keys, ["format_version", "size", "structure", "structure_world_origin"]);
}

#[test]
fn arena_path_lookup_walks_into_the_palette() {
	let named = parse::<Le>(ILLAGER).unwrap();
	let tree = Tree::from_value(&named.value);
	let root = tree.root().unwrap();

	let palette = root.path("structure.palette.default.block_palette").unwrap();
	assert_eq!(palette.tag(), Tag::List);
	assert_eq!(palette.len(), 41);

	let first = palette.children().next().unwrap().1;
	assert_eq!(first.get("name").unwrap().as_str(), Some("minecraft:air"));
	assert_eq!(first.get("version").unwrap().as_i32(), Some(18_168_865));

	assert!(root.path("structure.nope").is_none());
}

#[test]
fn arena_keeps_arrays_in_tact() {
	let named = parse::<Le>(ILLAGER).unwrap();
	let tree = Tree::from_value(&named.value);
	let layers = tree.root().unwrap().path("structure.block_indices").unwrap();
	let layer0 = layers.children().next().unwrap().1;
	let owned_layers = named
		.as_compound()
		.unwrap()
		.get("structure")
		.and_then(|s| s.as_compound())
		.unwrap()
		.get("block_indices")
		.and_then(|l| l.as_list())
		.unwrap();
	let original: Vec<i32> = owned_layers
		.get(0)
		.and_then(|v| v.as_list())
		.map(|l| l.iter().filter_map(|v| v.as_i32()).collect())
		.unwrap();
	assert_eq!(layer0.len(), original.len());
	// Spot-check a few positions rather than materialising 4864 values twice.
	for i in [0usize, 1, 17, 512, 4095, 4863] {
		let expected = original[i];
		assert_eq!(layer0.children().nth(i).unwrap().1.as_i32(), Some(expected), "index {i}");
	}
}

#[test]
fn arena_survives_a_trip_through_the_mutable_tree() {
	let named = parse::<Le>(REFINERY).unwrap();
	let tree = Tree::from_value(&named.value);
	let mut owned = tree.to_owned();
	*owned.get_mut("format_version").unwrap() = Owned::Int(2);

	let tree2 = Tree::from_owned(&owned);
	assert_eq!(tree2.root().unwrap().get("format_version").unwrap().as_i32(), Some(2));
	let bytes = write::tree_to_bytes::<Le>(b"", &tree2).unwrap();
	assert_eq!(parse::<Le>(&bytes).unwrap().as_compound().unwrap().get("format_version").unwrap().as_i32(), Some(2));
}

#[test]
fn arena_heap_is_a_small_multiple_of_the_file() {
	let named = parse::<Le>(ILLAGER).unwrap();
	let tree = Tree::from_value(&named.value);
	// 16 bytes a node plus payloads, against 4 bytes per int in the file. Three
	// to four times the input is expected for a node-per-element tree; beyond
	// that something is being copied twice. Compacting int lists into a typed
	// leaf is the obvious next win.
	assert!(
		tree.heap_bytes() < ILLAGER.len() * 4,
		"heap {} for a {} byte file",
		tree.heap_bytes(),
		ILLAGER.len()
	);
}

// ---------------------------------------------------------------------------
// Varint dialect
// ---------------------------------------------------------------------------

/// `{x: 7}` in the network dialect: zigzag(7) == 14, one byte.
fn varint_doc() -> Vec<u8> {
	vec![0x0a, 0x00, 0x03, 0x01, b'x', 0x0e, 0x00]
}

#[test]
fn a_network_document_parses() {
	let doc = varint_doc();
	let named = parse::<LeVarint>(&doc).unwrap();
	assert_eq!(named.as_compound().unwrap().get("x").unwrap().as_i32(), Some(7));
}

#[test]
fn the_same_bytes_mean_different_things_in_the_two_encodings() {
	// 0x0e is zigzag 7 in the network dialect and 14 on disk.
	let doc = varint_doc();
	assert_eq!(
		parse::<LeVarint>(&doc).unwrap().as_compound().unwrap().get("x").unwrap().as_i32(),
		Some(7)
	);
	// Reading it as disk NBT fails: the int needs four bytes and the payload is
	// one, so the parser runs off the end of the compound.
	assert!(parse::<Le>(&doc).is_err());
}

#[test]
fn zigzag_boundaries_survive_a_round_trip() {
	let values = [0i32, 1, -1, 2, -2, i32::MAX, i32::MIN, 63, 64, -64, -65];
	let entries: Vec<(Vec<u8>, Owned)> = values
		.iter()
		.map(|v| (v.to_string().into_bytes(), Owned::Int(*v)))
		.collect();
	let doc = Owned::Compound(entries);

	let bytes = write::to_bytes::<LeVarint>(b"", &doc).unwrap();
	let back = parse::<LeVarint>(&bytes).unwrap();
	let compound = back.as_compound().unwrap();
	for v in values {
		assert_eq!(
			compound.get(&v.to_string()).unwrap().as_i32(),
			Some(v),
			"value {v}"
		);
	}
}

#[test]
fn longs_use_ten_byte_varints_at_the_extremes() {
	let doc = Owned::Compound(vec![
		(b"min".to_vec(), Owned::Long(i64::MIN)),
		(b"max".to_vec(), Owned::Long(i64::MAX)),
	]);
	let bytes = write::to_bytes::<LeVarint>(b"", &doc).unwrap();
	let back = parse::<LeVarint>(&bytes).unwrap();
	let c = back.as_compound().unwrap();
	assert_eq!(c.get("min").unwrap().as_i64(), Some(i64::MIN));
	assert_eq!(c.get("max").unwrap().as_i64(), Some(i64::MAX));
	// 10-byte varints at both extremes: 2 x (tag + name + 10) plus framing is
	// 33 bytes, against 40 if longs were fixed width.
	assert_eq!(bytes.len(), 33, "encoded {} bytes", bytes.len());
}

#[test]
fn an_overlong_varint_is_an_error() {
	// Int tag, name "x", then five continuation bytes: wider than any u32.
	let doc = vec![0x0a, 0x00, 0x03, 0x01, b'x', 0x80, 0x80, 0x80, 0x80, 0x80, 0x00];
	match parse::<LeVarint>(&doc) {
		Err(Error::VarIntTooLong { .. }) => {}
		other => panic!("expected VarIntTooLong, got {other:?}"),
	}
}

#[test]
fn a_truncated_varint_is_an_error() {
	let doc = vec![0x0a, 0x00, 0x03, 0x01, b'x', 0x80];
	match parse::<LeVarint>(&doc) {
		Err(Error::UnexpectedEof { .. }) => {}
		other => panic!("expected UnexpectedEof, got {other:?}"),
	}
}

#[test]
fn arrays_in_the_network_dialect_are_element_wise_varints() {
	// Per Bedrock's serializer, an int array is a zigzag count followed by
	// zigzag elements, so the payload is not a fixed-width block.
	let doc = Owned::Compound(vec![(
		b"a".to_vec(),
		Owned::IntArray(vec![0, -1, 1, 300, -300]),
	)]);
	let bytes = write::to_bytes::<LeVarint>(b"", &doc).unwrap();
	let back = parse::<LeVarint>(&bytes).unwrap();
	let array = match back.as_compound().unwrap().get("a").unwrap() {
		nbt_core::Value::IntArray(a) => a,
		other => panic!("expected int array, got {other:?}"),
	};
	assert_eq!(array.len(), 5);
	assert_eq!(array.to_vec(), vec![0, -1, 1, 300, -300]);
	assert_eq!(array.get(3), Some(300));
	// Random access and iteration must agree for variable-width elements.
	let via_iter: Vec<i32> = array.iter().collect();
	assert_eq!(via_iter, vec![0, -1, 1, 300, -300]);
}

#[test]
fn a_whole_document_survives_the_network_encoding() {
	let doc = Owned::Compound(vec![
		(b"byte".to_vec(), Owned::Byte(-5)),
		(b"short".to_vec(), Owned::Short(-300)),
		(b"int".to_vec(), Owned::Int(-70_000)),
		(b"long".to_vec(), Owned::Long(-5_000_000_000)),
		(b"float".to_vec(), Owned::Float(1.5)),
		(b"double".to_vec(), Owned::Double(-2.25)),
		(b"string".to_vec(), Owned::String("héllo".as_bytes().to_vec())),
		(b"bytes".to_vec(), Owned::ByteArray(vec![1, 2, 3, 255])),
		(b"ints".to_vec(), Owned::IntArray(vec![1, -1, 2_000_000])),
		(b"longs".to_vec(), Owned::LongArray(vec![1, -1, 9_000_000_000])),
		(
			b"list".to_vec(),
			Owned::List { elem: Tag::Int, items: vec![Owned::Int(1), Owned::Int(-2)] },
		),
	]);

	let bytes = write::to_bytes::<LeVarint>(b"", &doc).unwrap();
	let back = parse::<LeVarint>(&bytes).unwrap();
	let round_tripped = Owned::from_value(&back.value);
	assert_eq!(round_tripped, doc);
}

#[test]
fn fixed_width_arrays_are_still_a_single_slice() {
	// The const-width fast path must keep working: five ints is 20 payload bytes
	// plus a 4-byte count.
	let doc = Owned::Compound(vec![(b"a".to_vec(), Owned::IntArray(vec![1, 2, 3, 4, 5]))]);
	let bytes = write::to_bytes::<Le>(b"", &doc).unwrap();
	let back = parse::<Le>(&bytes).unwrap();
	match back.as_compound().unwrap().get("a").unwrap() {
		nbt_core::Value::IntArray(a) => {
			assert_eq!(a.len(), 5);
			assert_eq!(a.as_bytes().len(), 20);
			assert_eq!(a.get(4), Some(5));
		}
		other => panic!("expected int array, got {other:?}"),
	}
}

// ---------------------------------------------------------------------------
// Single-pass parse into the arena
// ---------------------------------------------------------------------------

#[test]
fn parse_to_arena_round_trips_every_fixture() {
	for (name, bytes) in fixtures() {
		let parsed = Tree::parse::<Le>(bytes).unwrap();
		assert_eq!(parsed.consumed, bytes.len(), "{name}");
		assert_eq!(parsed.name, b"", "{name}: root name");
		let out = write::tree_to_bytes::<Le>(&parsed.name, &parsed.tree).unwrap();
		assert!(out == bytes, "{name}: single-pass arena round-trip differs");
	}
}

#[test]
fn the_two_arena_builds_agree() {
	for (name, bytes) in fixtures() {
		let direct = Tree::parse::<Le>(bytes).unwrap();
		let named = parse::<Le>(bytes).unwrap();
		let recursive = Tree::from_value(&named.value);
		assert_eq!(direct.tree.node_count(), recursive.node_count(), "{name}: node count");
		assert_eq!(
			write::tree_to_bytes::<Le>(&direct.name, &direct.tree).unwrap(),
			write::tree_to_bytes::<Le>(named.name, &recursive).unwrap(),
			"{name}: the two builds disagree"
		);
	}
}

#[test]
fn parse_to_arena_keeps_nested_lists_intact() {
	let parsed = Tree::parse::<Le>(ILLAGER).unwrap();
	let root = parsed.tree.root().unwrap();
	let layers = root.path("structure.block_indices").unwrap();
	assert_eq!(layers.len(), 2);
	for (i, (_, layer)) in layers.children().enumerate() {
		assert_eq!(layer.len(), 4864, "layer {i}");
	}
	// Spot-check against the borrowed reader, which is an independent path.
	let named = parse::<Le>(ILLAGER).unwrap();
	let expected = named
		.as_compound()
		.unwrap()
		.get("structure")
		.and_then(|s| s.as_compound())
		.unwrap()
		.get("block_indices")
		.and_then(|l| l.as_list())
		.unwrap()
		.get(0)
		.and_then(|v| v.as_list())
		.unwrap();
	let first_layer = layers.children().next().unwrap().1;
	for i in [0usize, 7, 100, 4863] {
		assert_eq!(
			first_layer.children().nth(i).unwrap().1.as_i32(),
			expected.get(i).unwrap().as_i32(),
			"index {i}"
		);
	}
}

#[test]
fn parse_to_arena_rejects_trailing_bytes_and_bad_roots() {
	let mut doc = varint_doc();
	doc.push(0xff);
	assert!(matches!(
		Tree::parse::<LeVarint>(&doc),
		Err(Error::TrailingBytes { .. })
	));

	let not_compound = vec![0x03, 0x00, 0x07, 0x00, 0x00, 0x00];
	assert!(matches!(
		Tree::parse::<Le>(&not_compound),
		Err(Error::BadRoot { .. })
	));
}

#[test]
fn parse_to_arena_handles_the_network_dialect() {
	let doc = varint_doc();
	let parsed = Tree::parse::<LeVarint>(&doc).unwrap();
	assert_eq!(
		parsed.tree.root().unwrap().get("x").unwrap().as_i32(),
		Some(7)
	);
	assert!(write::tree_to_bytes::<LeVarint>(&parsed.name, &parsed.tree).unwrap() == doc);
}

#[test]
fn parse_to_arena_still_respects_the_depth_limit() {
	let mut doc = Vec::new();
	doc.extend_from_slice(&[0x0a, 0x00, 0x00]);
	for _ in 0..600 {
		doc.extend_from_slice(&[0x0a, 0x00, 0x00]);
	}
	doc.extend(std::iter::repeat_n(0u8, 601));
	// The stack is explicit, so this is a limit check rather than a crash.
	match Tree::parse::<Le>(&doc) {
		Err(Error::DepthLimit { .. }) => {}
		other => panic!("expected DepthLimit, got {other:?}"),
	}
}
