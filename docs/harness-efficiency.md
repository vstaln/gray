# Gray harness efficiency plan

Optimize the cost and time to reach a verified result. A shorter answer, a skipped check, or a missing tool result does not count as a speedup. The desktop comparison is not a coding benchmark. The earlier session sample mixed providers and included usage records without explicit cache reporting, so it cannot establish a cache miss rate.

## 1. Establish the control

Use the unchanged PR checkout at 34be200c and a candidate with identical release settings on the same host. Keep the installed binary and real sessions untouched. Drive the CLI against a deterministic loopback provider with a fresh home. Exercise a short turn, growing tool history, and a long context. Alternate control and candidate runs. Record wall time, process CPU, peak RSS, request count and body bytes. Compare the decoded request sequence, tool arguments, results and final answer after removing only known run-specific fields. Record mismatches rather than normalizing them away. This measures local overhead, not live inference.

## 2. Remove work without changing the prompt

Start in gray-core. Construct already-masked results directly, never copy contaminated payloads into the request, reuse token estimates while history is unchanged, and defer overflow-only scans. Reuse storage for prefix fingerprints without changing persisted digests. Keep arbitrary context hooks and history rewrites correct. Consider shared immutable history only if profiling still shows material copying after this pass.

In gray-provider, move owned tool results into request bodies. Serialize typed requests without building an intermediate JSON tree. Build the alternate chat request only on an actual Responses fallback. Preserve sticky routing, cancellation, retry bodies, reasoning accounting and credential rotation. Move Anthropic message blocks and stream state rather than cloning both. Check a normal response, tool continuation, rejected wire and retry before accepting these changes.

## 3. Measure context and tool waste

Use aggregate, local-only measurements of tool result sizes, identical repeated reads, cache reads and writes, and prefix changes. Group cache metrics by provider and separate unknown reporting. Never log prompts, paths, tool bodies, credentials or screenshots. Measure how much a repeated result would save after counting replacement text and any lost cache reuse. Keep full history recoverable. Do not cache command execution or substitute stale file contents.

If repeated results justify it, first try exact duplicates for read-only tools within a single context. Reference only a still-visible original, retain errors and verification evidence, and fall back to the full result after compaction or masking. Evaluate deltas separately. Accept only if verified success holds and billed cost per success falls. Do not rewrite an already cached prefix just to save raw tokens.

## 4. Reduce unnecessary round trips

Identify sequential independent reads, repeated failures, fallback requests and responses after the first verified result. Check existing parallel scheduling and hook rewrites before changing scheduling. Preserve order across writes, permission checks and unknown tools. Do not terminate on apparent success or suppress final reporting. Compare task completion and total time, including retries and final reporting, before changing prompts or scheduling defaults.

## 5. Validate general performance

Use reproducible tasks covering repository navigation, a multi-file edit, debugging with a failing command, long-session recall, and delegated work. Include a history rewrite, a changed file, a denied operation and an interrupted call. For live comparisons, pin the model, effort, tools, repository state, cache conditions and limits; repeat paired runs and report failures. Report first useful action, first verified result, final exit, requests, uncached input, cache reads and writes, output, actual price when known, and cost per verified success. Compare other harnesses only when access and settings are comparable. Do not extrapolate from replay to model quality or dollar savings.

## 6. Release gate

Opus at medium effort implements the changes. Haiku independently exercises the candidate CLI and reports exact failures. Require matching task results and no unintended request changes, no lost context, and a reproducible improvement before claiming a win. Separate pre-existing CI failures from regressions. Keep experiments out of defaults when evidence is inconclusive. Review the diff, publish measured limitations, and ask before updating the PR or replacing the installed binary.
