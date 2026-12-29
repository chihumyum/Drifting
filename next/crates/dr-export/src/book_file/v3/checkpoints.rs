//! Rebase complete entry checkpoints along with their operation history.
//! A manifest is structured data, not authored text. Its title/reason and
//! unknown fields stay literal; only its declared identities/versions move.

use super::*;
use dr_workspace::{commands::v3::snapshots as api, naming};

fn frontiers(encoded: &str) -> Result<loro::Frontiers> {
    // The shared hex reader indexes byte pairs. Reject non-ASCII before it
    // sees an untrusted archive string, including a split UTF-8 code point.
    if !encoded.is_ascii() {
        return Err(damaged("checkpoint version is not hex"));
    }
    naming::frontiers_from_hex(encoded).map_err(damaged)
}

fn mapped_version(rw: &Rewrite, encoded: &str) -> Result<String> {
    let mapped = frontiers(encoded)?
        .iter()
        .map(|mut id| {
            rw.id(&mut id);
            id
        })
        .collect();
    Ok(naming::frontiers_hex(&mapped))
}

fn document<'a>(
    cache: &'a mut HashMap<String, LoroDoc>,
    read: &Contents,
    rewrite: Option<&Rewrite>,
    id: &str,
) -> Result<&'a LoroDoc> {
    if !cache.contains_key(id) {
        let (_, bytes) = read
            .docs
            .iter()
            .find(|(doc, _)| *doc == id)
            .ok_or_else(|| damaged(format!("checkpoint document is missing: {id}")))?;
        let doc = if let Some(rw) = rewrite {
            rw.doc(id, bytes)?
        } else {
            let doc = LoroDoc::new();
            schema::configure(&doc);
            doc.import(bytes).map_err(damaged)?;
            doc
        };
        cache.insert(id.into(), doc);
    }
    Ok(&cache[id])
}

/// Check and rebase every manifest ever stored in `checkpoints:<book>`
/// (`changes`, `paths`: that document's history), the thinned ones included.
pub(super) fn prepare(
    read: &Contents,
    rw: &mut Rewrite,
    changes: &[JsonChange],
    paths: &Paths,
) -> Result<()> {
    let mut source_docs = HashMap::new();
    let mut rewritten_docs = HashMap::new();
    // Include past inserts even when a later retention operation deleted the
    // point: archive import carries complete history, not only today's map.
    for change in changes {
        for op in &change.ops {
            let JsonOpContent::Map(MapOp::Insert {
                key,
                value: LoroValue::String(encoded),
            }) = &op.content
            else {
                continue;
            };
            if paths.path(&op.container) != ["entry_checkpoints"] {
                continue;
            }
            let mut payload: serde_json::Value = serde_json::from_str(encoded).map_err(damaged)?;
            let point: api::Point = serde_json::from_value(payload.clone()).map_err(damaged)?;
            if point.format != 1
                || point.id != *key
                || point.book != read.book
                || api::checkpoint_manifest_checksum(&point).map_err(damaged)? != point.checksum
            {
                return Err(damaged(
                    "checkpoint format, identity or checksum is invalid",
                ));
            }
            for id in point.bodies.keys() {
                if !matches!(DocId::parse(id), Ok(DocId::Body(body)) if body.entry().as_str() == point.entry)
                {
                    return Err(damaged("checkpoint contains a foreign body"));
                }
            }
            let identity = |id: &str| {
                rw.ids
                    .get(id)
                    .cloned()
                    .ok_or_else(|| damaged(format!("checkpoint identity is missing: {id}")))
            };
            let mut mapped = point.clone();
            mapped.id = identity(&point.id)?;
            mapped.book = identity(&point.book)?;
            mapped.entry = identity(&point.entry)?;
            mapped.book_version = mapped_version(rw, &point.book_version)?;
            mapped.bodies = point
                .bodies
                .iter()
                .map(|(id, version)| {
                    let id = rw
                        .doc_id(id)
                        .ok_or_else(|| damaged("missing body identity"))?;
                    Ok((id, mapped_version(rw, version)?))
                })
                .collect::<Result<_>>()?;

            // One whose body was damaged where it was stored: the export
            // went without it, or the author wrote the body anew since.
            // There is no history to check it against, or to go back to. It
            // stays in the list with the fingerprint it had, which matches
            // nothing, so a preview or a restore of it is refused.
            let mut whole = true;
            for (id, version) in &point.bodies {
                whole = read.docs.iter().any(|(doc, _)| doc == id)
                    && reaches(document(&mut source_docs, read, None, id)?, version)?;
                if !whole {
                    break;
                }
            }
            if whole {
                mapped.content_hash = moved_hash(
                    read,
                    rw,
                    &point,
                    &mapped,
                    (&mut source_docs, &mut rewritten_docs),
                )?;
            }
            mapped.checksum = api::checkpoint_manifest_checksum(&mapped).map_err(damaged)?;
            let fields = serde_json::to_value(mapped).map_err(damaged)?;
            payload
                .as_object_mut()
                .ok_or_else(|| damaged("checkpoint manifest is not an object"))?
                .extend(fields.as_object().expect("Point is an object").clone());
            rw.checkpoints.insert(
                encoded.to_string(),
                serde_json::to_string(&payload).map_err(damaged)?,
            );
        }
    }
    Ok(())
}

/// Whether `doc`'s history goes back to `version`.
fn reaches(doc: &LoroDoc, version: &str) -> Result<bool> {
    let has = doc.oplog_vv();
    Ok(frontiers(version)?.iter().all(|id| has.includes_id(id)))
}

/// The fingerprint of `point`'s history once rewritten (`mapped`: the point
/// with its identities moved), the history as it came checked first.
fn moved_hash(
    read: &Contents,
    rw: &Rewrite,
    point: &api::Point,
    mapped: &api::Point,
    (source_docs, rewritten_docs): (&mut HashMap<String, LoroDoc>, &mut HashMap<String, LoroDoc>),
) -> Result<String> {
    let mut original = BTreeMap::new();
    let mut rewritten = BTreeMap::new();
    for (id, version) in
        std::iter::once((format!("book:{}", point.book), point.book_version.clone()))
            .chain(point.bodies.clone())
    {
        let old = document(source_docs, read, None, &id)?
            .fork_at(&frontiers(&version)?)
            .map_err(damaged)?;
        let new = document(rewritten_docs, read, Some(rw), &id)?
            .fork_at(&frontiers(&mapped_version(rw, &version)?)?)
            .map_err(damaged)?;
        original.insert(id.clone(), old);
        rewritten.insert(
            rw.doc_id(&id)
                .ok_or_else(|| damaged("missing checkpoint document"))?,
            new,
        );
    }
    if !api::checkpoint_history_matches(
        &original,
        &api::EntryIn {
            book: point.book.clone(),
            entry: point.entry.clone(),
        },
        &point.content_hash,
    )
    .map_err(damaged)?
    {
        return Err(damaged(
            "checkpoint historical content does not match its manifest",
        ));
    }
    // The fingerprint covers entry-owned state and body versions; the
    // manifests themselves live in another document. A rewritten
    // manifest carries the fingerprint of its rewritten history.
    api::checkpoint_history_fingerprint(
        &rewritten,
        &api::EntryIn {
            book: mapped.book.clone(),
            entry: mapped.entry.clone(),
        },
    )
    .map_err(damaged)
}
