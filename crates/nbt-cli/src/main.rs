//! `nbt` — inspect, dump, verify and benchmark NBT files.
//!
//! Exists to make the library testable by hand against real game files, and to
//! keep the benchmark honest: it measures the same code path a user gets.

use nbt_core::arena::Tree;
use nbt_core::borrowed::{parse, Reader, Value};
use nbt_core::encoding::Le;
use nbt_core::mcstructure::{Layout, Structure};
use nbt_core::owned::Owned;
use nbt_core::write;
use std::process::ExitCode;
use std::time::Instant;

fn main() -> ExitCode {
	let args: Vec<String> = std::env::args().collect();
	if args.len() < 3 {
		usage();
		return ExitCode::from(2);
	}
	let path = &args[2];
	let bytes = match std::fs::read(path) {
		Ok(b) => b,
		Err(e) => {
			eprintln!("cannot read {path}: {e}");
			return ExitCode::FAILURE;
		}
	};
	match args[1].as_str() {
		"info" => info(&bytes, path),
		"dump" => dump(&bytes),
		"verify" => verify(&bytes, path),
		"bench" => {
			let iters = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2_000);
			bench(&bytes, path, iters)
		}
		other => {
			eprintln!("unknown command {other:?}");
			usage();
			ExitCode::from(2)
		}
	}
}

fn usage() {
	eprintln!("usage: nbt <info|dump|verify|bench> <file> [iters]");
}

fn info(bytes: &[u8], path: &str) -> ExitCode {
	let s = match Structure::<Le>::open(bytes) {
		Ok(s) => s,
		Err(e) => {
			eprintln!("{path}: {e}");
			return ExitCode::FAILURE;
		}
	};
	println!("file           {path}");
	println!(
		"bytes          {} (root tag {} bytes)",
		bytes.len(),
		s.file.consumed
	);
	match s.file.layout {
		Layout::Bare => println!("layout         bare root tag"),
		Layout::LevelDat { version, length } => {
			println!("layout         level.dat header, version {version}, payload {length}")
		}
	}
	match s.format_version() {
		Ok(v) => println!("format_version {v}"),
		Err(e) => println!("format_version <{e}>"),
	}
	if let Ok(size) = s.size() {
		println!(
			"size           {}x{}x{} = {} blocks per layer",
			size[0],
			size[1],
			size[2],
			size[0] as i64 * size[1] as i64 * size[2] as i64
		);
	}
	if let Ok(origin) = s.origin() {
		println!("origin         {origin:?}");
	}
	println!("compression    {:?}", s.compression());
	match s.palette() {
		Ok(p) => {
			println!("palette        {} permutations", p.len());
			for (i, entry) in p.iter().take(5).enumerate() {
				let states = entry.states.map(|c| c.len()).unwrap_or(0);
				println!(
					"  [{i}] {} ({} states, version {:?})",
					entry.name, states, entry.version
				);
			}
			if p.len() > 5 {
				println!("  ... {} more", p.len() - 5);
			}
		}
		Err(e) => println!("palette        <{e}>"),
	}
	match s.block_indices() {
		Ok(layers) => {
			println!("layers         {}", layers.len());
			for (i, layer) in layers.iter().enumerate() {
				let mut void = 0usize;
				let mut used = std::collections::BTreeSet::new();
				for v in 0..layer.len() {
					match layer.get(v) {
						Some(-1) => void += 1,
						Some(id) => {
							used.insert(id);
						}
						None => break,
					}
				}
				println!(
					"  layer {i}      {} indices, {} void, {} distinct blocks",
					layer.len(),
					void,
					used.len()
				);
			}
		}
		Err(e) => println!("layers         <{e}>"),
	}
	match s.entities() {
		Ok(l) => println!("entities       {}", l.len()),
		Err(e) => println!("entities       <{e}>"),
	}
	match s.block_position_data() {
		Ok(c) => println!("block entities {}", c.len()),
		Err(e) => println!("block entities <{e}>"),
	}
	ExitCode::SUCCESS
}

fn dump(bytes: &[u8]) -> ExitCode {
	match parse::<Le>(bytes) {
		Ok(named) => {
			let mut out = String::new();
			snbt(&named.value, &mut out, 0);
			println!("{out}");
			ExitCode::SUCCESS
		}
		Err(e) => {
			eprintln!("{e}");
			ExitCode::FAILURE
		}
	}
}

fn snbt(v: &Value<'_, Le>, out: &mut String, depth: usize) {
	if depth > 64 {
		out.push_str("...");
		return;
	}
	match v {
		Value::Byte(b) => out.push_str(&format!("{b}b")),
		Value::Short(s) => out.push_str(&format!("{s}s")),
		Value::Int(i) => out.push_str(&format!("{i}")),
		Value::Long(l) => out.push_str(&format!("{l}L")),
		Value::Float(f) => out.push_str(&format!("{f}f")),
		Value::Double(d) => out.push_str(&format!("{d}d")),
		Value::String(s) => out.push_str(&format!("{:?}", String::from_utf8_lossy(s))),
		Value::ByteArray(b) => out.push_str(&format!("[B; {} bytes]", b.len())),
		Value::IntArray(a) => out.push_str(&format!("[I; {} ints]", a.len())),
		Value::LongArray(a) => out.push_str(&format!("[L; {} longs]", a.len())),
		Value::List(l) => {
			out.push('[');
			let mut first = true;
			for item in l.iter() {
				if !first {
					out.push(',');
				}
				first = false;
				snbt(&item, out, depth + 1);
			}
			out.push(']');
		}
		Value::Compound(c) => {
			out.push('{');
			let mut first = true;
			for (k, item) in c.iter() {
				if !first {
					out.push(',');
				}
				first = false;
				out.push_str(&String::from_utf8_lossy(k));
				out.push(':');
				snbt(&item, out, depth + 1);
			}
			out.push('}');
		}
	}
}

