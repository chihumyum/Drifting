//! The account's stream as the contract defines it, in memory: what the real
//! service keeps in `sync_loro_stream`, `sync_loro_doc` and
//! `sync_loro_object`. Refuses exactly what the service refuses.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use loro::VersionVector;
use serde_json::{Map, Value, json};

use crate::protocol::{
    COMP_ZSTD, ChangesPage, Channel, CommitReply, CommitResult, CommitStatus, DocTally, FeedRecord,
    FetchHeader, FetchStatus, FetchedObject, HostedUsage, MAX_BATCH_BYTES, MAX_BATCH_ITEMS,
    MAX_CHANGES_PAGE, MAX_FETCH_OBJECT_BYTES, MAX_INVENTORY_PAGE, MAX_OBJECT_BYTES, MAX_RAW_BYTES,
    SyncItem, WantedDoc, decode_vv, encode_vv, sha256_digest,
};

/// An HTTP answer other than success.
pub(super) struct Refusal {
    pub status: u16,
    pub body: Value,
}

pub(super) type Answer<T> = Result<T, Refusal>;

pub(super) fn refuse(status: u16, code: &str, message: impl Into<String>) -> Refusal {
    Refusal {
        status,
        body: json!({ "code": code, "message": message.into() }),
    }
}

/// One object or tombstone.
#[derive(Clone)]
pub(super) struct Row {
    pub seq: u64,
    pub id: String,
    pub item: Map<String, Value>,
    pub channel: Channel,
    /// `None` for a tombstone.
    pub body: Option<Arc<Vec<u8>>>,
    /// No longer in the feed; the bytes stay until they are released.
    pub superseded: bool,
    pub released: bool,
    /// Left out of the feed for now (a test's gap).
    pub withheld: bool,
    /// Served with a flipped byte (a test's bad line).
    pub garbled: bool,
}

impl Row {
    pub fn text(&self, field: &str) -> Option<&str> {
        self.item.get(field).and_then(Value::as_str)
    }

    fn size(&self) -> u64 {
        self.body.as_ref().map_or(0, |b| b.len() as u64)
    }

    fn live(&self) -> bool {
        !self.superseded && !self.withheld
    }

    fn intact(&self) -> bool {
        match (&self.body, self.text("sha256")) {
            (Some(body), Some(sha256)) => sha256_digest(body) == sha256,
            _ => true,
        }
    }

    fn record(&self) -> FeedRecord {
        FeedRecord {
            seq: self.seq,
            id: self.id.clone(),
            item: self.item.clone(),
        }
    }
}

#[derive(Clone, Default)]
struct Doc {
    kind: String,
    book_id: Option<String>,
    vv: VersionVector,
    /// Operations or a registration were stored (a tombstone alone is not).
    exists: bool,
    purged: bool,
    wanted: bool,
    /// Lost bytes left rows that `vv` does not reach.
    gapped: bool,
}

/// One account's stream.
#[derive(Clone)]
pub(super) struct Log {
    pub generation: u64,
    pub lineage: String,
    pub head: u64,
    pub rows: Vec<Row>,
    docs: BTreeMap<String, Doc>,
    books: BTreeSet<String>,
    assets_purged: BTreeMap<String, String>,
    pub quota_bytes: u64,
    pub hard_limit_bytes: u64,
    pub used_override: Option<u64>,
    reported: BTreeSet<String>,
    lineages: u64,
}

/// Fields an item may carry; any other is a `400`.
fn known_fields(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "update" => &[
            "type", "docId", "kind", "bookId", "format", "startVv", "endVv", "size", "sha256",
            "comp", "rawSize", "enc",
        ],
        "asset" => &[
            "type", "assetId", "variant", "bookId", "mime", "ext", "width", "height", "size",
            "sha256", "comp", "rawSize", "enc",
        ],
        "docPurge" => &["type", "docId", "kind", "bookId", "purgedMs"],
        "bookPurge" => &["type", "bookId", "purgedMs"],
        "assetPurge" => &["type", "assetId", "bookId", "purgedMs"],
        _ => return None,
    })
}

