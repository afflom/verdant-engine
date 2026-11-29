// The Verdant kernel page (VE-83): hold kernel shards in this browser and exchange them with a peer
// over a WebRTC data channel, signalled by copying an invite and an answer between the two browsers.
import { createKernelCustody, attachKernelChannel, KERNEL_CHANNEL_LABEL } from "../stitch-kernel.mjs";

const $ = (id) => document.getElementById(id);
const say = (text) => { $("log").textContent = text; };
const why = (err) => `Refused: ${err?.message || err}`;

try { await navigator.storage?.persist?.(); } catch {}
// The origin's storage quota bounds what this browser holds; without an estimate the ledger's default applies.
const quota = (await navigator.storage?.estimate?.().catch(() => null))?.quota;
const custody = createKernelCustody({ budgetOverrides: quota > 0 ? { storageBytes: quota, transferBytes: quota } : {} });
const show = (entries) => $("held").replaceChildren(...entries.map((e) => Object.assign(document.createElement("li"), {
  textContent: `${e.name}: shards ${e.held.join(", ")}${e.capsule ? (e.capsule.checked ? ", capsule verified" : `, ${e.capsule.reason}`) : ""}`,
})));
show(await custody.restore());

$("files").onchange = async () => {
  try {
    const { results, refused } = await custody.importFiles($("files").files);
    show(results);
    say(refused.map((r) => `${r.file}: ${r.reason}`).join("\n") || "Held.");
  } catch (err) {
    say(why(err));
  }
};

let pc = null;
// Resolves with this browser's description once candidate gathering completes or two seconds pass.
const gathered = () => new Promise((r) => {
  setTimeout(r, 2000);
  pc.onicegatheringstatechange = () => pc.iceGatheringState === "complete" && r();
}).then(() => pc.localDescription.toJSON());
const open = () => {
  pc?.close();
  pc = new RTCPeerConnection();
};
function link(channel) {
  const peer = attachKernelChannel(channel, custody, {
    onEvent: ({ kind, detail }) => {
      if (kind === "peer-inventory") {
        peer.fillFromPeer().then((got) => { say(`Fetched ${got.length} shards from the peer.`); show(custody.inventory()); }, (err) => say(why(err)));
      } else if (kind === "shard-served") {
        say(`Served shard ${detail.index}.`);
      }
    },
  });
  const greet = () => peer.announce();
  if (channel.readyState === "open") greet();
  else channel.onopen = greet;
}

// Signalling is the caller's: a person copying text, or any participant that reaches this page, such as an
// MCP client driving the browser, carrying the description to the other browser (JSEP, RFC 8829 section 1).
async function invite() {
  open();
  link(pc.createDataChannel(KERNEL_CHANNEL_LABEL));
  await pc.setLocalDescription(await pc.createOffer());
  return gathered();
}
async function accept(desc) {
  if (desc.type !== "offer") {
    await pc.setRemoteDescription(desc);
    return null;
  }
  open();
  pc.ondatachannel = ({ channel }) => channel.label === KERNEL_CHANNEL_LABEL && link(channel);
  await pc.setRemoteDescription(desc);
  await pc.setLocalDescription(await pc.createAnswer());
  return gathered();
}
globalThis.verdantKernel = { invite, accept, subscribe: (text) => custody.subscribe(text), inventory: () => custody.inventory() };

$("invite").onclick = async () => {
  $("mine").value = JSON.stringify(await invite());
};

$("connect").onclick = async () => {
  try {
    const mine = await accept(JSON.parse($("theirs").value));
    if (mine) $("mine").value = JSON.stringify(mine);
  } catch (err) {
    say(why(err));
  }
};
