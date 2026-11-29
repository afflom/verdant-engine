// Pin signatures (VE-88): a maintainer's Prism id signs each new pin of a Verdant-hosted history,
// naming the pin it follows, so a reader accepts a write only from the history's maintainer.
//
// The signature is a Prism id action (prism/identity/4, identity/PROTOCOL.md): `verdant/pin/1`,
// addressed to the history's Verdant name, over the history's name, capsule kappa, head ref and
// head commit and the capsule kappa of the pin it follows. It carries the id's log, so it is
// checked later, as of its signing, with no relay. A history's maintainer comes from its project
// record, never from the signature.
import * as Prism from "./prism-id.mjs";

export const PIN_ACTION = "verdant/pin/1";
export const PIN_SIGNATURE_SPEC = "verdant/pin-signature/1";

const refuse = (message) => {
  throw new Prism.PrismIdError("pin", message);
};

// What the maintainer signs: the new pin, and the pin it follows (null for a history's first pin).
function subject(pin, parentCapsuleKappa) {
  const head = pin?.refs?.[pin?.head];
  if (typeof pin?.name !== "string" || !/^[0-9a-f]{64}$/.test(pin?.capsuleKappa) || !/^[0-9a-f]{40}$/.test(head ?? ""))
    refuse("The pin names no history, capsule or head commit");
  if (parentCapsuleKappa !== null && !/^[0-9a-f]{64}$/.test(parentCapsuleKappa)) refuse("The parent is not a capsule kappa");
  return { name: pin.name, capsuleKappa: pin.capsuleKappa, head: pin.head, headCommit: head, parentCapsuleKappa };
}

/** Signs `pin` with `session`, a device session of the maintainer's Prism id. */
export async function signPin(session, pin, { parentCapsuleKappa = null, now = Date.now() } = {}) {
  const envelope = await Prism.signAction(session, PIN_ACTION, subject(pin, parentCapsuleKappa), { now, audience: pin.name });
  return { spec: PIN_SIGNATURE_SPEC, envelope, records: [...session.log.values()] };
}

/**
 * Accepts `signature` for `pin` only when it is the maintainer's: a `verdant/pin/1` action of
 * `maintainer`, addressed to the pin's name, signed by a device that was active at signing time,
 * over exactly this pin and parent. Returns who signed and when.
 */
export async function verifyPinSignature(signature, pin, { maintainer, parentCapsuleKappa = null }) {
  const body = signature?.envelope?.body;
  if (signature?.spec !== PIN_SIGNATURE_SPEC || body?.action !== PIN_ACTION) refuse("Not a pin signature");
  if (body.prism !== maintainer) refuse(`The pin is signed by ${body.prism}, not the maintainer ${maintainer}`);
  if (Prism.canonicalJson(body.payload) !== Prism.canonicalJson(subject(pin, parentCapsuleKappa)))
    refuse("The signature is over another pin or parent");
  const log = await Prism.logFromRecords(signature.records);
  const verdict = await Prism.verifyAction(maintainer, log, signature.envelope, { audience: pin.name, now: body.at, window: 1 });
  if (!verdict.allowed) refuse(`The pin signature was refused (${verdict.reason})`);
  return { maintainer, signer: signature.envelope.signer, at: body.at };
}
