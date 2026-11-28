//! Catalog pins (`catalog_pin.rs`, `VE-86`, REQ-KERNEL-PRISM, REQ-STREAM-VISIBILITY).
//!
//! Only the kernel is globally discoverable. Every other catalog is found through a catalog that
//! references it, and every catalog carries the kernel, so sharing any catalog also distributes the
//! global catalog. A catalog pin names the kernel it carries and the Prisms it references, each by
//! its Verdant name and capsule kappa, with the stream visibility its holders answer by. It names
//! no carrier: holders are found among the catalog's own subscribers, never at a gateway.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The catalog pin document's spec.
pub const CATALOG_PIN_SPEC: &str = "verdant/catalog-pin/1";

/// A stream answered to anyone who names its catalog.
pub const VISIBILITY_SHARED: &str = "shared";

/// A stream answered only to its owner.
pub const VISIBILITY_PRIVATE: &str = "private";

const NAME_PREFIX: &str = "stitch://verdant/";

/// A Prism a catalog references, by its Verdant name and capsule kappa.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogReference {
    /// Verdant name (`stitch://verdant/<name>`).
    pub name: String,
    /// SHA-256 of the referenced capsule.
    pub capsule_kappa: String,
    /// [`VISIBILITY_SHARED`] or [`VISIBILITY_PRIVATE`].
    pub visibility: String,
}

/// A catalog: the kernel it carries and the Prisms it references. Unknown fields, such as relay
/// or mirror URLs, are refused, so no pin can name a gateway as a carrier.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogPin {
    /// Always [`CATALOG_PIN_SPEC`].
    pub spec: String,
    /// Verdant name of the catalog.
    pub name: String,
    /// The kernel this catalog carries; its visibility is always shared.
    pub kernel: CatalogReference,
    /// The Prisms this catalog references, each named once.
    pub entries: Vec<CatalogReference>,
}

/// A catalog pin the engine refused, with the refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogPinError {
    /// Why the catalog pin was refused.
    pub refusal: String,
}

impl std::fmt::Display for CatalogPinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.refusal)
    }
}

impl std::error::Error for CatalogPinError {}

fn refuse<T>(refusal: String) -> Result<T, CatalogPinError> {
    Err(CatalogPinError { refusal })
}

fn is_kappa(s: &str) -> bool {
    let digest = <Sha256 as Digest>::output_size();
    s.len() == digest + digest
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn is_name(s: &str) -> bool {
    s.strip_prefix(NAME_PREFIX).is_some_and(|rest| {
        !rest.is_empty()
            && rest.split('/').all(|seg| {
                !seg.is_empty()
                    && seg
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
    })
}

fn check_reference(r: &CatalogReference) -> Result<(), CatalogPinError> {
    if !is_name(&r.name) {
        return refuse(format!(
            "refused: {} is not a Verdant name (stitch://verdant/<name>)",
            r.name
        ));
    }
    if !is_kappa(&r.capsule_kappa) {
        return refuse(format!(
            "refused: {} names {}, which is not a SHA-256 capsule kappa",
            r.name, r.capsule_kappa
        ));
    }
    if r.visibility != VISIBILITY_SHARED && r.visibility != VISIBILITY_PRIVATE {
        return refuse(format!(
            "refused: {} has visibility {}, but a stream is shared or private (REQ-STREAM-VISIBILITY)",
            r.name, r.visibility
        ));
    }
    Ok(())
}

impl CatalogPin {
    /// Parses a catalog pin document, refusing unknown fields.
    pub fn parse(json: &str) -> Result<Self, CatalogPinError> {
        serde_json::from_str(json)
            .or_else(|e| refuse(format!("refused: not a {CATALOG_PIN_SPEC} document: {e}")))
    }

    /// Checks this catalog against the current kernel `kernel_kappa` and returns the catalog's
    /// kappa (SHA-256 of its serialized pin), which is the reference other catalogs name it by.
    pub fn check(&self, kernel_kappa: &str) -> Result<String, CatalogPinError> {
        if self.spec != CATALOG_PIN_SPEC {
            return refuse(format!("refused: {} is not {CATALOG_PIN_SPEC}", self.spec));
        }
        if !is_name(&self.name) {
            return refuse(format!(
                "refused: {} is not a Verdant name (stitch://verdant/<name>)",
                self.name
            ));
        }
        check_reference(&self.kernel)?;
        if self.kernel.capsule_kappa != kernel_kappa {
            return refuse(format!("refused: catalog {} carries kernel {}, not the current kernel {kernel_kappa}, and every catalog carries the kernel (REQ-KERNEL-PRISM)", self.name, self.kernel.capsule_kappa));
        }
        if self.kernel.visibility != VISIBILITY_SHARED {
            return refuse(format!("refused: catalog {} carries the kernel as {}, but the kernel is the one globally shared catalog", self.name, self.kernel.visibility));
        }
        let mut seen = std::collections::BTreeSet::new();
        for e in &self.entries {
            check_reference(e)?;
            if e.name == self.kernel.name || !seen.insert(e.name.as_str()) {
                return refuse(format!(
                    "refused: catalog {} names {} more than once",
                    self.name, e.name
                ));
            }
        }
        let bytes = serde_json::to_vec(self).or_else(|e| {
            refuse(format!(
                "refused: catalog {} does not serialize: {e}",
                self.name
            ))
        })?;
        Ok(crate::digest::sha256_hex(&bytes))
    }
}
