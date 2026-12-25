//! The main scenarios against a real sync service (M36). Ignored: they need
//! one running, and its database to make accounts, restore a backup and lose
//! bytes the way only an operator or an accident can.
//!
//! ```sh
//! DR_SYNC_REAL_SERVER=http://localhost:3131 \
//! DR_SYNC_REAL_SQL="docker exec -i <postgres> psql -U drifting -d drifting_hosted -XAtq -v ON_ERROR_STOP=1" \
//! cargo test -p dr-sync --test real_server -- --ignored
//! ```

mod common;

use std::io::{Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use common::{BOOK, Device};
use dr_sync::protocol::Channel;
use dr_sync::{CancelToken, DEFAULT_HARD_LIMIT_BYTES, DEFAULT_QUOTA_BYTES, SyncError};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
const TABLES: [&str; 3] = ["sync_loro_stream", "sync_loro_doc", "sync_loro_object"];

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set (see this file's head)"))
}

fn sql(query: &str) -> String {
    let command = env("DR_SYNC_REAL_SQL");
    let mut words = command.split_whitespace();
    let mut psql = Command::new(words.next().expect("a command"))
        .args(words)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the database");
    let mut stdin = psql.stdin.take().unwrap();
    stdin.write_all(query.as_bytes()).unwrap();
    drop(stdin);
    let out = psql.wait_with_output().unwrap();
    assert!(out.status.success(), "{query}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// A signed-in account that holds nothing.
struct Account {
    origin: String,
    id: String,
    token: String,
}

impl Account {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = format!(
            "c1-{}-{}-{}",
            std::process::id(),
            dr_store::now_ms(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let token = format!("synthetic-token-{id}");
        sql(&format!(
            r#"insert into "user" (id, name, email, "emailVerified", "createdAt", "updatedAt")
               values ('{id}', 'Synthetic', '{id}@example.test', true, now(), now());
               insert into session (id, "expiresAt", token, "createdAt", "updatedAt", "userId")
               values ('{id}', now() + interval '1 day', '{token}', now(), now(), '{id}');"#
        ));
        Self {
            origin: env("DR_SYNC_REAL_SERVER"),
            id,
            token,
        }
    }

    fn device(&self) -> Device {
        Device::signed_in(&self.origin, &self.token)
    }

    /// Rows in the feed.
    fn active(&self, more: &str) -> u64 {
        let id = &self.id;
        let count = sql(&format!(
            "select count(*) from sync_loro_object
             where owner_id = '{id}' and superseded_at is null {more}"
        ));
        count.parse().unwrap()
    }

    fn set_used(&self, bytes: u64) {
        let id = &self.id;
        sql(&format!(
            "update sync_loro_stream set used_bytes = {bytes} where owner_id = '{id}'"
        ));
    }

    /// Copies the account's rows; the answer puts them back, as a database
    /// restored from a backup would have them.
    fn backup(&self) -> impl FnOnce() + use<> {
        let id = self.id.clone();
        let name = format!("t_{}", id.replace('-', "_"));
        for table in TABLES {
            sql(&format!(
                "create table {name}_{table} as select * from {table} where owner_id = '{id}'"
            ));
        }
        move || {
            let put_back: String = TABLES
                .iter()
                .map(|table| {
                    format!(
                        "delete from {table} where owner_id = '{id}';
                         insert into {table} select * from {name}_{table};
                         drop table {name}_{table};"
                    )
                })
                .collect();
            sql(&format!(
                "begin; {put_back}
                 update sync_loro_stream set lineage = gen_random_uuid() where owner_id = '{id}';
                 commit;"
            ));
        }
    }
}

fn now() -> u64 {
    u64::try_from(dr_store::now_ms()).unwrap()
}

fn assert_same(a: &Device, b: &Device) {
    let ids = |d: &Device| -> Vec<String> {
        let docs = d.lib.docs(None, None).unwrap();
        docs.into_iter().map(|d| d.doc_id).collect()
    };
    let assets = |d: &Device| -> Vec<(String, String)> {
        let assets = d.lib.assets_of_book(BOOK).unwrap();
        assets.into_iter().map(|a| (a.asset_id, a.sha256)).collect()
    };
    assert_eq!(ids(a), ids(b));
    for id in ids(a) {
        assert_eq!(a.text(&id), b.text(&id), "{id}");
    }
    assert_eq!(assets(a), assets(b));
}

/// Bytes that do not compress.
fn noise(len: usize) -> Vec<u8> {
    let mut rng = dr_testkit::rng::Rng::new(len as u64);
    (0..len.div_ceil(8))
        .flat_map(|_| rng.next_u64().to_le_bytes())
        .take(len)
        .collect()
}

#[test]
#[ignore = "needs a real sync service"]
fn devices_exchange_documents_attachments_and_deletions() {
    let account = Account::new();
    let mut a = account.device();
    a.write("book:b1", "目录");
    for i in 0..600 {
        a.write(&format!("doc:{i:03}"), &format!("第 {i} 章。"));
    }
    a.write("doc:long", &"雨下了一夜，街上的灯都还亮着。".repeat(4000));
    a.attach("asset-small", b"synthetic attachment");
    a.attach("asset-stored", &noise(300 * 1024));
    a.attach("asset-streamed", &noise(12 * 1024 * 1024));
    let sent = a.sync();
    assert_eq!((sent.uploaded_docs, sent.uploaded_assets), (602, 3));

    let mut b = account.device();
    let start = Instant::now();
    let report = b.sync();
    println!("a new device: {:?}, {report:?}", start.elapsed());
    assert_eq!((report.downloaded_docs, report.downloaded_assets), (602, 3));
    assert_same(&a, &b);

    b.write("doc:001", "乙接着写。");
    b.lib.purge_doc("doc:002").unwrap();
    b.lib.purge_asset(BOOK, "asset-small").unwrap();
    b.sync();
    a.write("doc:001", "甲也接着写。");
    a.sync();
    b.sync();
    assert_same(&a, &b);
    assert_eq!(a.text("doc:002"), None);
    assert!(!a.has_asset("asset-small"));

    a.lib.purge_book(BOOK).unwrap();
    a.sync();
    b.sync();
    assert!(b.lib.docs(None, None).unwrap().is_empty());
    assert_eq!(account.active("and size > 0"), 0);
    for device in [&a, &b] {
        assert_eq!(device.engine.set_aside_counts(&device.lib).unwrap(), (0, 0));
        assert!(!device.engine.has_pending_uploads(&device.lib).unwrap());
    }
}

#[test]
#[ignore = "needs a real sync service"]
fn a_book_with_a_thousand_checklist_items_syncs() {
    let account = Account::new();
    let mut a = account.device();
    let (info, bytes, vv) = common::checklist_book(1000);
    a.store(&info, bytes);
    assert_eq!(a.sync().uploaded_docs, 1);
    let mut b = account.device();
    b.sync();
    assert_eq!(b.lib.head(&info.doc_id).unwrap().unwrap().vv, vv);
}

#[test]
#[ignore = "needs a real sync service"]
fn a_long_tail_becomes_one_object() {
    let account = Account::new();
    let mut a = account.device();
    let mut b = account.device();
    for i in 0..65 {
        a.write("doc:one", &format!("第 {i} 句，写完就传。"));
        a.sync();
        if i == 30 {
            b.sync();
        }
    }
    assert_eq!(account.active(""), 65);
    a.engine.set_fold_quiet(Duration::ZERO);
    assert_eq!(a.sync().uploaded_complete, 1);
    assert_eq!(account.active(""), 1);
    assert_eq!(a.sync().uploaded_complete, 0);
    b.write("doc:one", "乙写的一句。");
    b.sync();
    a.sync();
    let mut c = account.device();
    c.sync();
    assert_same(&a, &b);
    assert_same(&a, &c);
}

#[test]
#[ignore = "needs a real sync service"]
fn a_restored_database_gets_back_what_it_lost() {
    let account = Account::new();
    let mut a = account.device();
    a.write("doc:one", "备份以前。");
    a.write("doc:gone", "后来删掉的。");
    a.sync();
    let mut b = account.device();
    b.sync();
    let restore = account.backup();
    a.write("doc:one", "甲确认过的。");
    a.write("doc:new", "甲新写的一章。");
    a.attach("asset-new", b"after the backup");
    a.lib.purge_doc("doc:gone").unwrap();
    a.sync();
    b.sync();
    b.write("doc:one", "乙确认过的。");
    b.sync();
    restore();

    a.sync();
    b.sync();
    a.sync();
    let mut c = account.device();
    c.sync();
    assert_same(&a, &b);
    assert_same(&a, &c);
    assert_eq!(
        c.text("doc:one").as_deref(),
        Some("备份以前。甲确认过的。乙确认过的。")
    );
    assert_eq!(c.text("doc:gone"), None);
    assert!(c.has_asset("asset-new"));
}

#[test]
#[ignore = "needs a real sync service"]
fn bytes_the_service_lost_come_back() {
    let account = Account::new();
    let mut a = account.device();
    a.write("doc:one", "一。");
    a.write("doc:two", "二。");
    a.sync();
    let mut b = account.device();
    b.sync();
    a.write("doc:one", "坏掉的一句。");
    a.write("doc:two", "好的一句。");
    a.sync();
    let id = &account.id;
    sql(&format!(
        "update sync_loro_object set bytes = set_byte(bytes, size - 1, get_byte(bytes, size - 1) # 1)
         where owner_id = '{id}' and doc_id = 'doc:one' and seq = (
           select max(seq) from sync_loro_object where owner_id = '{id}' and doc_id = 'doc:one')"
    ));
    b.sync();
    assert_eq!(b.text("doc:one").as_deref(), Some("一。"));
    assert_eq!(b.text("doc:two").as_deref(), Some("二。好的一句。"));
    assert_eq!(b.engine.set_aside_counts(&b.lib).unwrap(), (1, 0));
    assert_eq!(a.sync().uploaded_complete, 1);
    b.sync();
    b.sync();
    assert_same(&a, &b);
    assert_eq!(b.engine.set_aside_counts(&b.lib).unwrap(), (0, 0));
}

#[test]
#[ignore = "needs a real sync service"]
fn a_full_account_still_takes_text_and_deletions() {
    let account = Account::new();
    let mut a = account.device();
    a.write("doc:one", "一。");
    a.write("doc:two", "二。");
    a.sync();
    account.set_used(DEFAULT_QUOTA_BYTES);
    a.attach("asset-one", b"no room for it");
    a.write("doc:one", "正文照走。");
    let full = a.try_sync().unwrap_err();
    assert!(full.is_quota_exceeded(), "{full:?}");
    let mut b = account.device();
    b.sync();
    assert_eq!(b.text("doc:one").as_deref(), Some("一。正文照走。"));

    account.set_used(DEFAULT_HARD_LIMIT_BYTES);
    a.write("doc:one", "这一句放不下。");
    a.lib.purge_doc("doc:two").unwrap();
    assert!(a.try_sync().unwrap_err().is_quota_exceeded());
    b.sync();
    assert_eq!(b.text("doc:two"), None, "the deletion went out");
    assert_eq!(b.text("doc:one").as_deref(), Some("一。正文照走。"));
    account.set_used(0);
    a.sync();
    b.sync();
    assert_same(&a, &b);
}

#[test]
#[ignore = "needs a real sync service"]
fn news_ends_a_wait_and_so_does_cancelling() {
    let account = Account::new();
    let mut a = account.device();
    a.write("doc:one", "一。");
    a.sync();
    let mut b = account.device();
    b.sync();
    let from = b.engine.listen_from().unwrap();
    let cancel = CancelToken::default();
    let client = b.engine.client().with_cancel(cancel.clone());
    let wait = || client.changes(&account.token, Channel::Docs, Some(&from.cursor), 1, 25);
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| wait().map(|page| (page.records.len(), Instant::now())));
        std::thread::sleep(Duration::from_secs(1));
        assert!(!waiting.is_finished());
        a.write("doc:one", "新来的。");
        let written = Instant::now();
        a.sync();
        let (records, heard) = waiting.join().unwrap().unwrap();
        assert_eq!(records, 1);
        println!("heard {:?} after it was written", heard - written);
        assert!(heard - written < Duration::from_secs(5));
    });
    b.sync();
    let from = b.engine.listen_from().unwrap();
    std::thread::scope(|scope| {
        let waiting = scope
            .spawn(|| client.changes(&account.token, Channel::Docs, Some(&from.cursor), 1, 25));
        std::thread::sleep(Duration::from_secs(1));
        assert!(!waiting.is_finished());
        let start = Instant::now();
        cancel.cancel();
        let ended = waiting.join().unwrap().unwrap_err();
        assert!(matches!(ended, SyncError::Cancelled), "{ended:?}");
        assert!(start.elapsed() < Duration::from_millis(500));
    });
}

#[test]
#[ignore = "needs a real sync service"]
fn of_two_first_imports_one_takes_the_account() {
    let account = Account::new();
    let lossy = LossyLine::to(&account.origin);
    let mut a = Device::signed_in(&lossy.origin, &account.token);
    let mut b = account.device();
    for i in 0..5 {
        a.write(&format!("doc:a{i}"), "甲导入的。");
        b.write(&format!("doc:b{i}"), "乙导入的。");
    }
    lossy.lose_next_answer();
    a.engine.claim_account(&a.lib, &account.token).unwrap_err();
    assert_eq!(account.active(""), 5, "it arrived, the answer did not");
    a.engine.claim_account(&a.lib, &account.token).unwrap();
    let refused = b.engine.claim_account(&b.lib, &account.token).unwrap_err();
    assert!(matches!(refused, SyncError::StreamNotEmpty), "{refused:?}");
    a.sync();
    assert_eq!(account.active(""), 5);
}

#[test]
#[ignore = "needs a real sync service"]
fn the_same_import_on_another_device_does_not_take_the_account_too() {
    let account = Account::new();
    let (mut a, mut b) = (account.device(), account.device());
    common::import_the_same(&[&a, &b]);
    a.engine.claim_account(&a.lib, &account.token).unwrap();
    for _ in 0..2 {
        let refused = b.engine.claim_account(&b.lib, &account.token).unwrap_err();
        assert!(matches!(refused, SyncError::StreamNotEmpty), "{refused:?}");
    }
}

#[test]
#[ignore = "needs a real sync service"]
fn a_lost_answer_costs_a_question_not_a_copy() {
    let account = Account::new();
    let lossy = LossyLine::to(&account.origin);
    let mut a = Device::signed_in(&lossy.origin, &account.token);
    a.write("doc:one", "一。");
    a.sync();
    a.write("doc:one", "二。");
    lossy.lose_next_answer();
    a.try_sync().unwrap_err();
    assert_eq!(account.active(""), 2);
    a.write("doc:one", "三。");
    a.sync();
    a.sync();
    let mut b = account.device();
    b.sync();
    assert_same(&a, &b);
    assert!(account.active("") <= 3);
}

#[test]
#[ignore = "needs a real sync service"]
fn the_daily_comparison_finds_what_went_missing() {
    let account = Account::new();
    let mut a = account.device();
    a.write("doc:one", "一。");
    a.write("doc:two", "二。");
    a.attach("asset-one", b"synthetic attachment");
    a.sync();
    let id = &account.id;
    sql(&format!(
        "delete from sync_loro_object where owner_id = '{id}' and (doc_id = 'doc:one' or asset_id = 'asset-one');
         delete from sync_loro_doc where owner_id = '{id}' and doc_id = 'doc:one';"
    ));
    a.engine
        .sync_once_at(&a.lib, &account.token, now() + DAY_MS + 1)
        .unwrap();
    let mut b = account.device();
    b.sync();
    assert_same(&a, &b);
}

#[test]
#[ignore = "needs a real sync service"]
fn an_emptied_account_stays_empty() {
    let account = Account::new();
    let mut a = account.device();
    a.write("doc:one", "一。");
    a.sync();
    let id = &account.id;
    sql(&format!(
        "delete from sync_loro_object where owner_id = '{id}';
         delete from sync_loro_doc where owner_id = '{id}';
         update sync_loro_stream set generation = generation + 1, head = 0, used_bytes = 0
         where owner_id = '{id}';"
    ));
    a.write("doc:one", "二。");
    let stopped = a.try_sync().unwrap_err();
    assert!(matches!(stopped, SyncError::StreamReset), "{stopped:?}");
    assert_eq!(account.active(""), 0);
    assert_eq!(a.text("doc:one").as_deref(), Some("一。二。"));
}

/// A line to the service that can swallow an answer.
struct LossyLine {
    origin: String,
    lose: Arc<AtomicBool>,
}

impl LossyLine {
    fn to(origin: &str) -> Self {
        let address = origin.trim_start_matches("http://").to_owned();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let line = Self {
            origin: format!("http://{}", listener.local_addr().unwrap()),
            lose: Arc::default(),
        };
        let lose = Arc::clone(&line.lose);
        // Ends with the test's process.
        std::thread::spawn(move || {
            for device in listener.incoming().flatten() {
                let service = TcpStream::connect(&address).unwrap();
                let (from, to) = (device.try_clone().unwrap(), service.try_clone().unwrap());
                std::thread::spawn(move || copy(from, to, &AtomicBool::new(false)));
                let lose = Arc::clone(&lose);
                std::thread::spawn(move || copy(service, device, &lose));
            }
        });
        line
    }

    fn lose_next_answer(&self) {
        self.lose.store(true, Ordering::SeqCst);
    }
}

fn copy(mut from: TcpStream, mut to: TcpStream, lose: &AtomicBool) {
    let mut chunk = [0; 64 * 1024];
    while let Ok(n @ 1..) = from.read(&mut chunk) {
        if lose.swap(false, Ordering::SeqCst) || to.write_all(&chunk[..n]).is_err() {
            break;
        }
    }
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}
