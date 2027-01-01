# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [0.3.1] - 2027-01-01

### Added

- Opt-in stateless HTTP compatibility with older MCP clients through
  `http_router_compatible` and `serve_http_compatible` (#17).

### Security

- `mote-rs` and `mote-rs-protocol` require `serde_json` 1.0.157 or later, not
  only in the lockfile, so a downstream build cannot resolve a version affected
  by RUSTSEC-2026-0649, RUSTSEC-2026-0650 or RUSTSEC-2026-0659 (#11).

### Fixed

- The Streamable HTTP server refuses a request that repeats
  `MCP-Protocol-Version`, or `Last-Event-ID` on GET, with HTTP 400 before any
  handler or replay runs. It used to act on the first value (#12).

## [0.3.0] - 2026-12-08

First release as **Mote: Model Context Protocol for Rust**. The API is the
same as `klarlabs-mcp` 0.2.0, plus the fixes below.

### Changed

- The packages are renamed: `klarlabs-mcp` is now `mote-rs` (import `mote_rs`),
  and `klarlabs-mcp-protocol` is now `mote-rs-protocol` (import
  `mote_rs_protocol`). `mote` on crates.io is an unrelated crate. See
  [docs/MIGRATION.md](docs/MIGRATION.md) and
  [ADR 0001](docs/adr/0001-crate-names-mote-rs.md).
- The repository moves to `klarlabs-studio/mote-rs`; GitHub redirects the old
  `klarlabs-studio/mcp-rs` URLs.
- Releases publish in a fixed order (`mote-rs-protocol`, `mote-rs`, then the
  shims) and skip crates whose version is already on crates.io.
- Wire behaviour is unchanged, including the client implementation name
  `mcp-rs` and the JSON-RPC request ids.

### Deprecated

- `klarlabs-mcp` 0.3.0 and `klarlabs-mcp-protocol` 0.3.0 are re-export shims
  (`pub use mote_rs::*;` as `mcp_rs`, `pub use mote_rs_protocol::*;` as
  `mcp_protocol`) with every feature forwarded. Code written for 0.2 builds
  unchanged, and the types are the Mote types. The shims receive 0.3.x fixes
  through their `"0.3"` requirement, are frozen at 0.3.x when `mote-rs` 0.4.0
  ships, and are never yanked.

### Fixed

- `ttlMs` accepts every JSON number form (integral floats, exponents,
  fractions, values above `i64::MAX`) and never extends freshness; such results
  were silently decoded as `CustomResult`. `DiscoverResult` clamps a negative
  `ttlMs` to 0 like the other cacheable results (#7).
- With `serve_stale_on_error`, a server's definitive JSON-RPC error is returned
  to the caller again instead of an expired cache entry. Stale fallback now
  covers only failures to obtain an answer: transport errors, timeouts and
  internal errors (-32603) (#7).
- A malformed `tools/call` is answered with -32602 Invalid params instead of
  -32601 Method not found (#7).

## [0.2.0] - 2026-11-26

First crates.io release, as `klarlabs-mcp` and `klarlabs-mcp-protocol`.

[0.3.1]: https://github.com/klarlabs-studio/mote-rs/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/klarlabs-studio/mote-rs/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/klarlabs-studio/mote-rs/releases/tag/v0.2.0
