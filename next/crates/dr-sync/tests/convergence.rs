//! Devices that write, delete, sync and restart at random, over a service
//! that loses answers and bytes, breaks down and is restored from backups
//! (M36). In the end every device holds all that was written and not
//! deleted, and there is nothing left to do.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use common::{Device, TOKEN, count};
use dr_store::StoreError;
use dr_sync::{FakeSyncServer, SyncError};
use dr_testkit::rng::Rng;

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
const STEPS: usize = 500;
const ROUTES: [&str; 6] = [
    "commit",
    "changes",
    "changes:assets",
    "fetch",
    "inventory",
    "inventory:assets",
];

/// What the devices did, and so what must be there in the end.
#[derive(Default)]
struct Written {
    /// Sentences by document.
    texts: BTreeMap<String, Vec<String>>,
    assets: BTreeMap<String, Vec<u8>>,
    /// Books, documents and attachments deleted for good.
    purged: BTreeSet<String>,
}

fn book_of(id: &str) -> &str {
    id.split('/').nth(1).unwrap()
}

impl Written {
    fn gone(&self, id: &str) -> bool {
        self.purged.contains(id) || self.purged.contains(book_of(id))
    }
}

struct Run {
    server: FakeSyncServer,
    devices: Vec<Device>,
    written: Written,
    rng: Rng,
    now_ms: u64,
    seed: u64,
}

impl Run {
    fn new(seed: u64) -> Self {
        let server = FakeSyncServer::start(TOKEN);
        let devices = (0..3).map(|_| Device::new(&server)).collect();
        let mut run = Self {
            server,
            devices,
            written: Written::default(),
            rng: Rng::new(seed),
            now_ms: u64::try_from(dr_store::now_ms()).unwrap(),
            seed,
        };
        // The last document of a book takes the book with it, so each has
        // one that stays.
        for book in ["b1", "b2", "b3"] {
            run.devices[0]
                .write_in(book, &format!("book:{book}"), "目录")
                .unwrap();
        }
        for device in &mut run.devices {
            device.engine.set_fold_quiet(Duration::ZERO);
            device.sync();
        }
        run
    }

    fn device(&mut self) -> usize {
        self.rng.range(0, self.devices.len() - 1)
    }

    /// A document, mostly the same few.
    fn doc(&mut self) -> String {
        let book = self.rng.pick(&["b1", "b1", "b1", "b2", "b3"]).to_string();
        let n = if self.rng.chance(0.8) {
            0
        } else {
            self.rng.below(4)
        };
        format!("doc/{book}/{n}")
    }

    fn step(&mut self, step: usize) {
        let at = self.device();
        match self.rng.below(1000) {
            0..450 => {
                let doc = self.doc();
                let sentence = format!("〔{step}〕");
                let done = self.devices[at].write_in(book_of(&doc), &doc, &sentence);
                match done {
                    Ok(()) => self.written.texts.entry(doc).or_default().push(sentence),
                    Err(StoreError::Purged(_)) => assert!(self.written.gone(&doc)),
                    Err(e) => panic!("seed {} step {step}: {e}", self.seed),
                }
            }
            450..500 => {
                let book = book_of(&self.doc()).to_owned();
                let asset = format!("asset/{book}/{step}");
                let bytes = format!("synthetic attachment {step}").into_bytes();
                match self.devices[at].attach_to(&book, &asset.replace('/', "-"), &bytes) {
                    Ok(_) => drop(self.written.assets.insert(asset, bytes)),
                    Err(StoreError::Purged(_)) => assert!(self.written.gone(&asset)),
                    Err(e) => panic!("seed {} step {step}: {e}", self.seed),
                }
            }
            500..512 => {
                let doc = self.doc();
                let lib = &self.devices[at].lib;
                if lib.doc_info(&doc).unwrap().is_some() {
                    lib.purge_doc(&doc).unwrap();
                    self.written.purged.insert(doc);
                }
            }
            512..522 => {
                let assets: Vec<String> = self.written.assets.keys().cloned().collect();
                if !assets.is_empty() {
                    let asset = self.rng.pick(&assets).clone();
                    let lib = &self.devices[at].lib;
                    if self.devices[at].has_asset(&asset.replace('/', "-")) {
                        lib.purge_asset(book_of(&asset), &asset.replace('/', "-"))
                            .unwrap();
                        self.written.purged.insert(asset);
                    }
                }
            }
            // One book of the three, late.
            522..526 if step > STEPS / 2 => {
                self.devices[at].lib.purge_book("b3").unwrap();
                self.written.purged.insert("b3".into());
            }
            526..560 => {
                let route = *self.rng.pick(&ROUTES);
                self.server.lose_replies(route, 1);
            }
            560..580 => {
                let route = *self.rng.pick(&ROUTES);
                self.server.break_route(route, Some(503));
            }
            580..620 => self.all_routes_work(),
            620..640 => {
                if let Some(seq) = self.stored() {
                    self.server.corrupt_stored(seq);
                }
            }
            640..655 => {
                if let Some(seq) = self.stored() {
                    let garbled = self.rng.chance(0.5);
                    self.server.garble(seq, garbled);
                }
            }
            655..675 => {
                let device = self.devices.remove(at);
                let mut device = device.restarted(&self.server, "0.2.0-test");
                device.engine.set_fold_quiet(Duration::ZERO);
                self.devices.push(device);
            }
            675..680 => {
                self.now_ms += DAY_MS + 1;
                self.server.next_day();
            }
            _ => {
                let device = &mut self.devices[at];
                let done = device.engine.sync_once_at(&device.lib, TOKEN, self.now_ms);
                match done {
                    Ok(_) => {}
                    Err(SyncError::Server { status: 503, .. } | SyncError::Offline(_)) => {}
                    Err(e) => panic!("seed {} step {step}: {e:?}", self.seed),
                }
            }
        }
    }