fn result(status: CommitStatus) -> CommitResult {
    CommitResult {
        status,
        seq: None,
        have: None,
        code: None,
        message: None,
        sha256: None,
        doc: None,
    }
}

fn invalid(code: &str, message: impl Into<String>) -> CommitResult {
    CommitResult {
        code: Some(code.into()),
        message: Some(message.into()),
        ..result(CommitStatus::Invalid)
    }
}

impl Log {
    pub fn new(quota_bytes: u64, hard_limit_bytes: u64) -> Self {
        Self {
            generation: 1,
            lineage: "l1".into(),
            head: 0,
            rows: Vec::new(),
            docs: BTreeMap::new(),
            books: BTreeSet::new(),
            assets_purged: BTreeMap::new(),
            quota_bytes,
            hard_limit_bytes,
            used_override: None,
            reported: BTreeSet::new(),
            lineages: 1,
        }
    }

    pub fn stream(&self) -> String {
        format!("{}.{}", self.generation, self.lineage)
    }

    /// A database restored from `backup`: its content, under a new lineage.
    pub fn restore(&mut self, backup: Log) {
        let lineages = self.lineages + 1;
        *self = Log {
            lineage: format!("l{lineages}"),
            lineages,
            ..backup
        };
    }

    /// An operator's reset: nothing left, a new generation.
    pub fn reset(&mut self) {
        let fresh = Log::new(self.quota_bytes, self.hard_limit_bytes);
        *self = Log {
            generation: self.generation + 1,
            lineages: self.lineages,
            lineage: self.lineage.clone(),
            ..fresh
        };
    }

    /// Refuses a request that names another stream.
    pub fn check_stream(&self, named: Option<&str>) -> Answer<()> {
        let Some(named) = named else {
            return Ok(());
        };
        if named == self.stream() {
            return Ok(());
        }
        let generation = named.split('.').next().unwrap_or_default();
        Err(
            self.other_stream(if generation == self.generation.to_string() {
                "STREAM_RESTORED"
            } else {
                "STREAM_RESET"
            }),
        )
    }

    fn other_stream(&self, code: &str) -> Refusal {
        Refusal {
            status: 409,
            body: json!({ "code": code, "message": "another stream", "stream": self.stream() }),
        }
    }

    pub fn usage(&self) -> HostedUsage {
        HostedUsage {
            used_bytes: self.used_override.unwrap_or_else(|| {
                self.rows
                    .iter()
                    .filter(|r| !r.superseded)
                    .map(Row::size)
                    .sum()
            }),
            quota_bytes: self.quota_bytes,
            hard_limit_bytes: self.hard_limit_bytes,
        }
    }

