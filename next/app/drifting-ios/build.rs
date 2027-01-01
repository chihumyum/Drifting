//! Who the app is, for the simulator's keychain.
//!
//! iOS keeps an app's secrets under its application identifier, which it
//! reads from the signature. A simulator build is signed ad hoc and has no
//! such signature; the simulator reads the same facts from a section of the
//! executable instead (as Xcode's own builds carry them). Without it every
//! keychain call fails: no account service, no keys kept for the Agent. A
//! build for a device gets them from its provisioning profile.

use std::{env, fs, path::PathBuf};

/// The bundle ids of dr-platform's `DEVELOPMENT` and `RELEASE` (a test in
/// main.rs checks them).
const DEVELOPMENT: &str = "cc.drifting.next.dev";
const RELEASE: &str = "cc.drifting.client";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Simulator.entitlements");
    let simulator = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios")
        && env::var("CARGO_CFG_TARGET_ABI").as_deref() == Ok("sim");
    if simulator {
        let id = match env::var_os("CARGO_FEATURE_RELEASE_IDENTITY") {
            Some(_) => RELEASE,
            None => DEVELOPMENT,
        };
        let template = fs::read_to_string("Simulator.entitlements").expect("it is here");
        let file = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets it"))
            .join("Simulator.entitlements");
        fs::write(&file, template.replace("%BUNDLE_ID%", id)).expect("OUT_DIR can be written");
        println!(
            "cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__entitlements,{}",
            file.display()
        );
    }
}
