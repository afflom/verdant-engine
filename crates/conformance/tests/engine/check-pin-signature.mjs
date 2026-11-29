// VE-88 check: the maintainer's Prism id signs a new pin of a hosted history, naming the pin it
// follows, and nothing else passes. Usage:
//   node crates/conformance/tests/engine/check-pin-signature.mjs <pin.json> <parent capsule kappa>
import { readFileSync } from "node:fs";
import * as Prism from "../../../../identity/prism-id.mjs";
import { signPin, verifyPinSignature } from "../../../../identity/pin-signature.mjs";

const [pinPath, parentCapsuleKappa] = process.argv.slice(2);
const pin = JSON.parse(readFileSync(pinPath, "utf8"));
const fail = (msg) => {
  console.error(`pin-signature: FAILED ${msg}`);
  process.exit(1);
};
const refused = (p) => p.then(() => false, (e) => e instanceof Prism.PrismIdError);

const owner = await Prism.createPrism();
const maintainer = owner.prism;
const signature = await signPin(owner, pin, { parentCapsuleKappa });
const ok = await verifyPinSignature(JSON.parse(JSON.stringify(signature)), pin, { maintainer, parentCapsuleKappa });
if (ok.maintainer !== maintainer || ok.signer !== owner.device.id) fail(`verified as ${JSON.stringify(ok)}`);

const stranger = await Prism.createPrism();
const theirs = await signPin(stranger, pin, { parentCapsuleKappa });
if (!(await refused(verifyPinSignature(theirs, pin, { maintainer, parentCapsuleKappa })))) fail("a pin signed by another id passed");
const other = { ...pin, capsuleKappa: "0".repeat(64) };
if (!(await refused(verifyPinSignature(signature, other, { maintainer, parentCapsuleKappa })))) fail("a signature passed for another capsule");
if (!(await refused(verifyPinSignature(signature, pin, { maintainer, parentCapsuleKappa: "1".repeat(64) })))) fail("a signature passed for another parent");
const forged = JSON.parse(JSON.stringify(signature));
forged.envelope.body.payload.parentCapsuleKappa = null;
if (!(await refused(verifyPinSignature(forged, { ...pin }, { maintainer })))) fail("an edited signature passed");

// A device removed from the id cannot sign a pin afterwards.
const { uri, pending } = await Prism.createLinkOffer(owner, { now: Date.now() });
const offer = Prism.parseLinkUri(uri);
const device = await Prism.createDevice();
const request = await Prism.requestLink(device, offer);
const accepted = await Prism.acceptLinkRequest(owner, pending, request, { now: Date.now(), confirmCode: await Prism.linkCode(offer.secret, device.record) });
const second = await Prism.completeLink(device, offer, accepted.response);
const removed = await Prism.revokeDevice(accepted.session, second.device.id);
const late = await signPin({ ...second, log: removed.log }, pin, { parentCapsuleKappa });
if (!(await refused(verifyPinSignature(late, pin, { maintainer, parentCapsuleKappa })))) fail("a removed device's signature passed");

console.log(`pin-signature: VERIFIED ${pin.name} capsule=${pin.capsuleKappa} maintainer=${maintainer}`);
