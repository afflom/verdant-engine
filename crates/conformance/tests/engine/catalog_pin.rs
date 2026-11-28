//! VE-86: a catalog pin carries the current kernel, references Prisms by name and kappa with a
//! stream visibility, and names no carrier.

use verdant_core::catalog_pin::CatalogPin;

const KERNEL: &str = "a89f24a57f531ca76c1a37b713da67918c0bb41b565d2c5462922365f5537778";
const STUDIO: &str = "9edf4609e7be1cbc1c1b7f1f6c1f8d2a0b6e1f0f6f7c5a4b3c2d1e0f9a8b7c6d";

fn studio_catalog(kernel: &str, kernel_visibility: &str, extra: &str) -> String {
    format!(
        r#"{{"spec":"verdant/catalog-pin/1","name":"stitch://verdant/studio-catalog",
"kernel":{{"name":"stitch://verdant/engine","capsuleKappa":"{kernel}","visibility":"{kernel_visibility}"}},
"entries":[{{"name":"stitch://verdant/studio","capsuleKappa":"{STUDIO}","visibility":"shared"}}{extra}]}}"#
    )
}

fn refusal(json: &str) -> String {
    match CatalogPin::parse(json).and_then(|p| p.check(KERNEL)) {
        Ok(k) => panic!("admitted as {k}"),
        Err(e) => e.refusal,
    }
}

#[test]
fn a_catalog_carries_the_current_kernel_and_names_no_carrier_ve_86() {
    let pin = CatalogPin::parse(&studio_catalog(KERNEL, "shared", "")).unwrap();
    let kappa = pin.check(KERNEL).unwrap();
    assert_eq!(kappa.len(), KERNEL.len());
    assert_eq!(
        pin.check(KERNEL).unwrap(),
        kappa,
        "a catalog's kappa is stable"
    );

    let stale = "fe3f010acf39f7d6918c7729bcc4a0daf2c33b28dc831af4756670f9e5c9913c";
    assert!(refusal(&studio_catalog(stale, "shared", "")).contains("not the current kernel"));
    assert!(
        refusal(&studio_catalog(KERNEL, "private", "")).contains("the one globally shared catalog")
    );
    let relays = studio_catalog(KERNEL, "shared", "").replacen(
        r#""entries""#,
        r#""stitchRelays":["https://raw.githubusercontent.com/x"],"entries""#,
        1,
    );
    assert!(refusal(&relays).contains("unknown field"));
    let dup = format!(
        r#",{{"name":"stitch://verdant/studio","capsuleKappa":"{STUDIO}","visibility":"shared"}}"#
    );
    assert!(refusal(&studio_catalog(KERNEL, "shared", &dup)).contains("more than once"));
    let bad_vis = format!(
        r#",{{"name":"stitch://verdant/ui","capsuleKappa":"{STUDIO}","visibility":"public"}}"#
    );
    assert!(refusal(&studio_catalog(KERNEL, "shared", &bad_vis)).contains("shared or private"));
    let gh = format!(
        r#",{{"name":"afflom/VerdantUI","capsuleKappa":"{STUDIO}","visibility":"shared"}}"#
    );
    assert!(refusal(&studio_catalog(KERNEL, "shared", &gh)).contains("not a Verdant name"));
}
