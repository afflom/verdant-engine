//! The kernel Prism and its service Prisms (`operator_services.rs`, `VE-84`).
//!
//! The release capsule every subscriber hosts is the kernel: the Observer, its organs, Stitch and
//! the frame. Each service part is a Prism of its own, packed and sharded apart from the kernel, so
//! a person holds only the services they use. The kernel capsule carries every service's pin at
//! [`SERVICE_PINS_PATH`], so a service is trusted because the kernel names it.

use super::*;

/// Service parts packed as their own Prisms (`<part>/` in the distilled site tree).
/// `starter/` is the Browser 3D Starter the frame routes (`stitch://verdant/starter`); it is a
/// service like the others, so the kernel carries its pin and not its files (`VE-91`). `import/` is
/// the repository import page, a slice of Verdant Studio's forge served as its own small Prism so a
/// browser fetches only that page and its adapter (`site/import/source.json`, `VE-93`). `prover/` is
/// the prism-code closure Verdant Studio's gate loads (its browser prover, Lean's kernel and
/// library, LexLean and the evaluator guest), a slice of `stitch://verdant/prismpm` (`VE-97`).
/// `register/` is the engine's conformance ID register, authorities and release ledger at one
/// commit of its own history, which Verdant Studio binds by URL and SHA-256 (`VE-98`).
pub const SERVICE_PRISM_PARTS: &[&str] = &[
    "studio", "catalogs", "demo", "docs", "forge", "starter", "import", "prover", "register",
];

/// Service parts that are slices of another Verdant-hosted history (`<part>/source.json`,
/// `verdant/service-slice/1`): each file is that history's Git blob, carried byte for byte.
pub const SLICED_SERVICE_PARTS: &[&str] = &["import", "prover", "register"];

/// Whether `rel`, a path in the site tree, lies in a sliced service part.
pub fn in_sliced_part(rel: &str) -> bool {
    SLICED_SERVICE_PARTS
        .iter()
        .any(|part| rel.strip_prefix(part).is_some_and(|r| r.starts_with('/')))
}

/// Kernel-capsule path of the service pins, keyed by part.
pub const SERVICE_PINS_PATH: &str = "generated/service-pins.json";

/// One service Prism's pin, carried inside the kernel capsule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicePrismPin {
    /// Verdant name of the service (`stitch://verdant/<part>`).
    pub name: String,
    /// SHA-256 of the service capsule.
    pub capsule_kappa: String,
    /// Byte length of the service capsule.
    pub capsule_byte_len: usize,
    /// Reed-Solomon data shards needed to rebuild it.
    pub data_shards_k: u8,
    /// Total shards written.
    pub total_shards_n: u8,
    /// Shard files, relative to the release `shards/` directory.
    pub shard_files: Vec<String>,
}

/// The kernel inputs Pages ships that a distilled site tree lacks (`VE-91`): Studio and the
/// catalogs load `app.holo`, and the frame routes every service part by the pin the kernel carries,
/// so a tree without them packs a smaller kernel than the one subscribers are served.
pub fn missing_kernel_inputs(files: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let mut missing = Vec::new();
    if !files.contains_key("app.holo") {
        missing.push("app.holo".to_string());
    }
    for part in SERVICE_PRISM_PARTS {
        let prefix = format!("{part}/");
        if !files.keys().any(|p| p.starts_with(&prefix)) {
            missing.push(prefix);
        }
    }
    missing
}

/// The refusal for a kernel capsule of `capsule_bytes` over the repository's
/// `max_release_capsule_bytes` (`VE-91`), read from the same `model/parametric-ratchet.toml` the
/// local ratchet reads, so a pack on Pages and one on a contributor's machine fail alike.
#[cfg(not(target_arch = "wasm32"))]
pub fn kernel_ceiling_refusal(repo_root: &Path, capsule_bytes: usize) -> Option<String> {
    let max = crate::ratchet_sync::surface_ceiling(repo_root, "max_release_capsule_bytes")?;
    (capsule_bytes as u64 > max).then(|| {
        format!(
            "refused release pack: kernel capsule is {capsule_bytes} bytes, over max_release_capsule_bytes {max} (model/parametric-ratchet.toml)"
        )
    })
}

fn refused(detail: String) -> ObserverModelError {
    ObserverModelError::CommunicationEnvelopeRejected {
        channel: CommunicationChannelKind::OrganToOrgan.slug().to_string(),
        detail,
    }
}

impl VerdantOperatorChannel {
    /// Shards a kernel capsule under a keyless pointer and attaches its kernel record (`VE-85`):
    /// no key signs it; its own Observer's check of the immutability seal it was packed under is
    /// the verification the record carries.
    pub(super) fn shard_kernel(
        capsule: &VerdantReleaseCapsule,
        parent: Option<&str>,
        genesis_kappa: Option<&str>,
        seal_sha256: &str,
        default_stitch_uri: &str,
        relays: Vec<String>,
    ) -> Result<(Vec<StitchRsShard>, FramePinManifest), ObserverModelError> {
        let (k, n) = default_release_rs_geometry();
        let (shards, mut pin) = capsule
            .shard_for_stitch(
                k,
                n,
                parent.unwrap_or("genesis"),
                &[],
                0,
                default_stitch_uri,
                relays,
            )
            .map_err(|e| refused(format!("4-of-8 Stitch sharding failed: {e}")))?;
        let checks = vec![crate::kernel::KernelCheck {
            name: "immutability-seal".to_string(),
            kappa: seal_sha256.to_string(),
            verdict: crate::kernel::KERNEL_VERDICT_PASSED.to_string(),
        }];
        pin.kernel = Some(crate::kernel::KernelRecord::self_verified(
            &capsule.capsule_sha256_hex,
            genesis_kappa,
            parent,
            checks,
        ));
        Ok((shards, pin))
    }

