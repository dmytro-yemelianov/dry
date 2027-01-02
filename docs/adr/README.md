# Architecture decision records

Architecture decision records freeze cross-cutting language and implementation choices that must remain
reviewable independently of code.

| ADR | Status | Decision |
|---|---|---|
| [`0001-formal-assurance-constitution.md`](0001-formal-assurance-constitution.md) | Accepted | Separate abstract proof, numeric refinement, implementation refinement and physical evidence; use explicit semantic relations and a checked claim registry. |
| [`0002-numeric-ingress-and-emission-gates.md`](0002-numeric-ingress-and-emission-gates.md) | Accepted | Validate every ingress that builds an IR quantity and gate emission as defence in depth; use a postcondition at `resolve` rather than an input magnitude bound; refuse rather than clamp or emit vacuously; require an independent oracle for validity claims. |
| [`0003-hosted-verification-service.md`](0003-hosted-verification-service.md) | Accepted | `services/cloud` is the sole public asynchronous ingress and `containers/verify-runner` is its private native verifier; the direct proxy is retired and `crates/cloud` remains archived measurement evidence. |
| [`0004-program-ir.md`](0004-program-ir.md) | Accepted | One internal `Program` of events and one `step` of the machine state for import, verify, rewrite and emit; Dry IR v0 stays as it is and becomes a projection of it. |
| [`0005-target-program.md`](0005-target-program.md) | Accepted | L3 for 3-axis printers: `dry compile` lowers the IR and the lines of the profile to one typed program of operations, each with its origin, and writes and reads it step by step; the check of the file stays outside. |
