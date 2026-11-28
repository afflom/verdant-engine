//! `VE-84`: the release capsule is the kernel Prism alone; each service is a Prism of its own.

use std::process::Command;
use verdant_core::operator::{VerdantOperatorChannel, SERVICE_PINS_PATH, SERVICE_PRISM_PARTS};
use verdant_core::vcs::VerdantReleaseCapsule;

#[test]
fn kernel_capsule_holds_only_the_kernel_and_pins_each_service_prism_ve_84() {
    let root = super::repo_root();
    let ch = VerdantOperatorChannel::new("sunspire-regatta").expect("operator channel");
    let rel = std::env::temp_dir().join(format!("verdant-ve84-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&rel);
    let pin = ch
        .pack_repo_release_capsule(&root, "2.22.4", 38, &rel, vec![], "stitch://verdant/studio")
        .expect("pack release");

    let holo = std::fs::read(rel.join(format!("verdant-v{}.holo", pin.release_version))).unwrap();
    let kernel = VerdantReleaseCapsule::verify_and_unpack(&holo).expect("kernel capsule");
    for part in SERVICE_PRISM_PARTS {
        assert!(
            !kernel
                .payloads
                .keys()
                .any(|p| p.starts_with(&format!("{part}/"))),
            "kernel capsule still holds {part}/"
        );
    }
    let pins: serde_json::Value =
        serde_json::from_slice(&kernel.payloads[SERVICE_PINS_PATH]).expect("service pins");
    assert_eq!(
        pins.as_object().map(|m| m.len()),
        Some(SERVICE_PRISM_PARTS.len())
    );

    let verified = ch.verify_release_dir(&rel).expect("verify release");
    assert!(verified.contains("services=4"), "{verified}");

    let o = Command::new("node")
        .current_dir(&root)
        .arg("crates/conformance/tests/engine/check-service-prisms.mjs")
        .arg(&rel)
        .output()
        .expect("run check-service-prisms.mjs");
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success() && stdout.contains("services=catalogs,demo,docs,studio"),
        "frame could not rebuild the service Prisms: stdout={stdout} stderr={}",
        String::from_utf8_lossy(&o.stderr)
    );

    // A corrupted service shard is refused: the kernel's pin no longer matches what it rebuilds.
    let shard = rel.join("shards/studio/shard-7.stch");
    let mut bytes = std::fs::read(&shard).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&shard, bytes).unwrap();
    assert!(
        ch.verify_release_dir(&rel).is_err(),
        "corrupted service shard accepted"
    );

    let _ = std::fs::remove_dir_all(&rel);
}
