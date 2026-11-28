//! Keyless kernel admission (`kernel.rs`, `VE-85`, REQ-KERNEL-MAINTAINER).
//!
//! The Verdant Observer is the kernel's only maintainer, and no key exists that can sign for the
//! kernel. A kernel record is admitted only when the Observer's own checks pass on it: the genesis
//! by its own Observer, and every later kernel by the Observer of the current kernel. The pointer
//! moves forward from the current kernel only, so the kernel never forks. The answers are those of
//! Verdant Studio's `Studio.Kernel` model (VS-279..VS-287), which the tests replay.

use serde::{Deserialize, Serialize};

/// The only maintainer a kernel names.
pub const KERNEL_MAINTAINER: &str = "observer";

/// The verdict of checks that passed.
pub const KERNEL_VERDICT_PASSED: &str = "passed";

const REQ: &str = "(REQ-KERNEL-MAINTAINER)";

/// One check the Observer ran on a candidate kernel, named by the kappa of what it ran.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KernelCheck {
    /// What ran (for example `release-verify` or `prism-code check`).
    pub name: String,
    /// Kappa of what ran.
    pub kappa: String,
    /// Its verdict.
    pub verdict: String,
}

/// The Observer's verification of a candidate kernel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KernelVerification {
    /// Kappa of the kernel whose Observer ran the checks.
    pub verifier: String,
    /// `passed` only when every check passed.
    pub verdict: String,
    /// Every check run.
    pub checks: Vec<KernelCheck>,
}

impl KernelVerification {
    fn passed(&self) -> bool {
        self.verdict == KERNEL_VERDICT_PASSED
            && !self.checks.is_empty()
            && self
                .checks
                .iter()
                .all(|c| c.verdict == KERNEL_VERDICT_PASSED)
    }
}

/// A candidate kernel: its capsule kappa, its genesis and parent, and the Observer's verification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KernelRecord {
    /// Kappa of the kernel capsule.
    pub kappa: String,
    /// Kappa of the kernel's genesis, which is the kernel's Prism ID.
    pub genesis_kappa: String,
    /// Kappa of the kernel it derives from (W3C PROV-O `wasDerivedFrom`); `None` only at genesis.
    pub parent: Option<String>,
    /// The Observer's verification of this capsule.
    pub verification: KernelVerification,
    /// Always [`KERNEL_MAINTAINER`].
    pub maintainer: String,
    /// Always absent: the kernel is keyless.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

/// A kernel record the catalog refused, with the refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelAdmissionError {
    /// Why the kernel was not admitted.
    pub refusal: String,
}

impl std::fmt::Display for KernelAdmissionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.refusal)
    }
}

impl std::error::Error for KernelAdmissionError {}

fn refuse(refusal: String) -> Result<String, KernelAdmissionError> {
    Err(KernelAdmissionError { refusal })
}

/// The global catalog's kernel pointer and the lineage that reaches it from genesis.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KernelCatalog {
    /// Every admitted kernel, genesis first; the last is the current kernel.
    pub lineage: Vec<String>,
}

impl KernelCatalog {
    /// The kernel's genesis kappa (its Prism ID), once made.
    pub fn genesis(&self) -> Option<&str> {
        self.lineage.first().map(String::as_str)
    }

    /// The current kernel.
    pub fn head(&self) -> Option<&str> {
        self.lineage.last().map(String::as_str)
    }