    /// Moves each service part out of `files`, packs it as its own capsule, writes its shards to
    /// `shards/<part>/`, and records its pin in `files` at [`SERVICE_PINS_PATH`].
    pub(super) fn pack_service_prisms(
        version: &str,
        release_epoch: u64,
        vcs_commit_kappa: &str,
        seal_sha256: &str,
        files: &mut BTreeMap<String, Vec<u8>>,
        shards_dir: &Path,
    ) -> Result<BTreeMap<String, ServicePrismPin>, ObserverModelError> {
        let (k, n) = default_release_rs_geometry();
        let mut pins = BTreeMap::new();
        for part in SERVICE_PRISM_PARTS {
            let prefix = format!("{part}/");
            let part_files: BTreeMap<String, Vec<u8>> = files
                .iter()
                .filter(|(p, _)| p.starts_with(&prefix))
                .map(|(p, b)| (p.clone(), b.clone()))
                .collect();
            if part_files.is_empty() {
                continue;
            }
            files.retain(|p, _| !p.starts_with(&prefix));
            let capsule = VerdantReleaseCapsule::pack_from_files(
                version,
                release_epoch,
                vcs_commit_kappa,
                seal_sha256,
                &format!("{part}/index.html"),
                &part_files,
            )
            .map_err(|e| refused(format!("pack service Prism `{part}`: {e}")))?;
            let shards = ReedSolomonStitchCodec::shard_k_of_n(&capsule.holo_bytes, k, n)
                .map_err(|e| refused(format!("shard service Prism `{part}`: {e}")))?;
            let dir = shards_dir.join(part);
            std::fs::create_dir_all(&dir)
                .map_err(|e| refused(format!("create shards/{part}: {e}")))?;
            let mut shard_files = Vec::with_capacity(shards.len());
            for shard in &shards {
                let name = format!("shard-{}.stch", shard.index);
                std::fs::write(dir.join(&name), shard.to_binary_stch2())
                    .map_err(|e| refused(format!("write shards/{part}/{name}: {e}")))?;
                shard_files.push(format!("{part}/{name}"));
            }
            pins.insert(
                part.to_string(),
                ServicePrismPin {
                    name: format!("stitch://verdant/{part}"),
                    capsule_kappa: capsule.capsule_sha256_hex.clone(),
                    capsule_byte_len: capsule.holo_bytes.len(),
                    data_shards_k: k,
                    total_shards_n: n,
                    shard_files,
                },
            );
        }
        let json = serde_json::to_vec(&pins)
            .map_err(|e| refused(format!("serialize service pins: {e}")))?;
        files.insert(SERVICE_PINS_PATH.to_string(), json);
        Ok(pins)
    }

    /// Rebuilds every service Prism the kernel names from its parity shards alone and checks it
    /// against the kernel's pin. Returns how many services verified.
    pub(super) fn verify_service_prisms(
        kernel: &VerdantReleaseCapsule,
        shards_dir: &Path,
    ) -> Result<usize, ObserverModelError> {
        let Some(raw) = kernel.payloads.get(SERVICE_PINS_PATH) else {
            return Ok(0);
        };
        let pins: BTreeMap<String, ServicePrismPin> = serde_json::from_slice(raw)
            .map_err(|e| refused(format!("parse {SERVICE_PINS_PATH}: {e}")))?;
        for (part, pin) in &pins {
            let mut parity = Vec::new();
            for f in pin.shard_files.iter().skip(usize::from(pin.data_shards_k)) {
                let bytes = std::fs::read(shards_dir.join(f))
                    .map_err(|e| refused(format!("read shards/{f}: {e}")))?;
                parity.push(
                    StitchRsShard::from_binary_stch2(&bytes)
                        .map_err(|e| refused(format!("parse shards/{f}: {e}")))?,
                );
            }
            let holo = ReedSolomonStitchCodec::recover_k_of_n(&parity)
                .map_err(|e| refused(format!("recover service Prism `{part}`: {e}")))?;
            let capsule = VerdantReleaseCapsule::verify_and_unpack(&holo)
                .map_err(|e| refused(format!("verify service Prism `{part}`: {e}")))?;
            if capsule.capsule_sha256_hex != pin.capsule_kappa
                || capsule
                    .manifest
                    .files
                    .iter()
                    .any(|f| !f.path.starts_with(&format!("{part}/")))
            {
                return Err(refused(format!(
                    "service Prism `{part}` differs from the pin the kernel carries"
                )));
            }
        }
        Ok(pins.len())
    }
}