    pub fn commit(&mut self, header: &[u8], mut bodies: &[u8]) -> Answer<CommitReply> {
        let bad = |message: String| refuse(400, "INVALID_BATCH", message);
        let header: Map<String, Value> =
            serde_json::from_slice(header).map_err(|e| bad(e.to_string()))?;
        if let Some(field) = header
            .keys()
            .find(|k| !matches!(k.as_str(), "expectEmpty" | "items"))
        {
            return Err(bad(format!("unknown field {field}")));
        }
        let expect_empty = match header.get("expectEmpty") {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(bad("expectEmpty is not a boolean".into())),
        };
        let items = header
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| bad("items is missing".into()))?;
        if items.is_empty() || items.len() > MAX_BATCH_ITEMS {
            return Err(bad(format!("{} items", items.len())));
        }
        if items.len() > 1 && bodies.len() as u64 > MAX_BATCH_BYTES {
            return Err(bad("several items are at most 8 MiB".into()));
        }
        if bodies.len() as u64 > MAX_OBJECT_BYTES {
            return Err(refuse(413, "OBJECT_TOO_LARGE", "at most 64 MiB"));
        }
        let mut parsed = Vec::new();
        for item in items {
            let fields = item
                .as_object()
                .ok_or_else(|| bad("an item is not an object".into()))?;
            let kind = fields.get("type").and_then(Value::as_str).unwrap_or("");
            let known = known_fields(kind).ok_or_else(|| bad(format!("unknown type {kind}")))?;
            if let Some(field) = fields.keys().find(|k| !known.contains(&k.as_str())) {
                return Err(bad(format!("unknown field {field} in {kind}")));
            }
            let body = if matches!(kind, "update" | "asset") {
                let size = fields
                    .get("size")
                    .and_then(Value::as_u64)
                    .and_then(|size| usize::try_from(size).ok())
                    .ok_or_else(|| bad("an invalid size".into()))?;
                if size > bodies.len() {
                    return Err(bad("the bodies are cut short".into()));
                }
                let (body, rest) = bodies.split_at(size);
                bodies = rest;
                Some(body.to_vec())
            } else {
                None
            };
            // A bad value inside an item is that item's own result.
            let typed = serde_json::from_value::<SyncItem>(item.clone());
            parsed.push((typed, fields.clone(), body));
        }
        if !bodies.is_empty() {
            return Err(bad(format!("{} bytes too many", bodies.len())));
        }
        let before = expect_empty.then(|| self.clone());
        let results: Vec<CommitResult> = parsed
            .into_iter()
            .map(|(item, fields, body)| match item {
                Ok(item) => self.judge(&item, fields, body),
                Err(e) => invalid("INVALID_ITEM", e.to_string()),
            })
            .collect();
        // A first batch whose answer was lost comes again as it was.
        let again = !results.iter().any(|r| r.status == CommitStatus::Stored)
            && results.iter().any(|r| r.status == CommitStatus::Present);
        if let Some(before) = before
            && before.head != 0
            && !again
        {
            *self = before;
            return Err(refuse(412, "STREAM_NOT_EMPTY", "the stream is not empty"));
        }
        Ok(CommitReply {
            stream: self.stream(),
            results,
            usage: self.usage(),
        })
    }

    fn judge(
        &mut self,
        item: &SyncItem,
        fields: Map<String, Value>,
        body: Option<Vec<u8>>,
    ) -> CommitResult {
        if let (Some(sha256), Some(body)) = (item.sha256(), &body)
            && sha256_digest(body) != sha256
        {
            return invalid("HASH_MISMATCH", "the body does not match its sha256");
        }
        match item {
            SyncItem::Update { .. } => self.judge_update(item, fields, body.unwrap_or_default()),
            SyncItem::Asset {
                asset_id,
                variant,
                book_id,
                size,
                ..
            } => {
                if self.books.contains(book_id) || self.assets_purged.contains_key(asset_id) {
                    return result(CommitStatus::Purged);
                }
                let same = |r: &Row| {
                    !r.superseded
                        && r.text("assetId") == Some(asset_id)
                        && r.text("variant") == Some(variant)
                };
                if let Some(first) = self.rows.iter().find(|r| same(r)) {
                    return CommitResult {
                        sha256: first.text("sha256").map(str::to_owned),
                        ..result(CommitStatus::Present)
                    };
                }
                if self.over(*size, 0, self.quota_bytes.min(self.hard_limit_bytes)) {
                    return result(CommitStatus::Quota);
                }
                self.store(fields, Channel::Assets, body)
            }
            SyncItem::DocPurge {
                doc_id,
                kind,
                book_id,
                ..
            } => {
                if book_id.as_ref().is_some_and(|b| self.books.contains(b)) {
                    return result(CommitStatus::Present);
                }
                let doc = self.docs.entry(doc_id.clone()).or_default();
                if doc.purged {
                    return result(CommitStatus::Present);
                }
                if doc.exists && (doc.kind != *kind || doc.book_id != *book_id) {
                    return invalid("IDENTITY_MISMATCH", doc_id);
                }
                doc.kind.clone_from(kind);
                doc.book_id.clone_from(book_id);
                doc.purged = true;
                doc.wanted = false;
                self.supersede(|r| r.text("docId") == Some(doc_id));
                self.store(fields, Channel::Docs, None)
            }
            SyncItem::BookPurge { book_id, .. } => {
                if !self.books.insert(book_id.clone()) {
                    return result(CommitStatus::Present);
                }
                for doc in self.docs.values_mut() {
                    if doc.book_id.as_deref() == Some(book_id) {
                        doc.purged = true;
                        doc.wanted = false;
                    }
                }
                self.supersede(|r| r.text("bookId") == Some(book_id));
                self.store(fields, Channel::Docs, None)
            }
            SyncItem::AssetPurge {
                asset_id, book_id, ..
            } => {
                if self.books.contains(book_id) || self.assets_purged.contains_key(asset_id) {
                    return result(CommitStatus::Present);
                }
                if self.rows.iter().any(|r| {
                    !r.superseded
                        && r.text("assetId") == Some(asset_id)
                        && r.text("bookId") != Some(book_id)
                }) {
                    return invalid("IDENTITY_MISMATCH", asset_id);
                }
                self.assets_purged.insert(asset_id.clone(), book_id.clone());
                self.supersede(|r| r.text("assetId") == Some(asset_id));
                self.store(fields, Channel::Assets, None)
            }
        }
    }

    fn judge_update(
        &mut self,
        item: &SyncItem,
        fields: Map<String, Value>,
        body: Vec<u8>,
    ) -> CommitResult {
        let SyncItem::Update {
            doc_id,
            kind,
            book_id,
            start_vv,
            end_vv,
            comp,
            raw_size,
            ..
        } = item
        else {
            unreachable!("only updates are judged here");
        };
        match (comp.as_deref(), raw_size) {
            (None, None) => {}
            (Some(COMP_ZSTD), Some(raw)) if *raw <= MAX_RAW_BYTES => {}
            _ => return invalid("INVALID_ITEM", "comp and rawSize go together"),
        }
        let (Ok(start), Ok(end)) = (decode_vv(start_vv), decode_vv(end_vv)) else {
            return invalid("INVALID_ITEM", "not a canonical version vector");
        };
        let doc = self.docs.get(doc_id).cloned().unwrap_or_default();
        if doc.purged || book_id.as_ref().is_some_and(|b| self.books.contains(b)) {
            return result(CommitStatus::Purged);
        }
        if doc.exists && (doc.kind != *kind || doc.book_id != *book_id) {
            return invalid("IDENTITY_MISMATCH", doc_id);
        }
        let complete = start.is_empty();
        let covered: Vec<u64> = if complete {
            self.rows
                .iter()
                .filter(|r| {
                    !r.superseded
                        && r.text("docId") == Some(doc_id)
                        && r.text("endVv")
                            .and_then(|vv| decode_vv(vv).ok())
                            .is_some_and(|vv| dr_store::vv::covers(&end, &vv))
                })
                .map(|r| r.seq)
                .collect()
        } else {
            Vec::new()
        };
        let whole = complete && dr_store::vv::covers(&end, &doc.vv);
        if doc.exists && dr_store::vv::covers(&doc.vv, &end) {
            // Nothing new: stored only as a fold, or to repair the document.
            if covered.len() < 2 && !(doc.wanted && whole) {
                return CommitResult {
                    doc: Some(self.tally(doc_id)),
                    ..result(CommitStatus::Present)
                };
            }
        } else if !dr_store::vv::covers(&doc.vv, &start) {
            return CommitResult {
                have: Some(encode_vv(&doc.vv)),
                ..result(CommitStatus::MissingBase)
            };
        }
        let freed: u64 = self
            .rows
            .iter()
            .filter(|r| covered.contains(&r.seq))
            .map(Row::size)
            .sum();
        if self.over(body.len() as u64, freed, self.hard_limit_bytes) {
            return result(CommitStatus::Quota);
        }
        self.supersede(|r| covered.contains(&r.seq));
        let mut stored = self.store(fields, Channel::Docs, Some(body));
        self.docs.insert(
            doc_id.clone(),
            Doc {
                kind: kind.clone(),
                book_id: book_id.clone(),
                wanted: doc.wanted && !whole,
                vv: dr_store::vv::union(&doc.vv, &end),
                exists: true,
                purged: false,
                gapped: doc.gapped,
            },
        );
        // A row that fills a gap brings back what lay beyond it.
        if doc.gapped {
            self.measure(doc_id);
        }
        stored.doc = Some(self.tally(doc_id));
        stored
    }

    /// Judged on what an item adds once the rows it replaces are freed.
    fn over(&self, added: u64, freed: u64, limit: u64) -> bool {
        added > freed && self.usage().used_bytes + added - freed > limit
    }

    /// The document's newest complete history, and what follows it.
    fn tally(&self, doc_id: &str) -> DocTally {
        let empty = encode_vv(&VersionVector::new());
        let live: Vec<&Row> = self
            .rows
            .iter()
            .filter(|r| !r.superseded && r.body.is_some() && r.text("docId") == Some(doc_id))
            .collect();
        let full = live
            .iter()
            .rfind(|r| r.text("startVv") == Some(&empty))
            .map(|r| (r.seq, r.size()));
        let tail = live
            .iter()
            .filter(|r| full.is_none_or(|(seq, _)| r.seq != seq));
        DocTally {
            tail_count: tail.clone().count() as u64,
            tail_bytes: tail.map(|r| r.size()).sum(),
            full_bytes: full.map_or(0, |(_, size)| size),
        }
    }

    fn supersede(&mut self, rows: impl Fn(&Row) -> bool) {
        for row in &mut self.rows {
            // Tombstones are permanent.
            if row.body.is_some() && rows(row) {
                row.superseded = true;
            }
        }
    }

    pub fn store(
        &mut self,
        item: Map<String, Value>,
        channel: Channel,
        body: Option<Vec<u8>>,
    ) -> CommitResult {
        self.head += 1;
        let seq = self.head;
        let mut item = item;
        item.insert("createdAt".into(), "2026-12-25T00:00:00Z".into());
        self.rows.push(Row {
            seq,
            id: format!("o{seq:08}"),
            item,
            channel,
            body: body.map(Arc::new),
            superseded: false,
            released: false,
            withheld: false,
            garbled: false,
        });
        CommitResult {
            seq: Some(seq),
            ..result(CommitStatus::Stored)
        }
    }

    pub fn lose(&mut self, subject: &str) {
        self.rows
            .retain(|r| r.text("docId").or(r.text("assetId")) != Some(subject));
        self.docs.remove(subject);
        self.assets_purged.remove(subject);
    }

    /// Stores an item past every check, and lets what the service knows of a
    /// document follow when the two agree.
    pub fn insert(
        &mut self,
        item: Map<String, Value>,
        channel: Channel,
        body: Option<Vec<u8>>,
    ) -> CommitResult {
        let field = |name: &str| item.get(name).and_then(Value::as_str).map(str::to_owned);
        if let (Some(doc_id), Some(kind)) = (field("docId"), field("kind")) {
            let doc = self.docs.entry(doc_id).or_default();
            if !doc.exists && !doc.purged {
                doc.kind = kind.clone();
                doc.book_id = field("bookId");
            }
            if doc.kind == kind && doc.book_id == field("bookId") {
                if let Some(end) = field("endVv").and_then(|vv| decode_vv(&vv).ok()) {
                    doc.vv = dr_store::vv::union(&doc.vv, &end);
                    doc.exists = true;
                } else {
                    doc.purged = true;
                }
            }
        }
        self.store(item, channel, body)
    }

    pub fn cursor(&self, channel: Channel, seq: u64) -> String {
        URL_SAFE_NO_PAD.encode(format!("{}|{}|{seq}", self.stream(), channel.as_str()))
    }

    fn read_cursor(&self, channel: Channel, cursor: &str) -> Answer<u64> {
        let malformed = || refuse(400, "INVALID_CURSOR", "malformed cursor");
        let text = URL_SAFE_NO_PAD
            .decode(cursor)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .ok_or_else(malformed)?;
        let parts: Vec<&str> = text.split('|').collect();
        let [stream, named, seq] = parts[..] else {
            return Err(malformed());
        };
        let seq: u64 = seq.parse().map_err(|_| malformed())?;
        self.check_stream(Some(stream))?;
        if named != channel.as_str() {
            return Err(malformed());
        }
        if seq > self.head {
            return Err(self.other_stream("STREAM_RESTORED"));
        }
        Ok(seq)
    }

    pub fn changes(
        &self,
        channel: Channel,
        cursor: Option<&str>,
        limit: usize,
    ) -> Answer<ChangesPage> {
        if !(1..=MAX_CHANGES_PAGE).contains(&limit) {
            return Err(refuse(400, "INVALID_LIMIT", limit.to_string()));
        }
        let after = cursor.map_or(Ok(0), |c| self.read_cursor(channel, c))?;
        let mut rows = self
            .rows
            .iter()
            .filter(|r| r.channel == channel && r.seq > after && r.live());
        let records: Vec<FeedRecord> = rows.by_ref().take(limit).map(Row::record).collect();
        let has_more = rows.next().is_some();
        let examined = if has_more {
            records.last().map_or(after, |r| r.seq)
        } else {
            self.head
        };
        let wanted = self
            .docs
            .iter()
            .filter(|(_, d)| channel == Channel::Docs && d.wanted)
            .take(100)
            .map(|(id, d)| WantedDoc {
                doc_id: id.clone(),
                vv: encode_vv(&d.vv),
            })
            .collect();
        Ok(ChangesPage {
            stream: self.stream(),
            records,
            cursor: self.cursor(channel, examined),
            has_more,
            wanted,
        })
    }

    /// The bytes of `id`, unless they are gone or not what the row says:
    /// such a row is taken out, and its document asked for again.
    pub fn object(&mut self, id: &str) -> Option<(Arc<Vec<u8>>, String)> {
        let row = self
            .rows
            .iter_mut()
            .find(|r| r.id == id && !r.released && r.body.is_some())?;
        if !row.intact() {
            row.released = true;
            let active = !std::mem::replace(&mut row.superseded, true);
            let doc = row.text("docId").map(str::to_owned);
            if let Some(doc) = doc.filter(|_| active) {
                self.measure(&doc);
                self.want(&doc);
            }
            return None;
        }
        let body = Arc::clone(row.body.as_ref()?);
        let sha256 = row.text("sha256")?.to_owned();
        if row.garbled {
            let mut bytes = (*body).clone();
            if let Some(byte) = bytes.last_mut() {
                *byte ^= 0xff;
            }
            return Some((Arc::new(bytes), sha256));
        }
        Some((body, sha256))
    }

    pub fn fetch(&mut self, ids: &[String]) -> Answer<(FetchHeader, Vec<Arc<Vec<u8>>>)> {
        if ids.is_empty() || ids.len() > MAX_BATCH_ITEMS {
            return Err(refuse(400, "INVALID_REQUEST", format!("{} ids", ids.len())));
        }
        let mut bodies: Vec<Arc<Vec<u8>>> = Vec::new();
        let mut objects = Vec::new();
        for id in ids {
            let sent: u64 = bodies.iter().map(|b| b.len() as u64).sum();
            let (status, found) = match self.object(id) {
                None => (FetchStatus::Gone, None),
                Some((body, _)) if body.len() as u64 > MAX_FETCH_OBJECT_BYTES => {
                    (FetchStatus::Deferred, None)
                }
                Some((body, _))
                    if !bodies.is_empty() && sent + body.len() as u64 > MAX_BATCH_BYTES =>
                {
                    (FetchStatus::Deferred, None)
                }
                Some((body, sha256)) => (FetchStatus::Ok, Some((body, sha256))),
            };
            objects.push(FetchedObject {
                id: id.clone(),
                status,
                size: found.as_ref().map(|(b, _)| b.len() as u64),
                sha256: found.as_ref().map(|(_, s)| s.clone()),
            });
            bodies.extend(found.map(|(b, _)| b));
        }
        Ok((
            FetchHeader {
                stream: self.stream(),
                objects,
            },
            bodies,
        ))
    }

    pub fn inventory(&self, channel: Channel, after: &str, limit: usize) -> Answer<Value> {
        if !(1..=MAX_INVENTORY_PAGE).contains(&limit) {
            return Err(refuse(400, "INVALID_LIMIT", limit.to_string()));
        }
        let (field, all): (&str, Vec<(String, Value)>) = match channel {
            Channel::Docs => (
                "docs",
                self.docs
                    .iter()
                    .map(|(id, d)| {
                        (
                            id.clone(),
                            json!({
                                "docId": id, "kind": d.kind, "bookId": d.book_id,
                                "vv": encode_vv(&d.vv), "purged": d.purged,
                            }),
                        )
                    })
                    .collect(),
            ),
            Channel::Assets => {
                let mut assets: Vec<(String, Value)> = self
                    .rows
                    .iter()
                    .filter(|r| r.channel == Channel::Assets && r.body.is_some() && !r.superseded)
                    .filter_map(|r| {
                        let (id, variant) = (r.text("assetId")?, r.text("variant")?);
                        Some((
                            format!("{id}/{variant}"),
                            json!({
                                "assetId": id, "variant": variant,
                                "bookId": r.text("bookId"), "purged": false,
                            }),
                        ))
                    })
                    .chain(self.assets_purged.iter().map(|(id, book)| {
                        (
                            id.clone(),
                            json!({ "assetId": id, "bookId": book, "purged": true }),
                        )
                    }))
                    .collect();
                assets.sort_by(|a, b| a.0.cmp(&b.0));
                ("assets", assets)
            }
        };
        let mut rest = all.into_iter().filter(|(key, _)| key.as_str() > after);
        let page: Vec<(String, Value)> = rest.by_ref().take(limit).collect();
        let has_more = rest.next().is_some();
        let mut out = json!({
            "stream": self.stream(),
            "after": page.last().map(|(key, _)| key),
            "hasMore": has_more,
        });
        out[field] = page.into_iter().map(|(_, v)| v).collect();
        if channel == Channel::Docs {
            let first = after.is_empty();
            let books = self.books.iter().filter(|_| first);
            out["books"] = books.map(|b| json!({ "bookId": b })).collect();
        }
        Ok(out)
    }

    /// A device's report: the document is asked for in full, at most once a
    /// day.
    pub fn damaged(&mut self, id: &str) {
        let row = self.rows.iter().find(|r| r.id == id && !r.superseded);
        if let Some(doc) = row.and_then(|r| r.text("docId")).map(str::to_owned)
            && self.reported.insert(doc.clone())
        {
            self.want(&doc);
        }
    }

    /// A document's vector, told from its rows: how far the operations of
    /// each peer reach without a gap.
    fn measure(&mut self, doc_id: &str) {
        let mut spans: BTreeMap<u64, Vec<(i32, i32)>> = BTreeMap::new();
        let mut ends = VersionVector::new();
        for row in &self.rows {
            let vv = |field| row.text(field).and_then(|vv| decode_vv(vv).ok());
            if row.superseded || row.text("docId") != Some(doc_id) {
                continue;
            }
            let (Some(start), Some(end)) = (vv("startVv"), vv("endVv")) else {
                continue;
            };
            for (peer, to) in end.iter() {
                let from = start.get(peer).copied().unwrap_or(0);
                spans.entry(*peer).or_default().push((from, *to));
            }
            ends = dr_store::vv::union(&ends, &end);
        }
        let mut vv = VersionVector::new();
        for (peer, mut spans) in spans {
            spans.sort_unstable();
            let reached = spans.iter().fold(0, |reached, (from, to)| {
                if *from > reached {
                    reached
                } else {
                    reached.max(*to)
                }
            });
            if reached > 0 {
                vv.insert(peer, reached);
            }
        }
        if let Some(doc) = self.docs.get_mut(doc_id) {
            doc.gapped = !dr_store::vv::covers(&vv, &ends);
            doc.vv = vv;
        }
    }

    /// A day goes by: a report counts again.
    pub fn next_day(&mut self) {
        self.reported.clear();
    }

    fn want(&mut self, doc_id: &str) {
        if let Some(doc) = self.docs.get_mut(doc_id)
            && !doc.purged
        {
            doc.wanted = true;
        }
    }

    pub fn wants(&self, doc_id: &str) -> bool {
        self.docs.get(doc_id).is_some_and(|d| d.wanted)
    }

    pub fn doc_vv(&self, doc_id: &str) -> VersionVector {
        self.docs
            .get(doc_id)
            .map(|d| d.vv.clone())
            .unwrap_or_default()
    }
}
