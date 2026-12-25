//! Who the app is, for the simulator's keychain.
//!
//! iOS keeps an app's secrets under its application identifier, which it
//! reads from the signature. A simulator build is signed ad hoc and has no
//! such signature; the simulator reads the same facts from a section of the
//! executable instead (as Xcode's own builds carry them). Without it every
//! keychain call fails: no account service, no keys kept for the Agent. A
//! build for a device gets them from its provisioning profile.

use std::{env, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=Simulator.entitlements");
    let simulator = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios")
        && env::var("CARGO_CFG_TARGET_ABI").as_deref() == Ok("sim");
    if simulator {
        let dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
        let file = dir.join("Simulator.entitlements");
        println!(
            "cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__entitlements,{}",
            file.display()
        );
    }
}
