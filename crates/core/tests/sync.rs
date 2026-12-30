//! Two or more computers syncing over real connections, with fake clipboards.

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use cliplilt_core::MAX_BYTES;
use common::{Device, device, listen, pair, within};

/// Clips normally arrive within a second. Busy test machines get longer.
const SOON: Duration = Duration::from_secs(4);

/// Long enough for every waiting clip and echo to show up.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(900)).await;
}

async fn connect(from: &Device, to: &Device) {
    from.computer.connect(&to.serve()).await.unwrap();
    assert!(within(SOON, || from.sees(to) && to.sees(from)).await);
}

/// Two paired and connected computers.
async fn connected() -> (Device, Device) {
    let (mac, pc) = (device("Mac").watch(), device("PC").watch());
    pair(&mac, &pc).await;
    connect(&mac, &pc).await;
    (mac, pc)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_copy_arrives_both_ways() {
    let (mac, pc) = connected().await;
    let text = "Hello 👋🏽\r\nاردو متن\t\"quotes\" \\ \u{1}";
    mac.copy(text);
    assert!(within(SOON, || pc.text() == text).await);
    pc.copy("from the PC");
    assert!(within(SOON, || mac.text() == "from the PC").await);

    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    settle().await;
    assert_eq!(mac.saved(), [pair("PC", "from the PC"), pair("here", text)]);
    assert_eq!(pc.saved(), [pair("here", "from the PC"), pair("Mac", text)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hundred_rapid_copies_cause_no_echo() {
    let (mac, pc) = connected().await;
    for n in 1..=100 {
        mac.copy(&format!("clip {n}"));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(within(SOON, || pc.text() == "clip 100").await);
    settle().await;
    let versions = || [&mac, &pc].map(|device| device.clipboard.version.load(Ordering::SeqCst));
    let before = versions();
    assert_eq!(before[0], 100, "nothing came back to the Mac");
    settle().await;
    assert_eq!(versions(), before, "both clipboards are quiet");
    assert_eq!(
        (mac.text(), pc.text()),
        ("clip 100".into(), "clip 100".into())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn copies_at_the_same_moment_end_the_same_everywhere() {
    let (mac, pc) = connected().await;
    let laptop = device("Laptop").watch();
    for other in [&mac, &pc] {
        pair(other, &laptop).await;
        connect(other, &laptop).await;
    }
    let all = [&mac, &pc, &laptop];
    for round in 0..8 {
        for (n, device) in all.iter().enumerate() {
            device.copy(&format!("round {round} from {n}"));
            tokio::time::sleep(Duration::from_millis(round * 20)).await;
        }
        let agreed = || {
            let texts = all.map(Device::text);
            texts[0].starts_with(&format!("round {round} ")) && texts.iter().all(|t| *t == texts[0])
        };
        settle().await;
        assert!(within(SOON, agreed).await, "{:?}", all.map(Device::text));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn missed_copies_are_not_fetched_and_the_next_one_wins() {
    let (mac, pc) = (device("Mac").watch(), device("PC").watch());
    pair(&mac, &pc).await;
    pc.copy("on the PC");
    for n in 0..4 {
        mac.copy(&format!("missed {n}"));
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    connect(&pc, &mac).await;
    settle().await;
    assert_eq!(mac.text(), "missed 3");
    assert_eq!(pc.text(), "on the PC");

    // The PC has made fewer copies, but its next one is still the newest.
    pc.copy("next");
    assert!(within(SOON, || mac.text() == "next").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_computer_neither_sends_nor_accepts() {
    let (mac, pc) = connected().await;
    pc.copy("before");
    assert!(within(SOON, || mac.text() == "before").await);

    pc.devices.set_paused(true).unwrap();
    for n in 0..3 {
        mac.copy(&format!("not for the PC {n}"));
        settle().await;
    }
    pc.copy("private");
    settle().await;
    assert_eq!(mac.text(), "not for the PC 2");
    assert_eq!(pc.text(), "private");
    assert_eq!(pc.saved().len(), 1);

    pc.devices.set_paused(false).unwrap();
    settle().await;
    assert_eq!(mac.text(), "not for the PC 2", "nothing is sent late");
    pc.copy("after");
    assert!(within(SOON, || mac.text() == "after").await);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_largest_clips_cross_at_the_same_time() {
    let (mac, pc) = connected().await;
    // JSON writes this character as six.
    let [a, b] = ["\u{1}", "\u{2}"].map(|c| c.repeat(MAX_BYTES));
    mac.copy(&a);
    pc.copy(&b);
    let agreed = || mac.text() == pc.text() && mac.text().len() == MAX_BYTES;
    assert!(within(4 * SOON, agreed).await);

    mac.copy(&"x".repeat(MAX_BYTES + 1));
    settle().await;
    assert_eq!(pc.text().len(), MAX_BYTES, "too large to send");
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnects_by_itself_at_the_last_known_address() {
    let (mac, pc) = (device("Mac").watch(), device("PC").watch());
    pair(&mac, &pc).await;
    let (listener, address) = listen();
    let port = listener.local_addr().unwrap().port();
    let dialer = mac.computer.clone();
    // Discovery finds nothing, so only the address from pairing is left.
    tokio::spawn(async move { dialer.stay_connected(port, |_| None).await });

    // The PC's side runs on its own runtime, so stopping it cuts every connection.
    let start_pc = |listener| {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.spawn(pc.computer.serve_peers(listener).unwrap());
        runtime
    };
    let running = start_pc(listener);
    assert!(within(3 * SOON, || mac.sees(&pc)).await);
    running.shutdown_background();
    assert!(within(SOON, || !mac.sees(&pc)).await);

    let running = start_pc(std::net::TcpListener::bind(&address).unwrap());
    assert!(within(3 * SOON, || mac.sees(&pc)).await);
    mac.copy("back again");
    assert!(within(SOON, || pc.text() == "back again").await);
    running.shutdown_background();
}
