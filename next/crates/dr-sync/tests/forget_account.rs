//! A library whose account was deleted forgets the service, keeps every word and file,
//! and can start over with another account.

mod common;

use common::{Device, TOKEN, doc_info, update};
use dr_store::ServiceInventory;
use dr_sync::{FakeSyncServer, SYNC_STATE_SCOPE, forget_account};
use loro::VersionVector;

#[test]
fn forgetting_an_account_leaves_the_books_and_nothing_of_the_service() {
    let old = FakeSyncServer::start(TOKEN);
    let mut other = Device::new(&old);
    other.write("doc:theirs", "另一台写的。");
    other.sync();
    let mut device = Device::new(&old);
    device.write("doc:one", "一。");
    device.write_in("b2", "doc:gone", "删掉的。").unwrap();
    device.attach("asset-one", b"synthetic attachment");
    device.sync();
    device.lib.purge_book("b2").unwrap();
    device.sync();
    // A record of a later version, set aside.
    let mut unknown = update(
        &doc_info("doc:later", "opaque-kind", Some(common::BOOK)),
        &VersionVector::default(),
        &VersionVector::default(),
    );
    unknown["type"] = "somethingNew".into();
    old.insert_record(unknown, None);
    device.sync();
    assert_eq!(device.lib.quarantined().unwrap().len(), 1);
    assert!(device.lib.docs_with_local_changes().unwrap().is_empty());
    assert!(device.lib.assets_pending_upload().unwrap().is_empty());
    device.write("doc:one", "没传上去。");

    // Twice, as a stop right after would have it.
    for _ in 0..2 {
        forget_account(&device.lib).unwrap();
        assert!(
            device
                .lib
                .local_entries(SYNC_STATE_SCOPE, None)
                .unwrap()
                .is_empty()
        );
        assert!(device.lib.quarantined().unwrap().is_empty());
        let believed = device
            .lib
            .adopt_inventory(&ServiceInventory::default())
            .unwrap();
        assert_eq!(
            (believed.docs, believed.assets, believed.purges),
            (0, 0, 0),
            "nothing was left to forget"
        );
        assert_eq!(device.text("doc:one").as_deref(), Some("一。没传上去。"));
        assert_eq!(device.text("doc:theirs").as_deref(), Some("另一台写的。"));
        assert!(device.has_asset("asset-one"));
        assert!(device.lib.book_purged("b2").unwrap());
    }

    // Another account: everything goes up, and comes down on another device.
    let new = FakeSyncServer::start("another-account-token");
    let (dir, lib) = (device.dir, device.lib);
    let engine = dr_sync::SyncEngine::new(new.base_url(), &lib).unwrap();
    let mut device = Device {
        dir,
        lib,
        engine,
        token: "another-account-token".into(),
    };
    device.sync();
    let mut second = Device::signed_in(new.base_url(), "another-account-token");
    second.sync();
    assert_eq!(second.text("doc:one").as_deref(), Some("一。没传上去。"));
    assert_eq!(second.text("doc:theirs").as_deref(), Some("另一台写的。"));
    assert!(second.has_asset("asset-one"));
    assert!(device.lib.quarantined().unwrap().is_empty());
    assert_eq!(device.corner(), None);
}