    /// Something with bytes in the feed.
    fn stored(&mut self) -> Option<u64> {
        let records = self.server.records();
        let seqs: Vec<u64> = records
            .iter()
            .filter(|r| r.text("sha256").is_some())
            .map(|r| r.seq)
            .collect();
        (!seqs.is_empty()).then(|| *self.rng.pick(&seqs))
    }

    fn all_routes_work(&self) {
        for route in ROUTES {
            self.server.break_route(route, None);
            self.server.lose_replies(route, 0);
        }
    }

    /// Nothing breaks any more, and one more device joins; everybody syncs
    /// once a day.
    fn settle(&mut self) {
        self.all_routes_work();
        for record in self.server.records() {
            self.server.garble(record.seq, false);
        }
        for day in 0..6 {
            // It reads bytes nobody asked for since they were lost.
            if day == 3 {
                self.devices.push(Device::new(&self.server));
            }
            self.now_ms += DAY_MS + 1;
            self.server.next_day();
            for device in &mut self.devices {
                device
                    .engine
                    .sync_once_at(&device.lib, TOKEN, self.now_ms)
                    .unwrap_or_else(|e| panic!("seed {}: {e:?}", self.seed));
            }
        }
        self.server.forget_requests();
        self.now_ms += DAY_MS + 1;
        for device in &mut self.devices {
            device
                .engine
                .sync_once_at(&device.lib, TOKEN, self.now_ms)
                .unwrap();
        }
        let seed = self.seed;
        assert_eq!(count(&self.server, "commit"), 0, "seed {seed}: settled");
        assert_eq!(count(&self.server, "fetch"), 0, "seed {seed}: settled");
    }

    fn check(&self) {
        let seed = self.seed;
        let newcomer = self.devices.last().unwrap();
        for (at, device) in self.devices.iter().enumerate() {
            for (doc, sentences) in &self.written.texts {
                let text = device.text(doc);
                if self.written.gone(doc) {
                    assert_eq!(text, None, "seed {seed} device {at}: {doc} is deleted");
                    continue;
                }
                let text = text.unwrap_or_else(|| panic!("seed {seed} device {at}: no {doc}"));
                for sentence in sentences {
                    assert_eq!(
                        text.matches(sentence).count(),
                        1,
                        "seed {seed} device {at}: {sentence} in {doc}"
                    );
                }
                assert_eq!(Some(text), newcomer.text(doc), "seed {seed} device {at}");
            }
            for (asset, bytes) in &self.written.assets {
                let id = asset.replace('/', "-");
                let here = device
                    .lib
                    .asset(&id, dr_store::asset::Variant::Source)
                    .unwrap()
                    .map(|a| std::fs::read(a.path).unwrap());
                let expected = (!self.written.gone(asset)).then(|| bytes.clone());
                assert_eq!(here, expected, "seed {seed} device {at}: {asset}");
            }
            assert_eq!(
                device.engine.set_aside_counts(&device.lib).unwrap(),
                (0, 0),
                "seed {seed} device {at}"
            );
            assert!(!device.engine.has_pending_uploads(&device.lib).unwrap());
        }
    }
}

#[test]
fn whatever_happens_all_devices_end_up_with_the_same() {
    let seeds: u64 = std::env::var("DR_SYNC_SEEDS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(8);
    std::thread::scope(|scope| {
        for lane in 0..4 {
            scope.spawn(move || {
                for seed in (1..=seeds).filter(|seed| seed % 4 == lane) {
                    let mut run = Run::new(seed);
                    let mut backup = run.server.backup();
                    for step in 0..STEPS {
                        match run.rng.below(200) {
                            0 => backup = run.server.backup(),
                            1 => run.server.restore(backup.clone()),
                            _ => run.step(step),
                        }
                    }
                    run.settle();
                    run.check();
                }
            });
        }
    });
}
