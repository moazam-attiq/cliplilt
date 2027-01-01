//! Two computers finding each other over real mDNS on this machine.

mod common;

use std::net::ToSocketAddrs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cliplilt_core::{Computer, Devices, Discovery, Identity, local_name};
use common::{FakeClipboard, device_from};

fn computer(id: &str, name: &str) -> Computer {
    let devices = Arc::new(Devices::open(":memory:".as_ref()).unwrap());
    let identity = Identity::generate(id, name).unwrap();
    device_from(identity, devices, FakeClipboard::default()).computer
}

fn names(discovery: &Discovery) -> Vec<String> {
    discovery.found().into_iter().map(|f| f.name).collect()
}

fn within_ten_seconds(check: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn computers_find_each_other_but_not_themselves() {
    // GitHub's machines do not reliably pass multicast traffic.
    if std::env::var_os("CI").is_some() {
        return;
    }
    let service = "_cliplilt-test._tcp.local.";
    let long_name = "گھر کا کمپیوٹر ".repeat(4);
    let mac = Discovery::start(&computer("aaaaaaaa1", "Mac"), service, 1).unwrap();
    let pc = Discovery::start(&computer("bbbbbbbb2", &long_name), service, 2).unwrap();

    assert!(within_ten_seconds(
        || names(&mac).len() == 1 && names(&pc) == ["Mac"]
    ));
    let found = &mac.found()[0];
    assert_eq!((found.id.as_str(), found.port), ("bbbbbbbb2", 2));
    assert!(long_name.starts_with(&found.name) && !found.name.is_empty());
    assert!(found.address.parse::<std::net::Ipv4Addr>().is_ok());

    // An iPhone uses Apple's own lookup too, and a PC has only this name for it.
    let looked_up = || {
        let addresses = (local_name("bbbbbbbb2"), 2).to_socket_addrs();
        addresses.is_ok_and(|mut all| all.any(|a| a.ip().to_string() == found.address))
    };
    assert!(!cfg!(target_os = "macos") || within_ten_seconds(looked_up));

    drop(pc);
    assert!(
        within_ten_seconds(|| mac.found().is_empty()),
        "leaving is noticed"
    );
}
