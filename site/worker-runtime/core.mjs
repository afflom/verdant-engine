import { fail } from './errors.mjs';
import { NO_CAPABILITIES } from './capabilities.mjs';
import { CHECKPOINT_CONTRACT, CHECKPOINT_EXPORTS, SESSION_CONTRACT, SESSION_EXPORTS } from './session.mjs';
export const CORE_CONTRACT = 'hologram:guest/core-wasm@1';
const REQUIRED_EXPORTS = Object.freeze({
  [CORE_CONTRACT]: ['memory', 'holo_alloc', 'holo_run'],
  [SESSION_CONTRACT]: [...SESSION_EXPORTS],
  [CHECKPOINT_CONTRACT]: [...CHECKPOINT_EXPORTS],
});
export async function compileGuest(wasmBytes, grant = NO_CAPABILITIES, contract = CORE_CONTRACT) {
  let module;
  try {
    module = await WebAssembly.compile(wasmBytes);
  } catch (error) {
    fail('core.compile', `guest does not compile: ${error.message}`);
  }
  for (const entry of WebAssembly.Module.imports(module)) grant.linkImport(entry);
  const exportNames = WebAssembly.Module.exports(module).map((e) => e.name).sort();
  const expected = [...(REQUIRED_EXPORTS[contract] ?? REQUIRED_EXPORTS[CORE_CONTRACT])].sort();
  if (exportNames.length !== expected.length || exportNames.some((n, i) => n !== expected[i])) {
    fail('core.exports', `guest exports ${JSON.stringify(exportNames)}, expected ${JSON.stringify(expected)}`);
  }
  return module;
}
export function checkRequest(request, limits = {}) {
  if (!(request instanceof Uint8Array)) fail('core.request', 'request must be a Uint8Array');
  if (limits.guestAllocation !== undefined && request.length > limits.guestAllocation) {
    fail('core.allocation', `request of ${request.length} bytes exceeds the guest allocation maximum ${limits.guestAllocation}`);
  }
}
export function instantiateGuest(module, imports = {}) {
  return new WebAssembly.Instance(module, imports);
}
export function runInstance(instance, request) {
  const { exports } = instance;
  const at = exports.holo_alloc(request.length) >>> 0;
  new Uint8Array(exports.memory.buffer, at, request.length).set(request);
  const packed = BigInt.asUintN(64, exports.holo_run(at, request.length));
  const offset = Number(packed >> 32n);
  const length = Number(packed & 0xffffffffn);
  if (offset + length > exports.memory.buffer.byteLength) {
    fail('core.response', `guest response ${offset}+${length} lies outside its memory`);
  }
  return new Uint8Array(exports.memory.buffer.slice(offset, offset + length));
}
export function runGuest(module, request, limits = {}) {
  checkRequest(request, limits);
  return runInstance(instantiateGuest(module), request);
}
function equalBytes(a, b) {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  return true;
}
export async function runAcceptance(vectors, dispatch) {
  const failed = [];
  let index = 0;
  for (const vector of vectors) {
    let actual;
    try {
      actual = await dispatch(vector.request);
    } catch (error) {
      failed.push({ index, request: vector.request, expected: vector.response, error });
      index++;
      continue;
    }
    if (!equalBytes(actual, vector.response)) {
      failed.push({ index, request: vector.request, expected: vector.response, actual });
    }
    index++;
  }
  return { total: vectors.length, passed: vectors.length - failed.length, failed };
}
