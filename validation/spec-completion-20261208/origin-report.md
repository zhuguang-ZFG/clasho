# Phase-0 controlled origin preparation

Implemented `validation/phase0/origin.py`, `tests/test_origin.py`, and `case-plan.example.json` against the phase-0 plan. This is testable instrumentation source, not an observed listener or gate result.

## Boundaries implemented

- Importing the module does not bind. CLI requires a complete actual input lock, exact authorized VM id in `CLASHO_P0_AUTHORIZED_VM`, explicit `--authorized-private-vm`, a private `CLASHO_P0_ROOT`, lock/config/certificate/private-key/CA beneath that root, matching locked CA SHA-256, server certificate DNS+IP SANs, exact locked private IPv4 origin address and port, and a new evidence destination within that root.
- The HTTP handler attributes egress only from the TCP peer address configured for direct/A/B; forwarded headers do not affect classification. The origin identity itself is not an accepted client peer.
- Controlled plans are bounded and read-only: JSON/SSE, full request then close before headers, first SSE event then incomplete chunk stream, 429/Retry-After, or bounded held SSE. Bodies are read only to a fixed byte ceiling and discarded. Request threads, socket time, plans, probe hashes and diagnostic event count have limits. Warm normal HTTP/1.1 connections are retained for repeated requests.
- Output omits request bodies, headers, raw IPs and paths. Probe and case identifiers are SHA-256 keyed in aggregate export. Metrics distinguish full request parse, local response writes, server-requested half-close, and write errors; a successful socket write or bounded hold does not claim remote receipt or cancellation.
- Graceful Ctrl+C closes the listener and creates one fresh aggregate snapshot. Listener/TLS execution has not been invoked on this host.

## Verification

The full preparation suite passed **25/25** with Python 3.13. It covers the handler parser/response scenarios using in-memory streams and the transport timeout using a socketpair (no TCP listener), evidence output privacy and exclusive creation, linked-target rejection, and graceful-run summary output. A preceding red run failed two new tests because the timeout and finalization functions had not yet been implemented; the fixes and complete suite are recorded in `origin-hardening-green.log` and `phase0-all-tests-final.log`.

The unit suite does not prove the SAN certificate is actually signed by the locked CA, the VM route reaches the source from three distinct addresses, clients validate an intentionally wrong certificate, TLS negotiation over a real socket, or the expected origin counters over real keep-alive/aborted streams. The VM procedure must establish these controls before P0-2/P0-3 evidence can be considered.

No process, listener, certificate, firewall, DNS, route, proxy or system setting was created or changed. All P0 gates remain `unverified`. No TLS material or real lab inputs are checked into this source tree.