fn verify(bytes: &[u8], path: &str) -> ExitCode {
	let named = match parse::<Le>(bytes) {
		Ok(n) => n,
		Err(e) => {
			eprintln!("{path}: {e}");
			return ExitCode::FAILURE;
		}
	};
	let owned = Owned::from_value(&named.value);
	let rewritten = match write::to_bytes::<Le>(named.name, &owned) {
		Ok(b) => b,
		Err(e) => {
			eprintln!("{path}: write failed: {e}");
			return ExitCode::FAILURE;
		}
	};
	let identical = rewritten == bytes;
	println!("file       {path}");
	println!("bytes      {} parsed, {} rewritten", bytes.len(), rewritten.len());
	println!("nodes      {}", owned.node_count());
	println!("identical  {identical}");
	if !identical {
		let at = bytes
			.iter()
			.zip(rewritten.iter())
			.position(|(a, b)| a != b)
			.unwrap_or(bytes.len().min(rewritten.len()));
		println!("first diff at byte {at}");
		return ExitCode::FAILURE;
	}
	ExitCode::SUCCESS
}

fn bench(bytes: &[u8], path: &str, iters: usize) -> ExitCode {
	let mib = bytes.len() as f64 / (1024.0 * 1024.0);

	// 1. Skip only: proves the extent of the root without building anything.
	let start = Instant::now();
	for _ in 0..iters {
		let mut r = Reader::<Le>::trusted(bytes);
		std::hint::black_box(r.skip_root().unwrap());
	}
	report("skip root (trusted)", start.elapsed(), iters, mib);

	// 2. Borrowed parse: bounds-checked, zero allocation.
	let start = Instant::now();
	for _ in 0..iters {
		let named = parse::<Le>(bytes).unwrap();
		std::hint::black_box(named.consumed);
	}
	report("parse root (checked)", start.elapsed(), iters, mib);

	let named = parse::<Le>(bytes).unwrap();

	// 3. Full borrowed walk: visits every value through the iterators without
	//    building anything. Isolates reader cost from builder cost.
	let mut visited = 0usize;
	let start = Instant::now();
	for _ in 0..iters {
		let mut n = 0usize;
		walk(&named.value, &mut n);
		visited = n;
	}
	report("walk all values", start.elapsed(), iters, mib);

	// 4. Arena tree: three allocations instead of one per node.
	let start = Instant::now();
	for _ in 0..iters {
		std::hint::black_box(Tree::from_value(&named.value));
	}
	report("to arena tree", start.elapsed(), iters, mib);

	// 5. Straight into the arena, one linear pass. The fastest way to own the
	//    data: no intermediate values, no repeated extent scans.
	let start = Instant::now();
	for _ in 0..iters {
		std::hint::black_box(Tree::parse::<Le>(bytes).unwrap().consumed);
	}
	report("parse to arena", start.elapsed(), iters, mib);

	// 6. Arena tree into a warm buffer: the steady state for a server that
	//    parses file after file.
	let mut warm = Tree::parse::<Le>(bytes).unwrap().tree;
	let start = Instant::now();
	for _ in 0..iters {
		warm.rebuild_from_bytes::<Le>(bytes).unwrap();
		std::hint::black_box(warm.node_count());
	}
	report("parse to arena (warm)", start.elapsed(), iters, mib);

	// 7. Plain owned tree: the cost of the naive representation.
	let start = Instant::now();
	for _ in 0..iters {
		std::hint::black_box(Owned::from_value(&named.value));
	}
	report("to owned tree", start.elapsed(), iters, mib);

	// 8. Write back.
	let owned = Owned::from_value(&named.value);
	let start = Instant::now();
	for _ in 0..iters {
		std::hint::black_box(write::to_bytes::<Le>(named.name, &owned).unwrap());
	}
	report("write", start.elapsed(), iters, mib);

	// 9. Targeted query: the thing real tools do.
	let root = named.as_compound().unwrap();
	let start = Instant::now();
	for _ in 0..iters {
		std::hint::black_box(root.get("size"));
	}
	report("get(\"size\")", start.elapsed(), iters, mib);

	let tree = Tree::from_value(&named.value);
	println!("arena      {} nodes, {} bytes heap", tree.node_count(), tree.heap_bytes());
	println!("walked     {visited} values");
	println!("file       {path}");
	ExitCode::SUCCESS
}

fn walk(v: &Value<'_, Le>, n: &mut usize) {
	*n += 1;
	match v {
		Value::Compound(c) => {
			for (_, item) in c.iter() {
				walk(&item, n);
			}
		}
		Value::List(l) => {
			for item in l.iter() {
				walk(&item, n);
			}
		}
		_ => {}
	}
}

fn report(label: &str, elapsed: std::time::Duration, iters: usize, mib: f64) {
	let per = elapsed.as_secs_f64() / iters as f64;
	let mibs = if per > 0.0 { mib / per } else { 0.0 };
	println!(
		"{label:<22} {:>10.0} ns/op  {:>8.1} MiB/s",
		per * 1e9,
		mibs
	);
}
