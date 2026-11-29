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
    assert!(verified.contains("services=9"), "{verified}");

    let o = Command::new("node")
        .current_dir(&root)
        .arg("crates/conformance/tests/engine/check-service-prisms.mjs")
        .arg(&rel)
        .output()
        .expect("run check-service-prisms.mjs");
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success()
            && stdout.contains(
                "services=catalogs,demo,docs,forge,import,prover,register,starter,studio"
            ),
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

/// `VE-91`: a local pack measures the kernel Pages serves, and that kernel fits its ceiling.
#[test]
fn the_kernel_a_local_pack_measures_is_the_one_pages_serves_under_its_ceiling_ve_91() {
    use verdant_core::operator::{kernel_ceiling_refusal, missing_kernel_inputs};
    let root = super::repo_root();
    let ch = VerdantOperatorChannel::new("sunspire-regatta").expect("operator channel");
    let rel = std::env::temp_dir().join(format!("verdant-ve91-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&rel);
    let pin = ch
        .pack_repo_release_capsule(&root, "2.22.4", 38, &rel, vec![], "stitch://verdant/studio")
        .expect("pack release (run `node scripts/build-site.mjs` for app.holo and starter/)");
    let holo = std::fs::read(rel.join(format!("verdant-v{}.holo", pin.release_version))).unwrap();
    let kernel = VerdantReleaseCapsule::verify_and_unpack(&holo).expect("kernel capsule");
    assert!(
        kernel.payloads.contains_key("app.holo"),
        "kernel lacks app.holo"
    );
    for shell in ["index.html", "manifest.webmanifest", "icons/", "starter/"] {
        assert!(
            !kernel
                .payloads
                .keys()
                .any(|p| p == shell || p.starts_with(shell)),
            "kernel holds the Pages shell file {shell}"
        );
    }
    assert_eq!(kernel.manifest.compression.as_deref(), Some("gzip"));
    let pins: serde_json::Value =
        serde_json::from_slice(&kernel.payloads[SERVICE_PINS_PATH]).expect("service pins");
    assert_eq!(pins["starter"]["name"], "stitch://verdant/starter");
    let raw = std::fs::read_to_string(root.join("model/parametric-ratchet.toml")).unwrap();
    let max: usize = raw
        .lines()
        .find_map(|l| l.trim().strip_prefix("max_release_capsule_bytes = "))
        .and_then(|v| v.trim().parse().ok())
        .expect("max_release_capsule_bytes");
    assert!(
        holo.len() <= max,
        "kernel {} B over its {max} B ceiling",
        holo.len()
    );
    assert_eq!(pin.capsule_byte_len, holo.len());
    assert_eq!(kernel_ceiling_refusal(&root, holo.len()), None);
    assert_eq!(
        kernel_ceiling_refusal(&root, max + 1),
        Some(format!(
            "refused release pack: kernel capsule is {} bytes, over max_release_capsule_bytes {max} (model/parametric-ratchet.toml)",
            max + 1
        ))
    );

    let mut site: std::collections::BTreeMap<String, Vec<u8>> = kernel.payloads.clone();
    site.insert(
        "starter/index.html".to_string(),
        b"<!doctype html>".to_vec(),
    );
    for part in SERVICE_PRISM_PARTS {
        site.entry(format!("{part}/index.html"))
            .or_insert_with(|| b"<!doctype html>".to_vec());
    }
    assert!(missing_kernel_inputs(&site).is_empty());
    let mut no_holo = site.clone();
    no_holo.remove("app.holo");
    assert_eq!(
        missing_kernel_inputs(&no_holo),
        vec!["app.holo".to_string()]
    );
    let no_starter: std::collections::BTreeMap<String, Vec<u8>> = site
        .into_iter()
        .filter(|(p, _)| !p.starts_with("starter/"))
        .collect();
    assert_eq!(
        missing_kernel_inputs(&no_starter),
        vec!["starter/".to_string()]
    );

    let _ = std::fs::remove_dir_all(&rel);
}

/// `VE-85`: the kernel is keyless. The answers are Verdant Studio's `Studio.Kernel` vectors
/// (VS-279..VS-287, REQ-KERNEL-MAINTAINER), replayed against the engine's own catalog.
#[test]
fn keyless_kernel_admission_answers_as_studio_kernel_ve_85() {
    use verdant_core::kernel::{KernelCatalog, KernelCheck, KernelRecord, KernelVerification};

    let record = |kappa: &str, genesis: &str, parent: Option<&str>, verifier: &str| KernelRecord {
        kappa: kappa.to_string(),
        genesis_kappa: genesis.to_string(),
        parent: parent.map(str::to_string),
        verification: KernelVerification {
            verifier: verifier.to_string(),
            verdict: "passed".to_string(),
            checks: vec![KernelCheck {
                name: "release-verify".to_string(),
                kappa: kappa.to_string(),
                verdict: "passed".to_string(),
            }],
        },
        maintainer: "observer".to_string(),
        signature: None,
    };
    let at = |lineage: &[&str]| KernelCatalog {
        lineage: lineage.iter().map(|s| s.to_string()).collect(),
    };
    let answer = |mut catalog: KernelCatalog, r: KernelRecord| match catalog.admit(&r) {
        Ok(a) => a,
        Err(e) => e.to_string(),
    };

    // VS-279: a successor the current kernel's Observer verified.
    let mut one = at(&["kappa:k1"]);
    assert_eq!(
        one.admit(&record("kappa:k2", "kappa:k1", Some("kappa:k1"), "kappa:k1")).unwrap(),
        "admitted: kernel kappa:k2 follows kappa:k1, verified by the Observer of kappa:k1 with no key, so the global catalog's kernel pointer moves to kappa:k2 (REQ-KERNEL-MAINTAINER)"
    );
    assert_eq!(one.head(), Some("kappa:k2"));
    // VS-280: the genesis, verified by its own Observer.
    let mut empty = KernelCatalog::default();
    assert_eq!(
        empty.admit(&record("kappa:k1", "kappa:k1", None, "kappa:k1")).unwrap(),
        "admitted: kernel kappa:k1 is the kernel's genesis, its Prism ID the kappa of its genesis record, verified by its own Observer with no key (REQ-KERNEL-MAINTAINER)"
    );
    assert_eq!(empty.genesis(), Some("kappa:k1"));
    // VS-281: a signed kernel.
    let mut signed = record("kappa:k2", "kappa:k1", Some("kappa:k1"), "kappa:k1");
    signed.signature = Some("prism:alex".to_string());
    assert_eq!(
        answer(at(&["kappa:k1"]), signed),
        "refused: kernel kappa:k2 carries a key signature, but the kernel is keyless: no key can sign for it, and only the Observer's own verification admits it (REQ-KERNEL-MAINTAINER)"
    );
    // VS-287: a kernel that names a maintainer other than the Observer.
    let mut other = record("kappa:k2", "kappa:k1", Some("kappa:k1"), "kappa:k1");
    other.maintainer = "prism:alex".to_string();
    assert_eq!(
        answer(at(&["kappa:k1"]), other),
        "refused: kernel kappa:k2 names the maintainer prism:alex, but the kernel's only maintainer is the Verdant Observer (REQ-KERNEL-MAINTAINER)"
    );
    // VS-282: checks that did not pass, whether the verdict or any one check says so.
    let mut failed = record("kappa:k2", "kappa:k1", Some("kappa:k1"), "kappa:k1");
    failed.verification.checks[0].verdict = "failed".to_string();
    assert_eq!(
        answer(at(&["kappa:k1"]), failed),
        "refused: the Observer's checks did not pass on kernel kappa:k2, so it is not admitted"
    );
    // VS-283: a lineage that does not reach the genesis.
    assert_eq!(
        answer(at(&["kappa:k1"]), record("kappa:k2", "kappa:g0", Some("kappa:k1"), "kappa:k1")),
        "refused: the lineage of kernel kappa:k2 does not reach the kernel's genesis (W3C PROV-O wasDerivedFrom)"
    );
    // VS-284: derived from a kernel other than the current one, so the kernel never forks.
    assert_eq!(
        answer(
            at(&["kappa:k0", "kappa:k1"]),
            record("kappa:k2", "kappa:k0", Some("kappa:k0"), "kappa:k1")
        ),
        "refused: kernel kappa:k2 derives from kappa:k0, not from the current kernel kappa:k1"
    );
    // VS-285: verified outside the kernel.
    assert_eq!(
        answer(at(&["kappa:k1"]), record("kappa:k2", "kappa:k1", Some("kappa:k1"), "kappa:x9")),
        "refused: kernel kappa:k2 was verified by kappa:x9, not by the Observer of the current kernel kappa:k1, and no verifier outside the kernel admits a kernel"
    );
    // VS-286: a second genesis.
    assert_eq!(
        answer(at(&["kappa:k1"]), record("kappa:k9", "kappa:k9", None, "kappa:k9")),
        "refused: kernel kappa:k9 names no parent, but the kernel's genesis is already made and the current kernel is kappa:k1"
    );
    // A genesis verified by anything but its own Observer.
    assert_eq!(
        answer(
            KernelCatalog::default(),
            record("kappa:k1", "kappa:k1", None, "kappa:x9")
        ),
        "refused: the genesis kernel kappa:k1 was verified by kappa:x9, not by its own Observer"
    );
}

/// Checks `site/<part>` against its slice (`verdant/service-slice/1`): every file is the blob of
/// `from` its `source.json` names, no other file is there, and the service Prism a release packs
/// carries each one byte for byte.
fn check_service_slice(part: &str, from: &str) {
    use verdant_core::network::{ReedSolomonStitchCodec, StitchRsShard};
    use verdant_core::operator::SLICED_SERVICE_PARTS;
    use verdant_core::vcs_git::{git_object_id, GitObjectKind};
    let root = super::repo_root();
    let dir = root.join("site").join(part);
    let slice: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("source.json")).unwrap()).unwrap();
    assert_eq!(slice["spec"], "verdant/service-slice/1");
    assert_eq!(slice["from"], from);
    assert_eq!(slice["capsuleKappa"].as_str().map(str::len), Some(64));
    assert_eq!(slice["commit"].as_str().map(str::len), Some(40));
    let mut named = std::collections::BTreeSet::new();
    for f in slice["files"].as_array().expect("files") {
        let path = f["path"].as_str().unwrap();
        let bytes = std::fs::read(dir.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
        let blob = git_object_id(GitObjectKind::Blob, &bytes);
        assert_eq!(
            f["blob"].as_str(),
            Some(blob.as_str()),
            "{part}/{path} is not the blob its slice names"
        );
        named.insert(path.to_string());
    }
    let mut held = std::collections::BTreeSet::new();
    let mut stack = vec![dir.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p
                    .strip_prefix(&dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel != "source.json" {
                    held.insert(rel);
                }
            }
        }
    }
    assert_eq!(
        held, named,
        "site/{part} holds a file its slice does not name"
    );
    assert!(SERVICE_PRISM_PARTS.contains(&part));
    assert!(SLICED_SERVICE_PARTS.contains(&part));

    let ch = VerdantOperatorChannel::new("sunspire-regatta").expect("operator channel");
    let rel = std::env::temp_dir().join(format!("verdant-slice-{part}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&rel);
    let pin = ch
        .pack_repo_release_capsule(&root, "2.22.4", 38, &rel, vec![], "stitch://verdant/studio")
        .expect("pack release");
    let holo = std::fs::read(rel.join(format!("verdant-v{}.holo", pin.release_version))).unwrap();
    let kernel = VerdantReleaseCapsule::verify_and_unpack(&holo).expect("kernel capsule");
    let pins: serde_json::Value =
        serde_json::from_slice(&kernel.payloads[SERVICE_PINS_PATH]).expect("service pins");
    let service_pin = &pins[part];
    assert_eq!(service_pin["name"], format!("stitch://verdant/{part}"));
    let k = service_pin["dataShardsK"].as_u64().unwrap() as usize;
    let parity: Vec<StitchRsShard> = service_pin["shardFiles"].as_array().unwrap()[k..]
        .iter()
        .map(|f| {
            let raw = std::fs::read(rel.join("shards").join(f.as_str().unwrap())).unwrap();
            StitchRsShard::from_binary_stch2(&raw).unwrap()
        })
        .collect();
    let service = VerdantReleaseCapsule::verify_and_unpack(
        &ReedSolomonStitchCodec::recover_k_of_n(&parity).expect("recover service"),
    )
    .expect("service capsule");
    for f in slice["files"].as_array().unwrap() {
        let path = format!("{part}/{}", f["path"].as_str().unwrap());
        let bytes = service
            .payloads
            .get(&path)
            .unwrap_or_else(|| panic!("{path} not packed"));
        assert_eq!(
            Some(git_object_id(GitObjectKind::Blob, bytes).as_str()),
            f["blob"].as_str(),
            "the {part} Prism does not carry {path} byte for byte"
        );
    }
    let _ = std::fs::remove_dir_all(&rel);
}

/// `VE-93`: the import page is a slice of Verdant Studio's history served as its own Prism.
#[test]
fn the_import_page_is_a_slice_of_a_hosted_history_served_as_its_own_prism_ve_93() {
    check_service_slice("import", "stitch://verdant/studio");
}

/// `VE-97`: the prism-code closure Studio's gate loads is a slice of prismpm served as its own Prism.
#[test]
fn the_gate_prover_is_a_slice_of_prismpm_served_as_its_own_prism_ve_97() {
    check_service_slice("prover", "stitch://verdant/prismpm");
    let slice: serde_json::Value = serde_json::from_slice(
        &std::fs::read(super::repo_root().join("site/prover/source.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(slice["prefix"], "sdk/npm/prism-code/");
    let paths: Vec<&str> = slice["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    for needed in [
        "src/journey/toolchain.mjs",
        "src/journey/prove-core.mjs",
        "src/journey/build-core.mjs",
        "src/journey/guest/evaluator.wasm",
    ] {
        assert!(paths.contains(&needed), "the prover slice lacks {needed}");
    }
    assert_eq!(
        paths
            .iter()
            .filter(|p| p.starts_with("wasm/pinned/"))
            .count(),
        1 + 1 + 1 + 1,
        "the prover slice carries LexLean, Lean's loader, kernel and library"
    );
    let o = Command::new("node")
        .current_dir(super::repo_root())
        .arg("crates/conformance/tests/engine/check-prover-slice.mjs")
        .output()
        .expect("run check-prover-slice.mjs");
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success() && stdout.contains("prover-slice: VERIFIED files="),
        "the view does not answer the gate's capsule paths from the slice: stdout={stdout} stderr={}",
        String::from_utf8_lossy(&o.stderr)
    );
}

/// `VE-98`: the engine's ID register at one of its own commits is a slice served as its own Prism.
#[test]
fn the_engine_id_register_is_a_slice_of_its_own_history_served_as_its_own_prism_ve_98() {
    check_service_slice("register", "stitch://verdant/engine");
    let root = super::repo_root();
    let slice: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("site/register/source.json")).unwrap())
            .unwrap();
    let commit = slice["commit"].as_str().unwrap();
    let o = Command::new("git")
        .current_dir(&root)
        .args(["merge-base", "--is-ancestor", commit, "HEAD"])
        .status()
        .expect("git merge-base");
    assert!(
        o.success(),
        "the register's commit {commit} is not in this history"
    );
    let paths: Vec<&str> = slice["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            "model/ids.toml",
            "model/authorities.toml",
            "site/generated/release-ledger.json"
        ]
    );
}
