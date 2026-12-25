//! The canonical version vector encoding against the vectors the sync
//! service tests its own implementation with
//! (`tests/fixtures/vv-vectors.json`).

use dr_store::vv::{Gap, covers, decode, encode, gaps, union};
use loro::VersionVector;
use serde_json::Value;

fn vectors() -> Value {
    serde_json::from_str(include_str!("fixtures/vv-vectors.json")).expect("vectors")
}

fn list<'a>(v: &'a Value, key: &str) -> &'a Vec<Value> {
    v[key]
        .as_array()
        .unwrap_or_else(|| panic!("{key} is a list"))
}

fn vv(entries: &Value) -> VersionVector {
    let mut out = VersionVector::new();
    for e in entries.as_array().expect("entries") {
        let peer = e[0].as_str().expect("peer").parse().expect("u64");
        out.insert(peer, e[1].as_i64().expect("counter") as i32);
    }
    out
}

fn bytes(case: &Value) -> Vec<u8> {
    let hex = case["hex"].as_str().expect("hex");
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex digits"))
        .collect()
}

#[test]
fn every_shared_vector_encodes_and_decodes() {
    let v = vectors();
    for case in list(&v, "encode") {
        let name = &case["name"];
        let given = vv(&case["entries"]);
        let want = bytes(case);
        assert_eq!(encode(&given), want, "{name}");
        let back = decode(&want).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(covers(&back, &given) && covers(&given, &back), "{name}");
        assert_eq!(encode(&back), want, "{name}");
    }
}

#[test]
fn bytes_nobody_encodes_are_refused() {
    let v = vectors();
    for case in list(&v, "invalid") {
        assert!(decode(&bytes(case)).is_err(), "{}", case["name"]);
    }
}

#[test]
fn union_covers_and_gaps_follow_the_shared_vectors() {
    let v = vectors();
    for case in list(&v, "relations") {
        let name = &case["name"];
        let (a, b) = (vv(&case["a"]), vv(&case["b"]));
        let merged = encode(&vv(&case["union"]));
        assert_eq!(encode(&union(&a, &b)), merged, "{name}");
        assert_eq!(encode(&union(&b, &a)), merged, "{name}");
        assert_eq!(covers(&a, &b), case["aCoversB"], "{name}");
        assert_eq!(covers(&b, &a), case["bCoversA"], "{name}");
        let missing: Vec<Gap> = list(case, "missingFromA")
            .iter()
            .map(|g| Gap {
                peer: g[0].as_str().unwrap().parse().unwrap(),
                from: g[1].as_i64().unwrap() as i32,
                to: g[2].as_i64().unwrap() as i32,
            })
            .collect();
        assert_eq!(gaps(&a, &b), missing, "{name}");
        assert_eq!(gaps(&a, &b).is_empty(), covers(&a, &b), "{name}");
    }
}

/// What the format exists for: Loro writes a vector in hash-table order, so
/// a live document and the same document reloaded need not agree.
#[test]
fn a_reloaded_document_has_the_same_bytes() {
    use dr_corpus::rng::Rng;
    use loro::{ExportMode, LoroDoc};
    let mut rng = Rng::stream(11, "vv", 0);
    let mut loro_differs = 0;
    for _ in 0..200 {
        let live = LoroDoc::new();
        for _ in 0..6 {
            let peer = LoroDoc::new();
            peer.set_peer_id(rng.below(u64::MAX - 5)).unwrap();
            peer.get_text("t").insert(0, "字").unwrap();
            live.import(&peer.export(ExportMode::all_updates()).unwrap())
                .unwrap();
        }
        let reloaded = LoroDoc::new();
        reloaded
            .import(&live.export(ExportMode::Snapshot).unwrap())
            .unwrap();
        let (a, b) = (live.oplog_vv(), reloaded.oplog_vv());
        assert_eq!(a, b);
        assert_eq!(encode(&a), encode(&b));
        loro_differs += usize::from(a.encode() != b.encode());
    }
    assert!(
        loro_differs > 0,
        "Loro's own encoding became canonical: this format may no longer be needed"
    );
}