    /// Admits `candidate` and moves the kernel pointer to it, or refuses it. The checks run in
    /// order: no signature, the Observer as maintainer, verification passed, then genesis or lineage, parent and verifier.
    pub fn admit(&mut self, r: &KernelRecord) -> Result<String, KernelAdmissionError> {
        let c = &r.kappa;
        if r.signature.is_some() {
            return refuse(format!("refused: kernel {c} carries a key signature, but the kernel is keyless: no key can sign for it, and only the Observer's own verification admits it {REQ}"));
        }
        if r.maintainer != KERNEL_MAINTAINER {
            let m = &r.maintainer;
            return refuse(format!("refused: kernel {c} names the maintainer {m}, but the kernel's only maintainer is the Verdant Observer {REQ}"));
        }
        if !r.verification.passed() {
            return refuse(format!(
                "refused: the Observer's checks did not pass on kernel {c}, so it is not admitted"
            ));
        }
        let v = &r.verification.verifier;
        let Some(parent) = &r.parent else {
            if let Some(head) = self.head() {
                return refuse(format!("refused: kernel {c} names no parent, but the kernel's genesis is already made and the current kernel is {head}"));
            }
            if v != c || &r.genesis_kappa != c {
                return refuse(format!(
                    "refused: the genesis kernel {c} was verified by {v}, not by its own Observer"
                ));
            }
            self.lineage.push(c.clone());
            return Ok(format!("admitted: kernel {c} is the kernel's genesis, its Prism ID the kappa of its genesis record, verified by its own Observer with no key {REQ}"));
        };
        if !self.lineage.contains(parent) || self.genesis() != Some(r.genesis_kappa.as_str()) {
            return refuse(format!("refused: the lineage of kernel {c} does not reach the kernel's genesis (W3C PROV-O wasDerivedFrom)"));
        }
        let head = self.head().unwrap_or_default().to_string();
        if *parent != head {
            return refuse(format!(
                "refused: kernel {c} derives from {parent}, not from the current kernel {head}"
            ));
        }
        if *v != head {
            return refuse(format!("refused: kernel {c} was verified by {v}, not by the Observer of the current kernel {head}, and no verifier outside the kernel admits a kernel"));
        }
        self.lineage.push(c.clone());
        Ok(format!("admitted: kernel {c} follows {head}, verified by the Observer of {head} with no key, so the global catalog's kernel pointer moves to {c} {REQ}"))
    }
}

impl KernelRecord {
    /// The record of a kernel whose own Observer ran `checks` on it. Admitted as the genesis when
    /// `parent` is `None` and no kernel exists yet; a successor verified this way is refused by the
    /// catalog, which admits only what the current kernel's Observer verified.
    pub fn self_verified(
        kappa: &str,
        genesis_kappa: Option<&str>,
        parent: Option<&str>,
        checks: Vec<KernelCheck>,
    ) -> Self {
        let passed =
            !checks.is_empty() && checks.iter().all(|c| c.verdict == KERNEL_VERDICT_PASSED);
        Self {
            kappa: kappa.to_string(),
            genesis_kappa: genesis_kappa.unwrap_or(kappa).to_string(),
            parent: parent.map(str::to_string),
            verification: KernelVerification {
                verifier: kappa.to_string(),
                verdict: if passed {
                    KERNEL_VERDICT_PASSED
                } else {
                    "failed"
                }
                .to_string(),
                checks,
            },
            maintainer: KERNEL_MAINTAINER.to_string(),
            signature: None,
        }
    }
}

/// A pin whose pointer carries no signatures must carry a keyless kernel record for exactly this
/// capsule, whose checks passed. Which kernel the catalog admits is [`KernelCatalog::admit`]'s
/// decision; this checks that the pin carries no key and names the capsule it pins.
pub fn check_keyless_pin(
    pin: &crate::vcs::FramePinManifest,
    capsule_kappa: &str,
) -> Result<(), KernelAdmissionError> {
    if pin.pointer.min_quorum != 0 || !pin.pointer.quorum_signatures.is_empty() {
        return Ok(());
    }
    let Some(k) = &pin.kernel else {
        return Err(KernelAdmissionError {
            refusal: "a keyless release pointer carries no kernel record".to_string(),
        });
    };
    if k.kappa != capsule_kappa || k.signature.is_some() || k.maintainer != KERNEL_MAINTAINER {
        return Err(KernelAdmissionError {
            refusal: format!(
                "kernel record for {} does not name this keyless capsule {capsule_kappa}",
                k.kappa
            ),
        });
    }
    if !k.verification.passed() {
        return Err(KernelAdmissionError {
            refusal: format!("the Observer's checks did not pass on kernel {}", k.kappa),
        });
    }
    Ok(())
}
