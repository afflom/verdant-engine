export class PrismError extends Error {
  constructor(message, options = {}) {
    super(message, options.cause === undefined ? undefined : { cause: options.cause });
    this.name = new.target.name;
    this.code = options.code ?? new.target.code;
    if (options.check !== undefined) this.check = options.check;
    if (options.diagnostic !== undefined) this.diagnostic = options.diagnostic;
    if (options.details !== undefined) this.details = options.details;
    if (options.verdict !== undefined) this.verdict = options.verdict;
    if (options.reasons !== undefined) this.reasons = options.reasons;
  }
}
PrismError.code = 'prism_error';
export class PrismCodeError extends PrismError {
  constructor(code, message, details = undefined) {
    super(message, { code, details });
  }
}
export class VerificationError extends PrismError {}
VerificationError.code = 'verification_failed';
export class PolicyParseError extends VerificationError {}
PolicyParseError.code = 'policy_parse_failed';
export class PolicyEvaluationError extends VerificationError {}
PolicyEvaluationError.code = 'policy_evaluation_failed';
export class PolicyDeniedError extends VerificationError {}
PolicyDeniedError.code = 'policy_denied';
export class ProofMismatchError extends PrismError {}
ProofMismatchError.code = 'proof_mismatch';
export class CapabilityDeniedError extends PrismError {}
CapabilityDeniedError.code = 'capability_denied';
export class WorldMismatchError extends PrismError {}
WorldMismatchError.code = 'world_mismatch';
export class DeterminismViolationError extends PrismError {}
DeterminismViolationError.code = 'determinism_violation';
export class ReplayError extends PrismError {}
ReplayError.code = 'replay_failed';
export class SigningError extends PrismError {}
SigningError.code = 'signing_failed';
export class SignatureInvalidError extends PrismError {}
SignatureInvalidError.code = 'signature_invalid';
export class IdentityMismatchError extends PrismError {}
IdentityMismatchError.code = 'identity_mismatch';
export class TransparencyError extends PrismError {}
TransparencyError.code = 'transparency_failed';
export class SubjectMismatchError extends PrismError {}
SubjectMismatchError.code = 'subject_mismatch';
export class AttestationNotFoundError extends PrismError {}
AttestationNotFoundError.code = 'attestation_not_found';
export class TrustRootError extends PrismError {}
TrustRootError.code = 'trust_root_invalid';
export class RegistryError extends PrismError {}
RegistryError.code = 'registry_failed';
export class RegistryAuthError extends PrismError {}
RegistryAuthError.code = 'registry_auth_failed';
export class ReferrersUnsupportedError extends PrismError {}
ReferrersUnsupportedError.code = 'referrers_unsupported';
export class ManifestNotFoundError extends PrismError {}
ManifestNotFoundError.code = 'manifest_not_found';
export class DigestMismatchError extends PrismError {}
DigestMismatchError.code = 'digest_mismatch';
export class PullVerificationError extends PrismError {}
PullVerificationError.code = 'pull_verification_failed';
export class ReferenceInvalidError extends PrismError {}
ReferenceInvalidError.code = 'reference_invalid';
export class ProviderError extends PrismError {}
ProviderError.code = 'provider_error';
export class ProviderNotFoundError extends ProviderError {}
ProviderNotFoundError.code = 'provider_not_found';
export class ProviderReplyError extends ProviderError {}
ProviderReplyError.code = 'provider_reply_invalid';
export class ProviderFailedError extends ProviderError {}
ProviderFailedError.code = 'provider_failed';
export class ExportMismatchError extends PrismError {}
ExportMismatchError.code = 'export_mismatch';
export class MiddlewareError extends PrismError {}
MiddlewareError.code = 'middleware_failed';
export const ERROR_CLASSES = Object.freeze({
  [VerificationError.code]: VerificationError,
  [PolicyParseError.code]: PolicyParseError,
  [PolicyEvaluationError.code]: PolicyEvaluationError,
  [PolicyDeniedError.code]: PolicyDeniedError,
  [ProofMismatchError.code]: ProofMismatchError,
  [CapabilityDeniedError.code]: CapabilityDeniedError,
  [WorldMismatchError.code]: WorldMismatchError,
  [DeterminismViolationError.code]: DeterminismViolationError,
  [ReplayError.code]: ReplayError,
  [SigningError.code]: SigningError,
  [SignatureInvalidError.code]: SignatureInvalidError,
  [IdentityMismatchError.code]: IdentityMismatchError,
  [TransparencyError.code]: TransparencyError,
  [SubjectMismatchError.code]: SubjectMismatchError,
  [AttestationNotFoundError.code]: AttestationNotFoundError,
  [TrustRootError.code]: TrustRootError,
  [RegistryError.code]: RegistryError,
  [RegistryAuthError.code]: RegistryAuthError,
  [ReferrersUnsupportedError.code]: ReferrersUnsupportedError,
  [ManifestNotFoundError.code]: ManifestNotFoundError,
  [DigestMismatchError.code]: DigestMismatchError,
  [PullVerificationError.code]: PullVerificationError,
  [ReferenceInvalidError.code]: ReferenceInvalidError,
  [ProviderNotFoundError.code]: ProviderNotFoundError,
  [ProviderReplyError.code]: ProviderReplyError,
  [ProviderFailedError.code]: ProviderFailedError,
  [ExportMismatchError.code]: ExportMismatchError,
  [MiddlewareError.code]: MiddlewareError,
});
export function classForCheck(check) {
  if (check === 'policy.parse') return PolicyParseError;
  if (check === 'policy.evaluation') return PolicyEvaluationError;
  if (check.startsWith('policy.') && !/^policy\.(level|effects|invalid|unreadable|digests(\..*)?)$/.test(check)) return PolicyDeniedError;
  if (check.startsWith('proof.')) return ProofMismatchError;
  if (check === 'world.capabilities' || check.startsWith('capabilities.')) return CapabilityDeniedError;
  if (check === 'world.contract' || check === 'world.hash') return WorldMismatchError;
  if (check === 'replay.divergence') return DeterminismViolationError;
  if (check.startsWith('replay.')) return ReplayError;
  return VerificationError;
}
export function errorForReason(reason, verdict = undefined) {
  const Class = classForCheck(reason.check);
  return new Class(reason.message, {
    check: reason.check,
    diagnostic: reason.code,
    verdict,
    reasons: verdict ? verdict.reasons : [reason],
  });
}
export function errorFromVerdict(verdict, ranks) {
  if (verdict.passed) return null;
  const minimum = ranks[verdict.policy.minimum];
  const damaged = verdict.reasons.find((r) => r.check === 'holo.integrity');
  if (damaged) return errorForReason(damaged, verdict);
  const pinned = verdict.reasons.find((r) => r.withholds === null && r.check !== 'policy.level');
  const outside = verdict.reasons.find((r) => r.check === 'world.capabilities');
  const blocking = verdict.reasons.find((r) => r.withholds && ranks[r.withholds] <= minimum);
  const reason = pinned ?? outside ?? blocking ?? verdict.reasons.find((r) => r.check !== 'policy.level') ?? verdict.reasons[0];
  return errorForReason(reason, verdict);
}
export const EXIT_CODES = Object.freeze(
  [
    { exit: 0, error: null, meaning: 'The guest returned its output.' },
    { exit: 1, error: 'VerificationError', when: 'with a verdict', meaning: 'The holo failed check, for an archive, document, provenance or policy reason.' },
    { exit: 2, error: 'VerificationError', when: 'no verdict', meaning: 'Check could not reach a verdict: an unreadable policy, a closure, an unknown format revision.' },
    { exit: 2, error: 'PrismCodeError', meaning: 'The artifact was refused, or dispatch refused the request: a bad archive, a request over the guest allocation.' },
    { exit: 2, error: 'CapabilityDeniedError', meaning: 'The world exceeds the granted capabilities, or the runtime denied an import or a resource.' },
    { exit: 3, error: 'SigningError', meaning: 'A signature could not be produced.' },
    { exit: 10, error: 'ProofMismatchError', meaning: 'A proof check failed: the statement is absent, malformed, or about another holo.' },
    { exit: 11, error: 'WorldMismatchError', meaning: 'The guest does not have the interface of its declared world, or the world is not the one pinned.' },
    { exit: 12, error: 'DeterminismViolationError', meaning: 'A replay produced output that differs from the recorded history.' },
    { exit: 13, error: 'ReplayError', meaning: 'A replay could not be carried out, or the replay statement failed.' },
    { exit: 1, error: 'SignatureInvalidError', meaning: 'An attestation did not verify: its signature.' },
    { exit: 1, error: 'IdentityMismatchError', meaning: 'An attestation did not verify: its signer.' },
    { exit: 1, error: 'TransparencyError', meaning: 'An attestation did not verify: its log entry or timestamp.' },
    { exit: 1, error: 'SubjectMismatchError', meaning: 'An attestation did not verify: its subject.' },
    { exit: 1, error: 'AttestationNotFoundError', meaning: 'An attestation did not verify: there is none.' },
    { exit: 1, error: 'TrustRootError', meaning: 'An attestation did not verify: the trusted root is unusable.' },
    { exit: 1, error: 'PolicyDeniedError', when: 'with a verdict', meaning: 'A policy rule denied the holo.' },
    { exit: 2, error: 'PolicyParseError', when: 'no verdict', meaning: 'A policy did not parse.' },
    { exit: 2, error: 'PolicyEvaluationError', when: 'no verdict', meaning: 'A policy could not be evaluated.' },
    { exit: 2, error: 'RegistryError', meaning: 'The registry or store failed.' },
    { exit: 2, error: 'RegistryAuthError', meaning: 'The registry refused the credentials.' },
    { exit: 2, error: 'ReferrersUnsupportedError', meaning: 'No referrers API or tag.' },
    { exit: 2, error: 'ManifestNotFoundError', meaning: 'The reference names nothing.' },
    { exit: 1, error: 'DigestMismatchError', meaning: 'Bytes differ from their digest.' },
    { exit: 1, error: 'PullVerificationError', meaning: 'A pulled holo failed verification.' },
    { exit: 1, error: 'ReferenceInvalidError', meaning: 'Not a registry or store reference.' },
    { exit: 2, error: 'ProviderNotFoundError', meaning: 'No provider on the PATH.' },
    { exit: 2, error: 'ProviderReplyError', meaning: 'A provider broke the protocol.' },
    { exit: 2, error: 'ProviderFailedError', meaning: 'A provider failed.' },
    { exit: 2, error: 'ExportMismatchError', meaning: 'A browser export differs from its release.' },
    { exit: 1, error: 'MiddlewareError', meaning: 'A middleware threw something untyped.' },
    { exit: 1, error: 'PrismError', meaning: 'Any other typed error.' },
    { exit: 70, error: 'anything else', meaning: 'Dispatch threw something untyped: a guest trap, or a bug in the runtime.' },
  ].map(Object.freeze),
);
const classNamed = (name) => (name === 'PrismError' ? PrismError : name === 'PrismCodeError' ? PrismCodeError : Object.values(ERROR_CLASSES).find((C) => C.name === name));
export function exitCodeFor(error) {
  if (error === null || error === undefined) return 0;
  if (!(error instanceof PrismError)) return 70;
  if (error instanceof PrismCodeError && error.code.startsWith('lock.')) return 64;
  if (error.code === 'attest.unavailable') return 3;
  return EXIT_CODES.find((row) => {
    const Class = row.error === null ? undefined : classNamed(row.error);
    if (!Class || !(error instanceof Class)) return false;
    if (row.when === 'with a verdict') return error.verdict !== undefined;
    if (row.when === 'no verdict') return error.verdict === undefined;
    return true;
  }).exit;
}
export function fail(code, message, details) {
  throw new PrismCodeError(code, message, details);
}
