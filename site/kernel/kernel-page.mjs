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
// Sends what candidate gathering found within two seconds.
const publish = () => new Promise((r) => {
  setTimeout(r, 2000);
  pc.onicegatheringstatechange = () => pc.iceGatheringState === "complete" && r();
}).then(() => { $("mine").value = JSON.stringify(pc.localDescription); });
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

$("invite").onclick = async () => {
  open();
  link(pc.createDataChannel(KERNEL_CHANNEL_LABEL));
  await pc.setLocalDescription(await pc.createOffer());
  await publish();
};

$("connect").onclick = async () => {
  try {
    const desc = JSON.parse($("theirs").value);
    if (desc.type === "offer") {
      open();
      pc.ondatachannel = ({ channel }) => channel.label === KERNEL_CHANNEL_LABEL && link(channel);
      await pc.setRemoteDescription(desc);
      await pc.setLocalDescription(await pc.createAnswer());
      await publish();
    } else {
      await pc.setRemoteDescription(desc);
    }
  } catch (err) {
    say(why(err));
  }
};
